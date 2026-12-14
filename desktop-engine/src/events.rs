use crate::config::ReliabilityConfig;
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};
use windows::Win32::System::Com::CoCreateGuid;

pub const PROTOCOL_VERSION: u32 = 1;
const MAX_AUTH_FRAME_BYTES: usize = 512;
const AUTH_DEADLINE: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineEvent {
    pub protocol_version: u32,
    pub instance_id: String,
    pub sequence: u64,
    pub timestamp_unix_ms: u128,
    pub event: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region_id: Option<String>,
    pub payload: Value,
}

#[derive(Clone)]
pub struct EventHub {
    inner: Arc<EventHubInner>,
}

struct QueuedEvent {
    ingress_order: u64,
    event: String,
    region_id: Option<String>,
    payload: Value,
    persist: bool,
    critical: bool,
    payload_degraded: bool,
}

enum PriorityMessage {
    Event(QueuedEvent),
    FlushAndShutdown(mpsc::Sender<std::result::Result<(), String>>),
}

#[derive(Default)]
struct EventCounters {
    emitted: AtomicU64,
    dropped: AtomicU64,
    oversized: AtomicU64,
    critical_payloads_degraded: AtomicU64,
    rejected_after_shutdown: AtomicU64,
    clients_rejected: AtomicU64,
    slow_clients_disconnected: AtomicU64,
}

struct EventHubInner {
    log_path: PathBuf,
    runtime_descriptor: PathBuf,
    instance_id: String,
    #[cfg(test)]
    listening_port: u16,
    #[cfg(test)]
    authentication_token: String,
    regular_sender: SyncSender<QueuedEvent>,
    priority_sender: SyncSender<PriorityMessage>,
    max_event_bytes: usize,
    accepting: AtomicBool,
    next_ingress_order: AtomicU64,
    submission: Mutex<()>,
    counters: Arc<EventCounters>,
    worker: Mutex<Option<JoinHandle<()>>>,
    shutdown_result: Mutex<Option<std::result::Result<(), String>>>,
    last_log_error: Arc<Mutex<Option<String>>>,
}

impl Drop for EventHubInner {
    fn drop(&mut self) {
        if let Err(error) = self.flush_and_shutdown() {
            eprintln!("事件中心关闭失败：{error:#}");
        }
    }
}

impl EventHubInner {
    fn flush_and_shutdown(&self) -> Result<()> {
        let mut worker_slot = self
            .worker
            .lock()
            .map_err(|_| anyhow!("事件工作线程状态锁已损坏"))?;
        let Some(worker) = worker_slot.take() else {
            return shutdown_result(&self.shutdown_result);
        };

        let (ack_sender, ack_receiver) = mpsc::channel();
        let send_result = {
            let _submission = self
                .submission
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            self.accepting.store(false, Ordering::Release);
            self.priority_sender
                .send(PriorityMessage::FlushAndShutdown(ack_sender))
                .map_err(|_| "事件工作线程已提前退出，无法请求排空".to_owned())
        };

        let acknowledged = match send_result {
            Ok(()) => ack_receiver
                .recv()
                .unwrap_or_else(|_| Err("事件工作线程未返回排空确认".to_owned())),
            Err(error) => Err(error),
        };
        let joined = worker
            .join()
            .map_err(|_| "事件工作线程在关闭时发生 panic".to_owned());
        let result = match (acknowledged, joined) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
            (Err(first), Err(second)) => Err(format!("{first}；{second}")),
        };
        if let Ok(mut stored) = self.shutdown_result.lock() {
            *stored = Some(result.clone());
        }
        let _ = fs::remove_file(&self.runtime_descriptor);
        result.map_err(anyhow::Error::msg)
    }
}

fn shutdown_result(stored: &Mutex<Option<std::result::Result<(), String>>>) -> Result<()> {
    stored
        .lock()
        .map_err(|_| anyhow!("事件关闭结果锁已损坏"))?
        .clone()
        .unwrap_or(Ok(()))
        .map_err(anyhow::Error::msg)
}

impl EventHub {
    pub fn start(port: u16, log_path: PathBuf, reliability: &ReliabilityConfig) -> Result<Self> {
        let log = RotatingLog::open(
            log_path.clone(),
            reliability.max_log_bytes,
            reliability.retained_log_files,
        )?;
        let (regular_sender, regular_receiver) =
            mpsc::sync_channel::<QueuedEvent>(reliability.event_queue_capacity);
        let priority_capacity = (reliability.event_queue_capacity / 8).clamp(4, 64);
        let (priority_sender, priority_receiver) =
            mpsc::sync_channel::<PriorityMessage>(priority_capacity);
        let listener = TcpListener::bind(("127.0.0.1", port))
            .with_context(|| format!("无法监听本地事件端口 127.0.0.1:{port}"))?;
        listener.set_nonblocking(true)?;
        let listening_port = listener.local_addr()?.port();

        let instance_id = format!(
            "{}-{}-{}",
            std::process::id(),
            now_unix_ms(),
            NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed)
        );
        let worker_instance_id = instance_id.clone();
        let authentication_token = event_token()?;
        let worker_token = authentication_token.clone();
        let runtime_descriptor = log_path.with_file_name("events.runtime.json");
        write_runtime_descriptor(
            &runtime_descriptor,
            &json!({
                "protocolVersion": PROTOCOL_VERSION,
                "host": "127.0.0.1",
                "eventPort": listening_port,
                "token": authentication_token,
                "processId": std::process::id(),
                "instanceId": instance_id,
            }),
        )?;
        let counters = Arc::new(EventCounters::default());
        let worker_counters = counters.clone();
        let last_log_error = Arc::new(Mutex::new(None));
        let worker_log_error = last_log_error.clone();
        let max_clients = reliability.max_event_clients;
        let max_event_bytes = reliability.max_event_bytes;
        let worker = thread::Builder::new()
            .name("event-stream".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                event_worker(
                    listener,
                    regular_receiver,
                    priority_receiver,
                    log,
                    worker_instance_id,
                    max_event_bytes,
                    max_clients,
                    worker_counters,
                    worker_log_error,
                    worker_token,
                );
            });
        let worker = match worker {
            Ok(worker) => worker,
            Err(error) => {
                let _ = fs::remove_file(&runtime_descriptor);
                return Err(error.into());
            }
        };

        Ok(Self {
            inner: Arc::new(EventHubInner {
                log_path,
                runtime_descriptor,
                instance_id,
                #[cfg(test)]
                listening_port,
                #[cfg(test)]
                authentication_token,
                regular_sender,
                priority_sender,
                max_event_bytes: reliability.max_event_bytes,
                accepting: AtomicBool::new(true),
                next_ingress_order: AtomicU64::new(1),
                submission: Mutex::new(()),
                counters,
                worker: Mutex::new(Some(worker)),
                shutdown_result: Mutex::new(None),
                last_log_error,
            }),
        })
    }

    pub fn emit(&self, event: impl Into<String>, region_id: Option<&str>, payload: Value) {
        self.emit_internal(event, region_id, payload, true);
    }

    pub fn emit_transient(
        &self,
        event: impl Into<String>,
        region_id: Option<&str>,
        payload: Value,
    ) {
        self.emit_internal(event, region_id, payload, false);
    }

    fn emit_internal(
        &self,
        event: impl Into<String>,
        region_id: Option<&str>,
        payload: Value,
        persist: bool,
    ) {
        let event = event.into();
        let critical = is_critical_event(&event);
        if !self.inner.accepting.load(Ordering::Acquire) {
            self.record_rejected_after_shutdown(critical);
            return;
        }
        let Some(mut queued) = self.prepare_event(event, region_id, payload, persist, critical)
        else {
            return;
        };
        let _submission = self
            .inner
            .submission
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !self.inner.accepting.load(Ordering::Acquire) {
            self.record_rejected_after_shutdown(critical);
            return;
        }
        queued.ingress_order = self
            .inner
            .next_ingress_order
            .fetch_add(1, Ordering::Relaxed);
        if critical {
            if self
                .inner
                .priority_sender
                .send(PriorityMessage::Event(queued))
                .is_err()
            {
                self.inner.counters.dropped.fetch_add(1, Ordering::Relaxed);
                eprintln!("关键事件未送达：事件工作线程已退出");
            }
        } else {
            match self.inner.regular_sender.try_send(queued) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
                    self.inner.counters.dropped.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    fn prepare_event(
        &self,
        event: String,
        region_id: Option<&str>,
        mut payload: Value,
        persist: bool,
        critical: bool,
    ) -> Option<QueuedEvent> {
        let mut region_id = region_id.map(ToOwned::to_owned);
        let mut payload_degraded = false;
        let initial_size = event_size_upper_bound(
            &self.inner.instance_id,
            &event,
            region_id.as_deref(),
            &payload,
        );
        let oversized = match initial_size {
            Ok(size) => size > self.inner.max_event_bytes,
            Err(error) => {
                self.inner.counters.dropped.fetch_add(1, Ordering::Relaxed);
                if critical {
                    eprintln!("关键事件无法序列化：{error}");
                }
                return None;
            }
        };
        if oversized {
            self.inner
                .counters
                .oversized
                .fetch_add(1, Ordering::Relaxed);
            if !critical {
                self.inner.counters.dropped.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            payload = critical_payload_degraded();
            payload_degraded = true;
            self.inner
                .counters
                .critical_payloads_degraded
                .fetch_add(1, Ordering::Relaxed);
            let degraded_size = event_size_upper_bound(
                &self.inner.instance_id,
                &event,
                region_id.as_deref(),
                &payload,
            );
            if !matches!(degraded_size, Ok(size) if size <= self.inner.max_event_bytes) {
                region_id = None;
            }
        }
        Some(QueuedEvent {
            ingress_order: 0,
            event,
            region_id,
            payload,
            persist,
            critical,
            payload_degraded,
        })
    }

    fn record_rejected_after_shutdown(&self, critical: bool) {
        self.inner
            .counters
            .rejected_after_shutdown
            .fetch_add(1, Ordering::Relaxed);
        self.inner.counters.dropped.fetch_add(1, Ordering::Relaxed);
        if critical {
            eprintln!("关键事件未送达：事件中心已开始关闭");
        }
    }

    pub fn engine_started(&self, port: u16, regions: Value, monitors: Value, plugins: Value) {
        self.emit(
            "engine.started",
            None,
            json!({
                "instanceId": self.inner.instance_id,
                "engineVersion": env!("CARGO_PKG_VERSION"),
                "eventPort": port,
                "regions": regions,
                "monitors": monitors,
                "permissions": {
                    "executionLevel": "asInvoker",
                    "uiAccess": false,
                    "automaticElevation": false
                },
                "plugins": plugins
            }),
        );
    }

    pub fn health(&self) -> Value {
        json!({
            "instanceId": self.inner.instance_id,
            "eventsEmitted": self.inner.counters.emitted.load(Ordering::Relaxed),
            "eventsDropped": self.inner.counters.dropped.load(Ordering::Relaxed),
            "eventsOversized": self.inner.counters.oversized.load(Ordering::Relaxed),
            "criticalPayloadsDegraded": self.inner.counters.critical_payloads_degraded.load(Ordering::Relaxed),
            "eventsRejectedAfterShutdown": self.inner.counters.rejected_after_shutdown.load(Ordering::Relaxed),
            "clientsRejected": self.inner.counters.clients_rejected.load(Ordering::Relaxed),
            "slowClientsDisconnected": self.inner.counters.slow_clients_disconnected.load(Ordering::Relaxed),
            "maxEventBytes": self.inner.max_event_bytes,
            "lastLogError": self.inner.last_log_error.lock().ok().and_then(|value| value.clone()),
        })
    }

    pub fn log_path(&self) -> &Path {
        &self.inner.log_path
    }

    #[cfg(test)]
    pub fn listening_port(&self) -> u16 {
        self.inner.listening_port
    }

    #[cfg(test)]
    fn authentication_token(&self) -> &str {
        &self.inner.authentication_token
    }

    pub fn flush_and_shutdown(&self) -> Result<()> {
        self.inner.flush_and_shutdown()
    }
}

static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

fn event_token() -> Result<String> {
    let guid = unsafe { CoCreateGuid() }.context("无法生成事件流令牌")?;
    Ok(format!("{guid:?}")
        .trim_matches(['{', '}'])
        .replace('-', "")
        .to_ascii_lowercase())
}

fn write_runtime_descriptor(path: &Path, descriptor: &Value) -> Result<()> {
    const MAX_DESCRIPTOR_BYTES: usize = 4 * 1024;
    let encoded = serde_json::to_vec_pretty(descriptor)?;
    if encoded.len() > MAX_DESCRIPTOR_BYTES {
        return Err(anyhow!("事件运行描述超过大小上限"));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("无法创建事件运行目录：{}", parent.display()))?;
    }
    let temporary = path.with_file_name(format!(
        ".events.runtime.{}.{}.tmp",
        std::process::id(),
        NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .with_context(|| format!("无法创建事件运行描述：{}", temporary.display()))?;
        file.write_all(&encoded)?;
        file.sync_all()?;
        drop(file);
        let temporary_wide = wide_path(&temporary);
        let destination_wide = wide_path(path);
        unsafe {
            MoveFileExW(
                PCWSTR(temporary_wide.as_ptr()),
                PCWSTR(destination_wide.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .with_context(|| format!("无法原子替换事件运行描述：{}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BorrowedEngineEvent<'a> {
    protocol_version: u32,
    instance_id: &'a str,
    sequence: u64,
    timestamp_unix_ms: u128,
    event: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    region_id: Option<&'a str>,
    payload: &'a Value,
}

fn event_size_upper_bound(
    instance_id: &str,
    event: &str,
    region_id: Option<&str>,
    payload: &Value,
) -> serde_json::Result<usize> {
    serde_json::to_vec(&BorrowedEngineEvent {
        protocol_version: PROTOCOL_VERSION,
        instance_id,
        sequence: u64::MAX,
        timestamp_unix_ms: u128::MAX,
        event,
        region_id,
        payload,
    })
    .map(|encoded| encoded.len())
}

fn critical_payload_degraded() -> Value {
    json!({
        "deliveryDegraded": true,
        "reason": "payload exceeded maxEventBytes"
    })
}

fn is_critical_event(event: &str) -> bool {
    matches!(
        event,
        "action.succeeded" | "action.failed" | "action.cancelled" | "engine.stopped"
    )
}

#[allow(clippy::too_many_arguments)]
fn event_worker(
    listener: TcpListener,
    regular_receiver: Receiver<QueuedEvent>,
    priority_receiver: Receiver<PriorityMessage>,
    mut log: RotatingLog,
    instance_id: String,
    max_event_bytes: usize,
    max_clients: usize,
    counters: Arc<EventCounters>,
    last_log_error: Arc<Mutex<Option<String>>>,
    authentication_token: String,
) {
    let mut clients = Vec::new();
    let mut sequence = 0_u64;
    let mut log_failure = None;
    let mut pending = BTreeMap::new();
    loop {
        accept_clients(&listener, &mut clients, max_clients, &counters);
        authenticate_clients(&mut clients, &authentication_token, &counters);
        flush_clients(&mut clients, &counters);
        let mut shutdown_acknowledge = None;
        loop {
            match priority_receiver.try_recv() {
                Ok(PriorityMessage::Event(event)) => {
                    pending.insert(event.ingress_order, event);
                }
                Ok(PriorityMessage::FlushAndShutdown(acknowledge)) => {
                    shutdown_acknowledge = Some(acknowledge);
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        while let Ok(event) = regular_receiver.try_recv() {
            pending.insert(event.ingress_order, event);
        }
        while let Some((_, event)) = pending.pop_first() {
            process_event(
                event,
                &mut sequence,
                &instance_id,
                max_event_bytes,
                &mut log,
                &mut clients,
                &counters,
                &last_log_error,
                &mut log_failure,
            );
        }
        if let Some(acknowledge) = shutdown_acknowledge {
            drain_client_frames(&mut clients, &counters);
            if let Err(error) = log.flush() {
                remember_log_error(error, &last_log_error, &mut log_failure);
            }
            for client in clients {
                let _ = client.stream.shutdown(Shutdown::Both);
            }
            let result = log_failure.map_or(Ok(()), Err);
            let _ = acknowledge.send(result);
            return;
        }
        match regular_receiver.recv_timeout(Duration::from_millis(25)) {
            Ok(event) => {
                pending.insert(event.ingress_order, event);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn process_event(
    queued: QueuedEvent,
    sequence: &mut u64,
    instance_id: &str,
    max_event_bytes: usize,
    log: &mut RotatingLog,
    clients: &mut Vec<StreamClient>,
    counters: &EventCounters,
    last_log_error: &Mutex<Option<String>>,
    log_failure: &mut Option<String>,
) {
    let next_sequence = sequence.saturating_add(1);
    let mut record = EngineEvent {
        protocol_version: PROTOCOL_VERSION,
        instance_id: instance_id.to_owned(),
        sequence: next_sequence,
        timestamp_unix_ms: now_unix_ms(),
        event: queued.event,
        region_id: queued.region_id,
        payload: queued.payload,
    };
    let mut line = match serde_json::to_string(&record) {
        Ok(line) => line,
        Err(error) => {
            counters.dropped.fetch_add(1, Ordering::Relaxed);
            if queued.critical {
                eprintln!("关键事件无法序列化：{error}");
            }
            return;
        }
    };
    if line.len() > max_event_bytes && queued.critical {
        if !queued.payload_degraded {
            counters.oversized.fetch_add(1, Ordering::Relaxed);
            counters
                .critical_payloads_degraded
                .fetch_add(1, Ordering::Relaxed);
        }
        record.region_id = None;
        record.payload = critical_payload_degraded();
        line = match serde_json::to_string(&record) {
            Ok(line) => line,
            Err(error) => {
                counters.dropped.fetch_add(1, Ordering::Relaxed);
                eprintln!("关键事件降级信封无法序列化：{error}");
                return;
            }
        };
    }
    if line.len() > max_event_bytes {
        if !queued.payload_degraded {
            counters.oversized.fetch_add(1, Ordering::Relaxed);
        }
        counters.dropped.fetch_add(1, Ordering::Relaxed);
        if queued.critical {
            eprintln!("关键事件降级信封仍超过 maxEventBytes，未能送达");
        }
        return;
    }

    *sequence = next_sequence;
    if queued.persist {
        if let Err(error) = log.write_line(&line) {
            remember_log_error(error, last_log_error, log_failure);
        }
    }
    let mut frame = line.into_bytes();
    frame.push(b'\n');
    broadcast(clients, Arc::<[u8]>::from(frame), counters);
    counters.emitted.fetch_add(1, Ordering::Relaxed);
}

fn remember_log_error(
    error: io::Error,
    last_log_error: &Mutex<Option<String>>,
    log_failure: &mut Option<String>,
) {
    let message = error.to_string();
    *log_failure = Some(message.clone());
    if let Ok(mut current) = last_log_error.lock() {
        *current = Some(message);
    }
}

struct PendingFrame {
    bytes: Arc<[u8]>,
    offset: usize,
}

struct StreamClient {
    stream: TcpStream,
    pending: Option<PendingFrame>,
    authenticated: bool,
    auth_buffer: Vec<u8>,
    auth_deadline: Instant,
}

impl StreamClient {
    fn push_frame(&mut self, frame: Arc<[u8]>) -> io::Result<bool> {
        if !self.authenticated {
            return Ok(true);
        }
        push_frame(&mut self.stream, &mut self.pending, frame)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EventAuthRequest {
    protocol_version: u32,
    token: String,
}

fn push_frame<W: Write>(
    writer: &mut W,
    pending: &mut Option<PendingFrame>,
    frame: Arc<[u8]>,
) -> io::Result<bool> {
    if !flush_pending(writer, pending)? {
        return Ok(false);
    }
    *pending = Some(PendingFrame {
        bytes: frame,
        offset: 0,
    });
    let _ = flush_pending(writer, pending)?;
    Ok(true)
}

fn flush_pending<W: Write>(writer: &mut W, pending: &mut Option<PendingFrame>) -> io::Result<bool> {
    loop {
        let Some(frame) = pending.as_mut() else {
            return Ok(true);
        };
        match writer.write(&frame.bytes[frame.offset..]) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::WriteZero, "事件客户端已关闭")),
            Ok(written) => {
                frame.offset += written;
                if frame.offset == frame.bytes.len() {
                    *pending = None;
                    return Ok(true);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(error) => return Err(error),
        }
    }
}

fn accept_clients(
    listener: &TcpListener,
    clients: &mut Vec<StreamClient>,
    maximum: usize,
    counters: &EventCounters,
) {
    for _ in 0..maximum.saturating_mul(2).max(1) {
        match listener.accept() {
            Ok((stream, _)) => {
                if clients.len() >= maximum {
                    counters.clients_rejected.fetch_add(1, Ordering::Relaxed);
                    let _ = stream.shutdown(Shutdown::Both);
                    continue;
                }
                if stream.set_nodelay(true).is_err() || stream.set_nonblocking(true).is_err() {
                    let _ = stream.shutdown(Shutdown::Both);
                    continue;
                }
                clients.push(StreamClient {
                    stream,
                    pending: None,
                    authenticated: false,
                    auth_buffer: Vec::with_capacity(128),
                    auth_deadline: Instant::now() + AUTH_DEADLINE,
                });
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
            Err(_) => break,
        }
    }
}

fn authenticate_clients(
    clients: &mut Vec<StreamClient>,
    expected_token: &str,
    counters: &EventCounters,
) {
    clients.retain_mut(|client| {
        if client.authenticated {
            return true;
        }
        if Instant::now() >= client.auth_deadline {
            counters.clients_rejected.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let mut chunk = [0_u8; 128];
        loop {
            match client.stream.read(&mut chunk) {
                Ok(0) => return false,
                Ok(count) => {
                    client.auth_buffer.extend_from_slice(&chunk[..count]);
                    if client.auth_buffer.len() > MAX_AUTH_FRAME_BYTES {
                        counters.clients_rejected.fetch_add(1, Ordering::Relaxed);
                        return false;
                    }
                    if let Some(end) = client.auth_buffer.iter().position(|byte| *byte == b'\n') {
                        if end + 1 != client.auth_buffer.len() {
                            counters.clients_rejected.fetch_add(1, Ordering::Relaxed);
                            return false;
                        }
                        let request =
                            serde_json::from_slice::<EventAuthRequest>(&client.auth_buffer[..end]);
                        match request {
                            Ok(request)
                                if request.protocol_version == PROTOCOL_VERSION
                                    && constant_time_eq(
                                        request.token.as_bytes(),
                                        expected_token.as_bytes(),
                                    ) =>
                            {
                                client.authenticated = true;
                                client.auth_buffer.clear();
                                let acknowledge = Arc::<[u8]>::from(
                                    b"{\"ok\":true,\"protocolVersion\":1,\"stream\":\"events\"}\n"
                                        .as_slice(),
                                );
                                if client.push_frame(acknowledge).is_err() {
                                    return false;
                                }
                                return true;
                            }
                            _ => {
                                counters.clients_rejected.fetch_add(1, Ordering::Relaxed);
                                return false;
                            }
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return true,
                Err(_) => return false,
            }
        }
    });
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    let mut difference = left.len() ^ right.len();
    for index in 0..left.len().max(right.len()) {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        difference |= usize::from(a ^ b);
    }
    difference == 0
}

fn flush_clients(clients: &mut Vec<StreamClient>, counters: &EventCounters) {
    clients.retain_mut(
        |client| match flush_pending(&mut client.stream, &mut client.pending) {
            Ok(_) => true,
            Err(_) => {
                counters
                    .slow_clients_disconnected
                    .fetch_add(1, Ordering::Relaxed);
                false
            }
        },
    );
}

fn broadcast(clients: &mut Vec<StreamClient>, frame: Arc<[u8]>, counters: &EventCounters) {
    clients.retain_mut(|client| match client.push_frame(frame.clone()) {
        Ok(true) => true,
        Ok(false) | Err(_) => {
            counters
                .slow_clients_disconnected
                .fetch_add(1, Ordering::Relaxed);
            false
        }
    });
}

fn drain_client_frames(clients: &mut Vec<StreamClient>, counters: &EventCounters) {
    let deadline = Instant::now() + Duration::from_millis(250);
    while clients.iter().any(|client| client.pending.is_some()) && Instant::now() < deadline {
        flush_clients(clients, counters);
        if clients.iter().any(|client| client.pending.is_some()) {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

struct RotatingLog {
    path: PathBuf,
    file: Option<File>,
    bytes: u64,
    max_bytes: u64,
    retained_files: usize,
}

impl RotatingLog {
    fn open(path: PathBuf, max_bytes: u64, retained_files: usize) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("无法创建日志目录：{}", parent.display()))?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("无法打开日志：{}", path.display()))?;
        let bytes = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
        Ok(Self {
            path,
            file: Some(file),
            bytes,
            max_bytes,
            retained_files,
        })
    }

    fn write_line(&mut self, line: &str) -> io::Result<()> {
        let required = line.len() as u64 + 1;
        if self.bytes > 0 && self.bytes.saturating_add(required) > self.max_bytes {
            self.rotate()?;
        }
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("日志文件不可用"))?;
        file.write_all(line.as_bytes())?;
        file.write_all(b"\n")?;
        self.bytes = self.bytes.saturating_add(required);
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(file) = self.file.as_mut() {
            file.flush()?;
            file.sync_data()
        } else {
            Ok(())
        }
    }

    fn rotate(&mut self) -> io::Result<()> {
        if let Some(mut file) = self.file.take() {
            file.flush()?;
            file.sync_data()?;
            drop(file);
        }
        let rotation_result = (|| {
            for index in (1..=self.retained_files).rev() {
                let source = if index == 1 {
                    self.path.clone()
                } else {
                    archive_path(&self.path, index - 1)
                };
                let destination = archive_path(&self.path, index);
                if !source.exists() {
                    continue;
                }
                if destination.exists() {
                    fs::remove_file(&destination)?;
                }
                fs::rename(source, destination)?;
            }
            Ok(())
        })();
        let reopened = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path);
        match reopened {
            Ok(file) => {
                self.bytes = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
                self.file = Some(file);
            }
            Err(error) => return Err(error),
        }
        rotation_result
    }
}

fn archive_path(path: &Path, index: usize) -> PathBuf {
    let mut value: OsString = path.as_os_str().to_owned();
    value.push(format!(".{index}"));
    PathBuf::from(value)
}

fn now_unix_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read};

    static NEXT_TEST_DIRECTORY: AtomicU64 = AtomicU64::new(1);

    fn test_directory(label: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "diy-desktop-engine-{label}-{}-{}-{}",
            std::process::id(),
            now_unix_ms(),
            NEXT_TEST_DIRECTORY.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).unwrap();
        directory
    }

    fn read_events(path: &Path) -> Vec<Value> {
        fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn remove_event_log(directory: PathBuf, path: &Path) {
        fs::remove_file(path).unwrap();
        for index in 1..=20 {
            let archive = archive_path(path, index);
            if archive.is_file() {
                fs::remove_file(archive).unwrap();
            }
        }
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn archive_name_preserves_original_extension() {
        assert_eq!(
            archive_path(Path::new("events.jsonl"), 3),
            PathBuf::from("events.jsonl.3")
        );
    }

    #[test]
    fn log_rotates_without_overwriting_active_file() {
        let directory = test_directory("log-rotation");
        let path = directory.join("events.jsonl");
        let mut log = RotatingLog::open(path.clone(), 6, 2).unwrap();
        log.write_line("1234").unwrap();
        log.write_line("5678").unwrap();
        log.flush().unwrap();
        drop(log);
        assert!(path.is_file());
        assert!(archive_path(&path, 1).is_file());
        fs::remove_file(&path).unwrap();
        fs::remove_file(archive_path(&path, 1)).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn transient_events_are_stream_only_and_oversized_events_are_dropped() {
        let directory = test_directory("stream-only");
        let path = directory.join("events.jsonl");
        let reliability = ReliabilityConfig {
            event_queue_capacity: 64,
            max_event_bytes: 1024,
            ..ReliabilityConfig::default()
        };
        let hub = EventHub::start(0, path.clone(), &reliability).unwrap();
        hub.emit("persistent", None, json!({"ok": true}));
        hub.emit_transient("transient", None, json!({"ok": true}));
        hub.emit("oversized", None, json!({"value": "x".repeat(2048)}));
        assert_eq!(hub.health()["eventsOversized"], 1);
        hub.flush_and_shutdown().unwrap();
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.contains("persistent"));
        assert!(!content.contains("transient"));
        assert!(!content.contains("oversized"));
        remove_event_log(directory, &path);
    }

    #[test]
    fn concurrent_producers_receive_worker_ordered_sequences_and_instance_ids() {
        let directory = test_directory("concurrent-sequence");
        let path = directory.join("events.jsonl");
        let reliability = ReliabilityConfig {
            event_queue_capacity: 2_048,
            max_event_bytes: 4_096,
            ..ReliabilityConfig::default()
        };
        let hub = EventHub::start(0, path.clone(), &reliability).unwrap();
        let workers: Vec<_> = (0..8)
            .map(|worker_id| {
                let events = hub.clone();
                thread::spawn(move || {
                    for event_id in 0..100 {
                        events.emit(
                            "test.concurrent",
                            None,
                            json!({"worker": worker_id, "event": event_id}),
                        );
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(hub.health()["eventsDropped"], 0);
        hub.flush_and_shutdown().unwrap();

        let records = read_events(&path);
        assert_eq!(records.len(), 800);
        let instance_id = records[0]["instanceId"].as_str().unwrap();
        assert!(!instance_id.is_empty());
        for (index, record) in records.iter().enumerate() {
            assert_eq!(record["sequence"].as_u64(), Some(index as u64 + 1));
            assert_eq!(record["instanceId"].as_str(), Some(instance_id));
        }
        remove_event_log(directory, &path);
    }

    #[test]
    fn terminal_events_survive_a_full_regular_queue_and_remain_ordered() {
        let directory = test_directory("reserved-terminal-queue");
        let path = directory.join("events.jsonl");
        let reliability = ReliabilityConfig {
            event_queue_capacity: 1,
            max_event_bytes: 2_048,
            max_log_bytes: 64 * 1024,
            retained_log_files: 20,
            ..ReliabilityConfig::default()
        };
        let hub = EventHub::start(0, path.clone(), &reliability).unwrap();
        let producers: Vec<_> = (0..8)
            .map(|producer| {
                let events = hub.clone();
                thread::spawn(move || {
                    for item in 0..1_000 {
                        events.emit(
                            "load.normal",
                            None,
                            json!({"producer": producer, "item": item}),
                        );
                    }
                })
            })
            .collect();
        for producer in producers {
            producer.join().unwrap();
        }
        assert!(hub.health()["eventsDropped"].as_u64().unwrap() > 0);
        hub.emit(
            "action.succeeded",
            Some("zone"),
            json!({"requestId": "terminal-under-load"}),
        );
        hub.emit("engine.stopped", None, json!({"reason": "test"}));
        hub.flush_and_shutdown().unwrap();

        let records = read_events(&path);
        let tail: Vec<_> = records
            .iter()
            .rev()
            .take(2)
            .map(|record| record["event"].as_str().unwrap())
            .collect();
        assert_eq!(tail, ["engine.stopped", "action.succeeded"]);
        remove_event_log(directory, &path);
    }

    #[test]
    fn oversized_terminal_event_is_delivered_with_a_degraded_payload() {
        let directory = test_directory("degraded-terminal");
        let path = directory.join("events.jsonl");
        let reliability = ReliabilityConfig {
            event_queue_capacity: 64,
            max_event_bytes: 1_024,
            ..ReliabilityConfig::default()
        };
        let hub = EventHub::start(0, path.clone(), &reliability).unwrap();
        hub.emit(
            "action.failed",
            Some("zone"),
            json!({"requestId": "large", "diagnostic": "x".repeat(4_096)}),
        );
        hub.flush_and_shutdown().unwrap();
        let health = hub.health();
        assert_eq!(health["eventsDropped"], 0);
        assert_eq!(health["eventsOversized"], 1);
        assert_eq!(health["criticalPayloadsDegraded"], 1);

        let records = read_events(&path);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["event"], "action.failed");
        assert_eq!(records[0]["payload"]["deliveryDegraded"], true);
        remove_event_log(directory, &path);
    }

    #[test]
    fn flush_ack_is_idempotent_and_persists_engine_stopped_last() {
        let directory = test_directory("flush-ack");
        let path = directory.join("events.jsonl");
        let hub = EventHub::start(0, path.clone(), &ReliabilityConfig::default()).unwrap();
        for item in 0..32 {
            hub.emit("flush.item", None, json!({"item": item}));
        }
        hub.emit("engine.stopped", None, json!({"reason": "test"}));
        hub.flush_and_shutdown().unwrap();
        hub.flush_and_shutdown().unwrap();

        let records = read_events(&path);
        assert_eq!(records.len(), 33);
        assert_eq!(records.last().unwrap()["event"], "engine.stopped");
        for (index, record) in records.iter().enumerate() {
            assert_eq!(record["sequence"].as_u64(), Some(index as u64 + 1));
        }
        remove_event_log(directory, &path);
    }

    #[test]
    fn maximum_clients_rejects_new_connections_without_evicting_existing_client() {
        let directory = test_directory("client-capacity");
        let path = directory.join("events.jsonl");
        let reliability = ReliabilityConfig {
            max_event_clients: 1,
            ..ReliabilityConfig::default()
        };
        let hub = EventHub::start(0, path.clone(), &reliability).unwrap();
        let mut first = TcpStream::connect(("127.0.0.1", hub.listening_port())).unwrap();
        first
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        writeln!(
            first,
            "{{\"protocolVersion\":1,\"token\":\"{}\"}}",
            hub.authentication_token()
        )
        .unwrap();
        let mut first = BufReader::new(first);
        let mut authentication = String::new();
        first.read_line(&mut authentication).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&authentication).unwrap()["ok"],
            true
        );
        hub.emit("client.first", None, json!({}));
        let mut first_line = String::new();
        first.read_line(&mut first_line).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&first_line).unwrap()["event"],
            "client.first"
        );

        let mut second = TcpStream::connect(("127.0.0.1", hub.listening_port())).unwrap();
        second
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while hub.health()["clientsRejected"].as_u64() == Some(0) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(hub.health()["clientsRejected"], 1);
        hub.emit("client.second", None, json!({}));
        hub.flush_and_shutdown().unwrap();

        let mut second_line = String::new();
        first.read_line(&mut second_line).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&second_line).unwrap()["event"],
            "client.second"
        );
        let mut unexpected = [0_u8; 1];
        match second.read(&mut unexpected) {
            Ok(0) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::ConnectionReset
                        | io::ErrorKind::ConnectionAborted
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::WouldBlock
                ) => {}
            result => panic!("被拒绝的客户端收到了事件字节：{result:?}"),
        }
        remove_event_log(directory, &path);
    }

    #[test]
    fn event_stream_rejects_bad_token_and_removes_runtime_descriptor() {
        let directory = test_directory("event-authentication");
        let path = directory.join("events.jsonl");
        let descriptor = directory.join("events.runtime.json");
        let hub = EventHub::start(0, path.clone(), &ReliabilityConfig::default()).unwrap();
        assert!(descriptor.is_file());
        assert!(constant_time_eq(b"same", b"same"));
        assert!(!constant_time_eq(b"same", b"different"));

        let mut client = TcpStream::connect(("127.0.0.1", hub.listening_port())).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        writeln!(client, "{{\"protocolVersion\":1,\"token\":\"invalid\"}}").unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while hub.health()["clientsRejected"].as_u64() == Some(0) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(hub.health()["clientsRejected"], 1);
        hub.flush_and_shutdown().unwrap();
        assert!(!descriptor.exists());
        remove_event_log(directory, &path);
    }

    #[test]
    fn a_partial_frame_is_never_followed_by_the_next_frame() {
        struct PartialThenBlocked {
            bytes: Vec<u8>,
            remaining: usize,
        }

        impl Write for PartialThenBlocked {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                if self.remaining == 0 {
                    return Err(io::Error::from(io::ErrorKind::WouldBlock));
                }
                let count = self.remaining.min(bytes.len());
                self.bytes.extend_from_slice(&bytes[..count]);
                self.remaining -= count;
                Ok(count)
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let first = Arc::<[u8]>::from(&b"{\"event\":\"first\"}\n"[..]);
        let second = Arc::<[u8]>::from(&b"{\"event\":\"second\"}\n"[..]);
        let mut writer = PartialThenBlocked {
            bytes: Vec::new(),
            remaining: 7,
        };
        let mut pending = None;
        assert!(push_frame(&mut writer, &mut pending, first.clone()).unwrap());
        assert!(pending.is_some());
        let prefix = writer.bytes.clone();
        assert!(!push_frame(&mut writer, &mut pending, second).unwrap());
        assert_eq!(writer.bytes, prefix);
        assert_eq!(writer.bytes, first[..writer.bytes.len()]);
    }
}
