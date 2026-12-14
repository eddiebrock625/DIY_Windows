use crate::config::{PhysicsConfig, RegionConfig};
use crate::events::EventHub;
use crate::resources::ResourcePressure;
use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::ffi::c_void;
use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};
use windows::Win32::System::Com::CoCreateGuid;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, GetWindowRect, PostThreadMessageW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WM_APP,
};

pub const PHYSICS_PROTOCOL_VERSION: u32 = 1;
const MAX_COMMAND_BYTES: u64 = 16 * 1024;
const MAX_PENDING_COMMANDS: usize = 256;
const MAX_COMMAND_CLIENTS: usize = 8;
const MAX_COMMANDS_PER_TICK: usize = 32;
const COMMAND_DEADLINE: Duration = Duration::from_millis(500);
const COMMAND_RESPONSE_GRACE: Duration = Duration::from_millis(100);
const MAX_RUNTIME_DESCRIPTOR_BYTES: usize = 4 * 1024;
const COMMAND_PENDING: u8 = 0;
const COMMAND_EXECUTING: u8 = 1;
const COMMAND_CANCELLED: u8 = 2;
const COMMAND_COMPLETED: u8 = 3;
pub(crate) const WM_PHYSICS_POSITION: u32 = WM_APP + 0x51;
static LAYOUT_EPOCH: AtomicU64 = AtomicU64::new(0);
static COMMAND_REQUEST_SEQUENCE: AtomicU64 = AtomicU64::new(0);
static DESCRIPTOR_TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub struct PhysicsHub {
    stop: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
    simulation: Option<JoinHandle<()>>,
    runtime_descriptor: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PhysicsRequest {
    protocol_version: u32,
    token: String,
    command: String,
    #[serde(default)]
    region_id: String,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RuntimeDescriptor {
    protocol_version: u32,
    host: String,
    command_port: u16,
    token: String,
    process_id: u32,
}

struct QueuedCommand {
    request_id: u64,
    request: PhysicsRequest,
    response: mpsc::Sender<Value>,
    deadline: Instant,
    state: Arc<AtomicU8>,
}

struct CommandAudit {
    request_id: u64,
    command: String,
    region_id: String,
    ok: bool,
    expired: bool,
}

struct Body {
    hwnd: isize,
    initial_x: f64,
    initial_y: f64,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    velocity_x: f64,
    velocity_y: f64,
    gravity_x: f64,
    gravity_y: f64,
    damping: f64,
    restitution: f64,
    rendered_x: i32,
    rendered_y: i32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PositionUpdate {
    pub hwnd: isize,
    pub x: i32,
    pub y: i32,
}

impl PhysicsHub {
    pub fn start(
        config: &PhysicsConfig,
        regions: &[RegionConfig],
        window_handles: &HashMap<String, isize>,
        events: EventHub,
        pressure: ResourcePressure,
        ui_thread_id: u32,
        position_sender: SyncSender<PositionUpdate>,
    ) -> Result<Option<Self>> {
        if !config.enabled {
            clear_runtime_descriptor();
            return Ok(None);
        }
        let mut bodies = HashMap::new();
        for region in regions
            .iter()
            .filter(|region| region.enabled && region.physics.enabled)
        {
            let Some(hwnd) = window_handles.get(&region.id).copied() else {
                continue;
            };
            let mut rect = RECT::default();
            unsafe {
                GetWindowRect(HWND(hwnd as *mut c_void), &mut rect)
                    .with_context(|| format!("无法读取物理区域窗口：{}", region.id))?;
            }
            bodies.insert(
                region.id.clone(),
                Body {
                    hwnd,
                    initial_x: rect.left as f64,
                    initial_y: rect.top as f64,
                    x: rect.left as f64,
                    y: rect.top as f64,
                    width: (rect.right - rect.left).max(1) as f64,
                    height: (rect.bottom - rect.top).max(1) as f64,
                    velocity_x: 0.0,
                    velocity_y: 0.0,
                    gravity_x: region.physics.gravity_x,
                    gravity_y: region.physics.gravity_y,
                    damping: region.physics.damping,
                    restitution: region.physics.restitution,
                    rendered_x: rect.left,
                    rendered_y: rect.top,
                },
            );
        }

        let body_count = bodies.len();
        let listener = TcpListener::bind(("127.0.0.1", config.command_port))
            .with_context(|| format!("无法监听物理命令端口 127.0.0.1:{}", config.command_port))?;
        listener.set_nonblocking(true)?;
        let token = physics_token()?;
        let runtime_descriptor = physics_runtime_descriptor();
        if let Some(parent) = runtime_descriptor.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("无法创建物理接口运行目录：{}", parent.display()))?;
        }
        let descriptor_bytes = serde_json::to_vec_pretty(&json!({
            "protocolVersion":PHYSICS_PROTOCOL_VERSION,
            "host":"127.0.0.1",
            "commandPort":config.command_port,
            "token":&token,
            "processId":std::process::id(),
        }))?;
        write_runtime_descriptor_atomic(&runtime_descriptor, &descriptor_bytes)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::sync_channel::<QueuedCommand>(MAX_PENDING_COMMANDS);

        let listener_stop = stop.clone();
        let listener_token = token.clone();
        let listener_thread = match thread::Builder::new()
            .name("physics-command-interface".into())
            .stack_size(256 * 1024)
            .spawn(move || command_listener(listener, sender, listener_stop, listener_token))
        {
            Ok(worker) => worker,
            Err(error) => {
                let _ = fs::remove_file(&runtime_descriptor);
                return Err(error).context("无法启动物理命令接口");
            }
        };

        let simulation_stop = stop.clone();
        let tick_hz = config.tick_hz;
        let max_speed = config.max_speed;
        let simulation_events = events.clone();
        let simulation_thread = match thread::Builder::new()
            .name("physics-simulation".into())
            .stack_size(512 * 1024)
            .spawn(move || {
                simulation_loop(
                    bodies,
                    receiver,
                    SimulationRuntime {
                        stop: simulation_stop,
                        events: simulation_events,
                        tick_hz,
                        max_speed,
                        pressure,
                        ui_thread_id,
                        position_sender,
                    },
                )
            }) {
            Ok(worker) => worker,
            Err(error) => {
                stop.store(true, Ordering::Release);
                let _ = listener_thread.join();
                let _ = fs::remove_file(&runtime_descriptor);
                return Err(error).context("无法启动物理模拟线程");
            }
        };

        events.emit_transient(
            "physics.ready",
            None,
            json!({
                "protocolVersion": PHYSICS_PROTOCOL_VERSION,
                "commandPort": config.command_port,
                "tickHz": tick_hz,
                "bodyCount": body_count,
                "maxCommandBytes": MAX_COMMAND_BYTES,
                "maxPendingCommands": MAX_PENDING_COMMANDS,
                "maxCommandsPerTick": MAX_COMMANDS_PER_TICK,
                "commandDeadlineMs": COMMAND_DEADLINE.as_millis(),
            }),
        );
        Ok(Some(Self {
            stop,
            listener: Some(listener_thread),
            simulation: Some(simulation_thread),
            runtime_descriptor,
        }))
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
        if let Some(simulation) = self.simulation.take() {
            let _ = simulation.join();
        }
        let _ = fs::remove_file(&self.runtime_descriptor);
    }

    pub fn shutdown(mut self) {
        self.stop();
    }
}

impl Drop for PhysicsHub {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn notify_layout_changed() {
    LAYOUT_EPOCH.fetch_add(1, Ordering::AcqRel);
}

pub fn invoke_cli(args: &[String]) -> Result<()> {
    let descriptor_path = physics_runtime_descriptor();
    let descriptor = read_runtime_descriptor(&descriptor_path)?;
    if descriptor.protocol_version != PHYSICS_PROTOCOL_VERSION {
        anyhow::bail!("物理接口协议版本不兼容");
    }
    if descriptor.host != "127.0.0.1" || descriptor.process_id == 0 {
        anyhow::bail!("物理接口运行描述不是有效的本机实例");
    }
    let value = |name: &str| {
        args.iter().enumerate().find_map(|(index, value)| {
            (value == name)
                .then(|| args.get(index + 1).map(String::as_str))
                .flatten()
                .or_else(|| value.strip_prefix(&format!("{name}=")))
        })
    };
    let command = value("--command").unwrap_or("snapshot");
    let region_id = value("--region").unwrap_or("");
    let x = value("--x")
        .unwrap_or("0")
        .parse::<f64>()
        .context("--x 无效")?;
    let y = value("--y")
        .unwrap_or("0")
        .parse::<f64>()
        .context("--y 无效")?;
    let mut stream = TcpStream::connect((descriptor.host.as_str(), descriptor.command_port))
        .context("无法连接物理接口")?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut encoded = serde_json::to_vec(&json!({
        "protocolVersion":PHYSICS_PROTOCOL_VERSION,
        "token":descriptor.token,
        "command":command,
        "regionId":region_id,
        "x":x,
        "y":y,
    }))?;
    encoded.push(b'\n');
    stream.write_all(&encoded)?;
    stream.flush()?;
    stream.shutdown(Shutdown::Write)?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    if response.trim().is_empty() {
        anyhow::bail!("物理接口没有返回响应");
    }
    let response_value: Value =
        serde_json::from_str(response.trim()).context("物理接口响应无效")?;
    if response_value.get("ok").and_then(Value::as_bool) != Some(true) {
        let message = response_value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("物理命令执行失败");
        anyhow::bail!("{message}");
    }
    println!("{}", serde_json::to_string(&response_value)?);
    Ok(())
}

fn command_listener(
    listener: TcpListener,
    sender: SyncSender<QueuedCommand>,
    stop: Arc<AtomicBool>,
    token: String,
) {
    let active = Arc::new(AtomicUsize::new(0));
    let mut workers: Vec<JoinHandle<()>> = Vec::new();
    while !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((mut stream, _)) if active.load(Ordering::Acquire) >= MAX_COMMAND_CLIENTS => {
                let mut encoded = serde_json::to_vec(&error("物理命令并发连接过多"))
                    .unwrap_or_else(|_| b"{\"ok\":false}".to_vec());
                encoded.push(b'\n');
                let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                let _ = stream.write_all(&encoded);
            }
            Ok((stream, _)) => {
                active.fetch_add(1, Ordering::AcqRel);
                let worker_active = active.clone();
                let worker_sender = sender.clone();
                let worker_token = token.clone();
                match thread::Builder::new()
                    .name("physics-command-client".into())
                    .stack_size(128 * 1024)
                    .spawn(move || {
                        handle_command_client(stream, &worker_sender, &worker_token);
                        worker_active.fetch_sub(1, Ordering::AcqRel);
                    }) {
                    Ok(worker) => workers.push(worker),
                    Err(_) => {
                        active.fetch_sub(1, Ordering::AcqRel);
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => thread::sleep(Duration::from_millis(25)),
        }
        let mut index = 0;
        while index < workers.len() {
            if workers[index].is_finished() {
                let worker = workers.swap_remove(index);
                let _ = worker.join();
            } else {
                index += 1;
            }
        }
    }
    for worker in workers {
        let _ = worker.join();
    }
}

fn handle_command_client(mut stream: TcpStream, sender: &SyncSender<QueuedCommand>, token: &str) {
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let response = match read_command(&mut stream, token) {
        Ok(request) => {
            let request_id = next_command_request_id();
            let deadline = Instant::now() + COMMAND_DEADLINE;
            let state = Arc::new(AtomicU8::new(COMMAND_PENDING));
            let (response_sender, response_receiver) = mpsc::channel();
            match sender.try_send(QueuedCommand {
                request_id,
                request,
                response: response_sender,
                deadline,
                state: state.clone(),
            }) {
                Ok(()) => wait_for_command_response(
                    response_receiver,
                    state.as_ref(),
                    deadline,
                    request_id,
                ),
                Err(TrySendError::Full(command)) => {
                    command.state.store(COMMAND_CANCELLED, Ordering::Release);
                    command_error(request_id, "物理命令队列已满")
                }
                Err(TrySendError::Disconnected(command)) => {
                    command.state.store(COMMAND_CANCELLED, Ordering::Release);
                    command_error(request_id, "物理模拟不可用")
                }
            }
        }
        Err(response) => response,
    };
    let mut encoded = serde_json::to_vec(&response).unwrap_or_else(|_| b"{\"ok\":false}".to_vec());
    encoded.push(b'\n');
    let _ = stream.write_all(&encoded);
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Write);
}

fn next_command_request_id() -> u64 {
    COMMAND_REQUEST_SEQUENCE
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1)
}

fn wait_for_command_response(
    receiver: mpsc::Receiver<Value>,
    state: &AtomicU8,
    deadline: Instant,
    request_id: u64,
) -> Value {
    match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(response) => response,
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            let _ = state.compare_exchange(
                COMMAND_PENDING,
                COMMAND_CANCELLED,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
            command_error(request_id, "物理模拟响应通道中断")
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            match state.compare_exchange(
                COMMAND_PENDING,
                COMMAND_CANCELLED,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => command_error(request_id, "物理命令已过期，未执行"),
                Err(COMMAND_EXECUTING | COMMAND_COMPLETED) => receiver
                    .recv_timeout(COMMAND_RESPONSE_GRACE)
                    .unwrap_or_else(|_| command_error(request_id, "物理命令执行后未返回响应")),
                Err(COMMAND_CANCELLED) => receiver
                    .recv_timeout(COMMAND_RESPONSE_GRACE)
                    .unwrap_or_else(|_| command_error(request_id, "物理命令已过期，未执行")),
                Err(_) => command_error(request_id, "物理命令状态无效"),
            }
        }
    }
}

fn read_command(
    stream: &mut TcpStream,
    expected_token: &str,
) -> std::result::Result<PhysicsRequest, Value> {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let deadline = Instant::now() + Duration::from_millis(500);
    let mut bytes = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 1024];
    while bytes.len() as u64 <= MAX_COMMAND_BYTES {
        if Instant::now() >= deadline {
            return Err(error("物理命令超过总读取时限"));
        }
        let count = match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => count,
            Err(_) => return Err(error("物理命令读取超时或连接中断")),
        };
        bytes.extend_from_slice(&chunk[..count]);
        if bytes.contains(&b'\n') {
            break;
        }
    }
    if bytes.len() as u64 > MAX_COMMAND_BYTES {
        return Err(error("物理命令超过大小上限"));
    }
    let line_end = bytes
        .iter()
        .position(|byte| *byte == b'\n')
        .unwrap_or(bytes.len());
    let request: PhysicsRequest = match serde_json::from_slice(&bytes[..line_end]) {
        Ok(request) => request,
        Err(_) => return Err(error("物理命令不是有效 JSON")),
    };
    if request.protocol_version != PHYSICS_PROTOCOL_VERSION {
        return Err(error("物理协议版本不兼容"));
    }
    if request.token != expected_token {
        return Err(error("物理命令令牌无效"));
    }
    if !request.x.is_finite() || !request.y.is_finite() {
        return Err(error("物理命令坐标必须是有限数值"));
    }
    Ok(request)
}

struct SimulationRuntime {
    stop: Arc<AtomicBool>,
    events: EventHub,
    tick_hz: u32,
    max_speed: f64,
    pressure: ResourcePressure,
    ui_thread_id: u32,
    position_sender: SyncSender<PositionUpdate>,
}

fn simulation_loop(
    mut bodies: HashMap<String, Body>,
    receiver: mpsc::Receiver<QueuedCommand>,
    runtime: SimulationRuntime,
) {
    let SimulationRuntime {
        stop,
        events,
        tick_hz,
        max_speed,
        pressure,
        ui_thread_id,
        position_sender,
    } = runtime;
    let mut next_tick = Instant::now();
    let mut sequence = 0_u64;
    let mut layout_epoch = LAYOUT_EPOCH.load(Ordering::Acquire);
    while !stop.load(Ordering::Acquire) {
        for CommandAudit {
            request_id,
            command,
            region_id,
            ok,
            expired,
        } in process_command_batch(&mut bodies, &receiver, max_speed)
        {
            events.emit(
                "physics.command",
                (!region_id.is_empty()).then_some(region_id.as_str()),
                json!({
                    "requestId":request_id,
                    "command":command,
                    "ok":ok,
                    "expired":expired,
                }),
            );
        }
        let current_layout_epoch = LAYOUT_EPOCH.load(Ordering::Acquire);
        if current_layout_epoch != layout_epoch {
            synchronize_body_layouts(&mut bodies);
            layout_epoch = current_layout_epoch;
        }
        let effective_hz = if pressure.is_constrained() {
            (tick_hz / 2).max(15)
        } else {
            tick_hz
        };
        let tick = Duration::from_secs_f64(1.0 / effective_hz as f64);
        let dt = 1.0 / effective_hz as f64;
        let (left, top, right, bottom) = virtual_screen_bounds();
        for body in bodies.values_mut() {
            body.velocity_x = (body.velocity_x + body.gravity_x * dt).clamp(-max_speed, max_speed);
            body.velocity_y = (body.velocity_y + body.gravity_y * dt).clamp(-max_speed, max_speed);
            body.x += body.velocity_x * dt;
            body.y += body.velocity_y * dt;
            let damping = body.damping.powf(60.0 * dt);
            body.velocity_x *= damping;
            body.velocity_y *= damping;
            if body.x < left || body.x + body.width > right {
                body.x = body.x.clamp(left, (right - body.width).max(left));
                body.velocity_x = -body.velocity_x * body.restitution;
            }
            if body.y < top || body.y + body.height > bottom {
                body.y = body.y.clamp(top, (bottom - body.height).max(top));
                body.velocity_y = -body.velocity_y * body.restitution;
            }
            if body.gravity_x == 0.0 && body.velocity_x.abs() < 0.01 {
                body.velocity_x = 0.0;
            }
            if body.gravity_y == 0.0 && body.velocity_y.abs() < 0.01 {
                body.velocity_y = 0.0;
            }
            let rendered_x = body.x.round() as i32;
            let rendered_y = body.y.round() as i32;
            if (rendered_x != body.rendered_x || rendered_y != body.rendered_y)
                && position_sender
                    .try_send(PositionUpdate {
                        hwnd: body.hwnd,
                        x: rendered_x,
                        y: rendered_y,
                    })
                    .is_ok()
            {
                body.rendered_x = rendered_x;
                body.rendered_y = rendered_y;
                unsafe {
                    let _ = PostThreadMessageW(
                        ui_thread_id,
                        WM_PHYSICS_POSITION,
                        windows::Win32::Foundation::WPARAM(0),
                        windows::Win32::Foundation::LPARAM(0),
                    );
                }
            }
        }
        sequence = sequence.wrapping_add(1);
        if sequence.is_multiple_of((effective_hz as u64 / 10).max(1)) {
            events.emit_transient(
                "physics.tick",
                None,
                json!({"bodyCount":bodies.len(),"tickHz":effective_hz,"constrained":pressure.is_constrained()}),
            );
        }
        next_tick += tick;
        thread::sleep(next_tick.saturating_duration_since(Instant::now()));
        if Instant::now().saturating_duration_since(next_tick) > tick * 4 {
            next_tick = Instant::now();
        }
    }
}

fn process_command_batch(
    bodies: &mut HashMap<String, Body>,
    receiver: &mpsc::Receiver<QueuedCommand>,
    max_speed: f64,
) -> Vec<CommandAudit> {
    let mut audits = Vec::with_capacity(MAX_COMMANDS_PER_TICK);
    for _ in 0..MAX_COMMANDS_PER_TICK {
        let Ok(command) = receiver.try_recv() else {
            break;
        };
        let QueuedCommand {
            request_id,
            request,
            response,
            deadline,
            state,
        } = command;
        let expired = !claim_command_for_execution(state.as_ref(), deadline);
        let response_value = if expired {
            expired_command_error(request_id)
        } else {
            let response =
                attach_request_id(apply_command(bodies, &request, max_speed), request_id);
            state.store(COMMAND_COMPLETED, Ordering::Release);
            response
        };
        let ok = response_value.get("ok").and_then(Value::as_bool) == Some(true);
        let _ = response.send(response_value);
        audits.push(CommandAudit {
            request_id,
            command: request.command,
            region_id: request.region_id,
            ok,
            expired,
        });
    }
    audits
}

fn claim_command_for_execution(state: &AtomicU8, deadline: Instant) -> bool {
    if Instant::now() >= deadline {
        let _ = state.compare_exchange(
            COMMAND_PENDING,
            COMMAND_CANCELLED,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        return false;
    }
    if state
        .compare_exchange(
            COMMAND_PENDING,
            COMMAND_EXECUTING,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_err()
    {
        return false;
    }
    if Instant::now() >= deadline {
        state.store(COMMAND_CANCELLED, Ordering::Release);
        return false;
    }
    true
}

fn synchronize_body_layouts(bodies: &mut HashMap<String, Body>) {
    for body in bodies.values_mut() {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(HWND(body.hwnd as *mut c_void), &mut rect) }.is_ok() {
            body.x = rect.left as f64;
            body.y = rect.top as f64;
            body.initial_x = body.x;
            body.initial_y = body.y;
            body.width = (rect.right - rect.left).max(1) as f64;
            body.height = (rect.bottom - rect.top).max(1) as f64;
            body.rendered_x = rect.left;
            body.rendered_y = rect.top;
            body.velocity_x = 0.0;
            body.velocity_y = 0.0;
        }
    }
}

fn apply_command(
    bodies: &mut HashMap<String, Body>,
    request: &PhysicsRequest,
    max_speed: f64,
) -> Value {
    if request.command == "snapshot" {
        return json!({
            "ok":true,
            "protocolVersion":PHYSICS_PROTOCOL_VERSION,
            "bodies":bodies.iter().map(|(id,body)| json!({"regionId":id,"x":body.x,"y":body.y,"velocityX":body.velocity_x,"velocityY":body.velocity_y})).collect::<Vec<_>>()
        });
    }
    let Some(body) = bodies.get_mut(&request.region_id) else {
        return error("目标区域没有启用物理接口");
    };
    match request.command.as_str() {
        "impulse" => {
            body.velocity_x = (body.velocity_x + request.x).clamp(-max_speed, max_speed);
            body.velocity_y = (body.velocity_y + request.y).clamp(-max_speed, max_speed);
        }
        "setVelocity" => {
            body.velocity_x = request.x.clamp(-max_speed, max_speed);
            body.velocity_y = request.y.clamp(-max_speed, max_speed);
        }
        "teleport" => {
            let (left, top, right, bottom) = virtual_screen_bounds();
            body.x = request.x.clamp(left, (right - body.width).max(left));
            body.y = request.y.clamp(top, (bottom - body.height).max(top));
        }
        "reset" => {
            body.x = body.initial_x;
            body.y = body.initial_y;
            body.velocity_x = 0.0;
            body.velocity_y = 0.0;
        }
        _ => return error("未知物理命令"),
    }
    json!({"ok":true,"regionId":request.region_id,"x":body.x,"y":body.y,"velocityX":body.velocity_x,"velocityY":body.velocity_y})
}

fn virtual_screen_bounds() -> (f64, f64, f64, f64) {
    let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } as f64;
    let top = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) } as f64;
    let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) }.max(1) as f64;
    let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) }.max(1) as f64;
    (left, top, left + width, top + height)
}

fn physics_token() -> Result<String> {
    let guid = unsafe { CoCreateGuid() }.context("无法生成物理接口令牌")?;
    Ok(format!("{guid:?}")
        .trim_matches(['{', '}'])
        .replace('-', "")
        .to_ascii_lowercase())
}

fn read_runtime_descriptor(path: &Path) -> Result<RuntimeDescriptor> {
    let mut file =
        fs::File::open(path).with_context(|| format!("物理接口没有运行：{}", path.display()))?;
    let mut encoded = Vec::with_capacity(MAX_RUNTIME_DESCRIPTOR_BYTES);
    (&mut file)
        .take((MAX_RUNTIME_DESCRIPTOR_BYTES + 1) as u64)
        .read_to_end(&mut encoded)
        .with_context(|| format!("无法读取物理接口运行描述：{}", path.display()))?;
    parse_runtime_descriptor(&encoded)
}

fn parse_runtime_descriptor(encoded: &[u8]) -> Result<RuntimeDescriptor> {
    if encoded.len() > MAX_RUNTIME_DESCRIPTOR_BYTES {
        anyhow::bail!(
            "物理接口运行描述超过 {} 字节上限",
            MAX_RUNTIME_DESCRIPTOR_BYTES
        );
    }
    serde_json::from_slice(encoded).context("物理接口运行描述无效")
}

fn write_runtime_descriptor_atomic(path: &Path, encoded: &[u8]) -> Result<()> {
    if encoded.len() > MAX_RUNTIME_DESCRIPTOR_BYTES {
        anyhow::bail!(
            "物理接口运行描述超过 {} 字节上限",
            MAX_RUNTIME_DESCRIPTOR_BYTES
        );
    }
    let (temporary_path, mut temporary_file) = create_runtime_descriptor_temp(path)?;
    let write_result = (|| -> Result<()> {
        temporary_file.write_all(encoded)?;
        temporary_file.sync_all()?;
        Ok(())
    })();
    drop(temporary_file);
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temporary_path);
        return Err(error).with_context(|| {
            format!("无法写入物理接口临时运行描述：{}", temporary_path.display())
        });
    }

    let temporary_wide = wide_path(&temporary_path);
    let destination_wide = wide_path(path);
    let replace_result = unsafe {
        MoveFileExW(
            PCWSTR(temporary_wide.as_ptr()),
            PCWSTR(destination_wide.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if let Err(error) = replace_result {
        let _ = fs::remove_file(&temporary_path);
        return Err(error)
            .with_context(|| format!("无法原子替换物理接口运行描述：{}", path.display()));
    }
    Ok(())
}

fn create_runtime_descriptor_temp(path: &Path) -> Result<(PathBuf, fs::File)> {
    let file_name = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("物理接口运行描述路径缺少文件名"))?;
    for _ in 0..64 {
        let sequence = DESCRIPTOR_TEMP_SEQUENCE
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        let mut temporary_name = file_name.to_os_string();
        temporary_name.push(format!(".{}.{}.tmp", std::process::id(), sequence));
        let temporary_path = path.with_file_name(temporary_name);
        match fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary_path)
        {
            Ok(file) => return Ok((temporary_path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(error).with_context(|| {
                    format!("无法创建物理接口临时运行描述：{}", temporary_path.display())
                });
            }
        }
    }
    anyhow::bail!("无法分配物理接口临时运行描述文件")
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn physics_runtime_descriptor() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("DIYWindows")
        .join("DesktopEngine")
        .join("physics-runtime.json")
}

pub fn clear_runtime_descriptor() {
    let path = physics_runtime_descriptor();
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => {}
    }
}

fn error(message: &str) -> Value {
    json!({"ok":false,"error":message})
}

fn command_error(request_id: u64, message: &str) -> Value {
    json!({"ok":false,"requestId":request_id,"error":message})
}

fn expired_command_error(request_id: u64) -> Value {
    json!({
        "ok":false,
        "requestId":request_id,
        "code":"COMMAND_EXPIRED",
        "error":"物理命令已过期，未执行",
    })
}

fn attach_request_id(mut response: Value, request_id: u64) -> Value {
    if let Value::Object(object) = &mut response {
        object.insert("requestId".into(), Value::from(request_id));
        response
    } else {
        command_error(request_id, "物理模拟返回了无效响应")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_body() -> Body {
        Body {
            hwnd: 0,
            initial_x: 0.0,
            initial_y: 0.0,
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            velocity_x: 0.0,
            velocity_y: 0.0,
            gravity_x: 0.0,
            gravity_y: 0.0,
            damping: 1.0,
            restitution: 1.0,
            rendered_x: 0,
            rendered_y: 0,
        }
    }

    fn test_request(command: &str, x: f64, y: f64) -> PhysicsRequest {
        PhysicsRequest {
            protocol_version: PHYSICS_PROTOCOL_VERSION,
            token: String::new(),
            command: command.into(),
            region_id: "zone".into(),
            x,
            y,
        }
    }

    #[test]
    fn physics_commands_are_bounded() {
        let mut bodies = HashMap::from([("zone".into(), test_body())]);
        let response = apply_command(
            &mut bodies,
            &test_request("impulse", 1000.0, -1000.0),
            100.0,
        );
        assert_eq!(response["velocityX"], 100.0);
        assert_eq!(response["velocityY"], -100.0);
    }

    #[test]
    fn expired_command_does_not_change_body() {
        let mut bodies = HashMap::from([("zone".into(), test_body())]);
        let (sender, receiver) = mpsc::sync_channel(1);
        let (response_sender, response_receiver) = mpsc::channel();
        let state = Arc::new(AtomicU8::new(COMMAND_PENDING));
        sender
            .send(QueuedCommand {
                request_id: 41,
                request: test_request("setVelocity", 80.0, -40.0),
                response: response_sender,
                deadline: Instant::now(),
                state: state.clone(),
            })
            .unwrap();

        let audits = process_command_batch(&mut bodies, &receiver, 100.0);

        assert_eq!(audits.len(), 1);
        assert!(audits[0].expired);
        assert_eq!(state.load(Ordering::Acquire), COMMAND_CANCELLED);
        assert_eq!(bodies["zone"].velocity_x, 0.0);
        assert_eq!(bodies["zone"].velocity_y, 0.0);
        let response = response_receiver.recv().unwrap();
        assert_eq!(response["ok"], false);
        assert_eq!(response["requestId"], 41);
        assert_eq!(response["code"], "COMMAND_EXPIRED");
    }

    #[test]
    fn command_batch_limit_leaves_work_queued() {
        let mut bodies = HashMap::from([("zone".into(), test_body())]);
        let (sender, receiver) = mpsc::sync_channel(MAX_COMMANDS_PER_TICK + 1);
        let mut response_receivers = Vec::new();
        for request_id in 1..=MAX_COMMANDS_PER_TICK as u64 + 1 {
            let (response_sender, response_receiver) = mpsc::channel();
            response_receivers.push(response_receiver);
            sender
                .send(QueuedCommand {
                    request_id,
                    request: test_request("snapshot", 0.0, 0.0),
                    response: response_sender,
                    deadline: Instant::now() + Duration::from_secs(5),
                    state: Arc::new(AtomicU8::new(COMMAND_PENDING)),
                })
                .unwrap();
        }

        let audits = process_command_batch(&mut bodies, &receiver, 100.0);

        assert_eq!(audits.len(), MAX_COMMANDS_PER_TICK);
        let queued = receiver.try_recv().expect("one command must remain queued");
        assert_eq!(queued.request_id, MAX_COMMANDS_PER_TICK as u64 + 1);
        for response in response_receivers.iter().take(MAX_COMMANDS_PER_TICK) {
            assert_eq!(response.recv().unwrap()["ok"], true);
        }
    }

    #[test]
    fn runtime_descriptor_is_atomic_and_bounded() {
        let directory = std::env::temp_dir().join(format!(
            "diy-physics-descriptor-test-{}-{}",
            std::process::id(),
            next_command_request_id()
        ));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("physics-runtime.json");
        let descriptor = serde_json::to_vec(&json!({
            "protocolVersion": PHYSICS_PROTOCOL_VERSION,
            "host": "127.0.0.1",
            "commandPort": 47362,
            "token": "0123456789abcdef0123456789abcdef",
            "processId": 1,
        }))
        .unwrap();

        write_runtime_descriptor_atomic(&path, &descriptor).unwrap();
        let parsed = read_runtime_descriptor(&path).unwrap();
        assert_eq!(parsed.process_id, 1);
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);

        fs::write(&path, vec![b'x'; MAX_RUNTIME_DESCRIPTOR_BYTES + 1]).unwrap();
        assert!(read_runtime_descriptor(&path).is_err());

        fs::remove_file(path).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
