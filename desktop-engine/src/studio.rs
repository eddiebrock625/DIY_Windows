use crate::actions;
use crate::config::{self, EngineConfig};
use crate::platform;
use crate::plugins;
use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};
use windows::Win32::System::Com::CoCreateGuid;
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, ReleaseMutex, WaitForSingleObject,
};

const MAX_REQUEST_BYTES: usize = 1024 * 1024;
const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_HEADER_COUNT: usize = 64;
const MAX_HEADER_LINE_BYTES: usize = 8 * 1024;
const MAX_ACTIVE_REQUESTS: usize = 16;
static STUDIO_MUTATION: OnceLock<Mutex<()>> = OnceLock::new();
const STUDIO_MUTATION_MUTEX: windows::core::PCWSTR =
    w!("Local\\DIYWindows.DesktopEngine.StudioMutation");

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct CrossProcessMutation(OwnedHandle);

struct ActiveRequestGuard(Arc<AtomicUsize>);

impl ActiveRequestGuard {
    fn try_acquire(active: Arc<AtomicUsize>) -> Option<Self> {
        let mut current = active.load(Ordering::Acquire);
        loop {
            if current >= MAX_ACTIVE_REQUESTS {
                return None;
            }
            match active.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(Self(active)),
                Err(observed) => current = observed,
            }
        }
    }
}

impl Drop for ActiveRequestGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl CrossProcessMutation {
    fn acquire() -> Result<Self> {
        let handle = unsafe { CreateMutexW(None, false, STUDIO_MUTATION_MUTEX) }
            .context("无法创建 Studio 跨进程事务锁")?;
        let handle = OwnedHandle(handle);
        let wait = unsafe { WaitForSingleObject(handle.0, 15_000) };
        if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
            return Err(anyhow!("另一个 Studio 正在修改配置，请稍后重试"));
        }
        Ok(Self(handle))
    }
}

impl Drop for CrossProcessMutation {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0 .0);
        }
    }
}

pub fn run(argument: Option<&str>) -> Result<()> {
    let config_path = config::resolve_config_path(argument)?;
    EngineConfig::load(&config_path)?;
    with_mutation(|| ensure_recovery_snapshots(&config_path))?;
    let token = session_token()?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).context("无法启动本地设计器")?;
    listener.set_nonblocking(true)?;
    let address = listener.local_addr()?;
    let url = format!("http://127.0.0.1:{}/?token={token}", address.port());
    actions::open_shell_target(&url).context("无法打开系统浏览器")?;
    println!("DIY Desktop Studio 已启动：{url}");
    println!("配置：{}", config_path.display());
    println!("设计器只监听本机；在页面中选择“关闭设计器”即可退出。");

    let stopping = Arc::new(AtomicBool::new(false));
    let active = Arc::new(AtomicUsize::new(0));
    let mut workers = Vec::new();
    while !stopping.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let Some(active_guard) = ActiveRequestGuard::try_acquire(active.clone()) else {
                    let _ = write_json(
                        &mut stream,
                        503,
                        &json!({"ok":false,"error":"设计器并发请求过多"}),
                    );
                    continue;
                };
                let worker_stopping = stopping.clone();
                let worker_token = token.clone();
                let worker_config = config_path.clone();
                workers.push(
                    thread::Builder::new()
                        .name("studio-request".into())
                        .stack_size(256 * 1024)
                        .spawn(move || {
                            let _active_guard = active_guard;
                            let result = (|| -> Result<bool> {
                                stream.set_nonblocking(false)?;
                                stream.set_read_timeout(Some(Duration::from_secs(1)))?;
                                stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                                handle_connection(&mut stream, &worker_token, &worker_config)
                            })();
                            match result {
                                Ok(true) => {}
                                Ok(false) => worker_stopping.store(true, Ordering::Release),
                                Err(error) => eprintln!("设计器忽略无效连接：{error:#}"),
                            }
                        })?,
                );
                workers.retain(|worker| !worker.is_finished());
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => eprintln!("设计器忽略连接错误：{error}"),
        }
    }
    for worker in workers {
        let _ = worker.join();
    }
    println!("DIY Desktop Studio 已关闭");
    Ok(())
}

fn provider_catalog(loaded: &[plugins::LoadedPlugin], trusted_plugin_ids: &[String]) -> Vec<Value> {
    let mut catalog = vec![
        json!({"id":"engine.emit","displayName":"仅发送事件","source":"builtin","parameters":[]}),
        json!({"id":"windows.recycle","displayName":"移入 Windows 回收站","source":"builtin","parameters":[]}),
        json!({"id":"windows.openUri","displayName":"打开 URI / 网页","source":"builtin","parameters":[{"name":"uri","displayName":"URI","required":true,"default":"https://"}]}),
        json!({"id":"windows.openShell","displayName":"打开 Shell 目标","source":"builtin","parameters":[{"name":"target","displayName":"Shell 目标","required":true,"default":"shell:RecycleBinFolder"}]}),
        json!({"id":"windows.openPath","displayName":"打开文件或目录","source":"builtin","parameters":[{"name":"path","displayName":"路径","required":true,"default":""}]}),
    ];
    let mut external: Vec<Value> = plugins::trusted_actions(loaded, trusted_plugin_ids)
        .into_values()
        .map(|action| {
            json!({
                "id": action.descriptor.id,
                "displayName": action.descriptor.display_name,
                "source": "plugin",
                "parameters": action.descriptor.parameters,
            })
        })
        .collect();
    external.sort_by(|left, right| left["id"].as_str().cmp(&right["id"].as_str()));
    catalog.extend(external);
    catalog
}

fn studio_state(config_path: &Path) -> Result<Value> {
    let (engine_config, mut warnings) = EngineConfig::load_with_warnings(config_path)?;
    let base = config_path.parent().unwrap_or(Path::new("."));
    let (loaded, plugin_discovery_warnings) =
        plugins::discover(base, &engine_config.plugin_directories);
    warnings.extend(plugin_discovery_warnings);
    warnings.extend(plugins::binding_warnings(
        &engine_config.regions,
        &loaded,
        &engine_config.trusted_plugin_ids,
    ));
    let desktop_grids = match platform::desktop_grid_snapshots() {
        Ok(grids) => grids,
        Err(error) => {
            warnings.push(format!("无法读取 Windows 桌面图标网格：{error:#}"));
            Vec::new()
        }
    };
    if let Err(error) = platform::validate_region_grid_layouts(&engine_config.regions) {
        warnings.push(format!("Windows 图标网格需要调整：{error:#}"));
    }
    let providers = provider_catalog(&loaded, &engine_config.trusted_plugin_ids);
    Ok(json!({
        "config": engine_config,
        "providers": providers,
        "warnings": warnings,
        "configPath": config_path,
        "engineVersion": env!("CARGO_PKG_VERSION"),
        "engineRunning": platform::engine_is_running(),
        "desktopGrids": desktop_grids,
    }))
}

fn session_token() -> Result<String> {
    let guid = unsafe { CoCreateGuid() }.context("无法生成设计器会话令牌")?;
    Ok(format!("{guid:?}")
        .trim_matches(['{', '}'])
        .replace('-', "")
        .to_ascii_lowercase())
}

fn handle_connection(stream: &mut TcpStream, token: &str, config_path: &Path) -> Result<bool> {
    let request = read_request(stream)?;
    validate_local_request(&request, stream.local_addr()?.port())?;
    let path = request.target.split('?').next().unwrap_or("/");
    if request.method == "GET" && path == "/" {
        if request.target != format!("/?token={token}") {
            write_response(stream, 403, "text/plain; charset=utf-8", b"Forbidden")?;
            return Ok(true);
        }
        let html = STUDIO_HTML.replace("__DIY_TOKEN__", token);
        write_response(stream, 200, "text/html; charset=utf-8", html.as_bytes())?;
        return Ok(true);
    }
    if request.header("x-diy-token") != Some(token) {
        write_json(stream, 403, &json!({"ok":false,"error":"会话令牌无效"}))?;
        return Ok(true);
    }
    match (request.method.as_str(), path) {
        ("GET", "/api/state") => write_json(stream, 200, &studio_state(config_path)?)?,
        ("POST", "/api/engine/start") => write_result(
            stream,
            with_mutation(|| {
                start_engine(config_path).map(|message| json!({"ok":true,"message":message}))
            }),
        )?,
        ("POST", "/api/engine/stop") => write_result(
            stream,
            with_mutation(|| {
                platform::request_engine_shutdown()
                    .map(|()| json!({"ok":true,"message":"停止请求已发送"}))
            }),
        )?,
        ("GET", "/api/folder-color/settings") => write_result(
            stream,
            with_mutation(|| folder_color_command(config_path, &["settings-get"])),
        )?,
        ("POST", "/api/folder-color/settings") => write_result(
            stream,
            with_mutation(|| update_folder_color_settings(config_path, &request.body)),
        )?,
        ("POST", "/api/folder-color/apply") => write_result(
            stream,
            with_mutation(|| apply_folder_color(config_path, &request.body)),
        )?,
        ("POST", "/api/config") => {
            let result = with_mutation(|| -> Result<Value> {
                let candidate: EngineConfig = serde_json::from_slice(&request.body)
                    .context("提交内容不是有效的引擎配置 JSON")?;
                candidate.validate()?;
                platform::validate_region_grid_layouts(&candidate.regions)?;
                save_config_hot(config_path, &candidate)
            });
            write_result(stream, result)?;
        }
        ("POST", "/api/config/rollback") => {
            write_result(
                stream,
                with_mutation(|| rollback_previous_config(config_path)),
            )?;
        }
        ("POST", "/api/safe-mode") => {
            write_result(stream, with_mutation(enter_windows_safe_mode))?;
        }
        ("POST", "/api/close") => {
            write_json(stream, 200, &json!({"ok":true}))?;
            return Ok(false);
        }
        _ => write_json(stream, 404, &json!({"ok":false,"error":"Not found"}))?,
    }
    Ok(true)
}

fn with_mutation<T>(operation: impl FnOnce() -> Result<T>) -> Result<T> {
    let _guard = STUDIO_MUTATION
        .get_or_init(|| Mutex::new(()))
        .lock()
        .map_err(|_| anyhow!("设计器状态锁已损坏"))?;
    let _cross_process = CrossProcessMutation::acquire()?;
    operation()
}

fn write_result(stream: &mut TcpStream, result: Result<Value>) -> Result<()> {
    match result {
        Ok(value) => write_json(stream, 200, &value),
        Err(error) => write_json(
            stream,
            400,
            &json!({"ok":false,"error":format!("{error:#}")}),
        ),
    }
}

fn start_engine(config_path: &Path) -> Result<String> {
    if platform::engine_is_running() {
        return Ok("桌面引擎已经在运行".into());
    }
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let executable = std::env::current_exe().context("无法定位当前主程序")?;
    let ready_name = format!("Local\\DIYWindows.DesktopEngine.Ready.{}", session_token()?);
    let ready_wide: Vec<u16> = ready_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let ready = unsafe { CreateEventW(None, true, false, PCWSTR(ready_wide.as_ptr())) }
        .context("无法创建引擎启动就绪事件")?;
    let ready = OwnedHandle(ready);
    let mut child = Command::new(executable)
        .arg("run")
        .arg("--config")
        .arg(config_path)
        .arg("--ready-event")
        .arg(&ready_name)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .context("无法启动桌面引擎")?;
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if unsafe { WaitForSingleObject(ready.0, 50) } == WAIT_OBJECT_0
            && child.try_wait().context("无法确认桌面引擎状态")?.is_none()
        {
            if let Err(error) = mark_last_known_good(config_path) {
                let _ = platform::request_engine_shutdown();
                let _ = wait_for_engine_state(false, Duration::from_secs(20));
                return Err(error.context("引擎已就绪，但无法记录最后已知良好配置"));
            }
            return Ok("桌面引擎已启动".into());
        }
        if let Some(status) = child.try_wait().context("无法检查桌面引擎状态")? {
            return Err(anyhow!("桌面引擎启动失败，退出码：{status}"));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(anyhow!("桌面引擎未在 15 秒内就绪，候选进程已终止"))
}

fn wait_for_engine_state(running: bool, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        if platform::engine_is_running() == running {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    platform::engine_is_running() == running
}

fn stop_engine_and_wait() -> Result<()> {
    if !platform::engine_is_running() {
        return Ok(());
    }
    platform::request_engine_shutdown()?;
    if wait_for_engine_state(false, Duration::from_secs(20)) {
        Ok(())
    } else {
        Err(anyhow!("桌面引擎未能在 20 秒内安全停止"))
    }
}

fn previous_config_path(path: &Path) -> Result<std::path::PathBuf> {
    config_snapshot_path(path, "previous")
}

fn last_known_good_config_path(path: &Path) -> Result<std::path::PathBuf> {
    config_snapshot_path(path, "last-good")
}

fn factory_safe_config_path(path: &Path) -> Result<std::path::PathBuf> {
    config_snapshot_path(path, "factory-safe")
}

fn config_snapshot_path(path: &Path, suffix: &str) -> Result<std::path::PathBuf> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| anyhow!("配置文件名无效"))?;
    Ok(path.with_file_name(format!("{name}.{suffix}")))
}

fn ensure_recovery_snapshots(path: &Path) -> Result<()> {
    EngineConfig::load(path)?;
    let factory = factory_safe_config_path(path)?;
    if factory.exists() {
        EngineConfig::load(&factory).context("factory-safe 配置已损坏")?;
    } else {
        let factory_config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json"))
                .context("内置 factory-safe 配置无效")?;
        factory_config.validate()?;
        save_config_atomic(&factory, &factory_config)?;
    }
    let last_good = last_known_good_config_path(path)?;
    if last_good.exists() {
        EngineConfig::load(&last_good).context("last-known-good 配置已损坏")?;
    } else {
        let current = config::read_config_bytes(path)?;
        save_bytes_atomic(&last_good, &current)?;
    }
    Ok(())
}

fn mark_last_known_good(path: &Path) -> Result<()> {
    EngineConfig::load(path)?;
    let current = config::read_config_bytes(path)?;
    save_bytes_atomic(&last_known_good_config_path(path)?, &current)
}

fn recover_engine_from_safe_snapshot(path: &Path) -> Result<&'static str> {
    if platform::engine_is_running() {
        stop_engine_and_wait()?;
    }
    let candidates = [
        ("last-known-good", last_known_good_config_path(path)?),
        ("factory-safe", factory_safe_config_path(path)?),
    ];
    let mut failures = Vec::new();
    for (label, snapshot) in candidates {
        match EngineConfig::load(&snapshot) {
            Ok(candidate) => {
                save_config_atomic(path, &candidate)?;
                match start_engine(path) {
                    Ok(_) => return Ok(label),
                    Err(error) => failures.push(format!("{label}: {error:#}")),
                }
            }
            Err(error) => failures.push(format!("{label}: {error:#}")),
        }
    }
    Err(anyhow!(
        "所有安全快照均无法启动；引擎保持停止，Windows 原生桌面不受影响：{}",
        failures.join("；")
    ))
}

fn save_config_hot(path: &Path, candidate: &EngineConfig) -> Result<Value> {
    let old_bytes = config::read_config_bytes(path)?;
    EngineConfig::load(path)?;
    let was_running = platform::engine_is_running();
    let previous = previous_config_path(path)?;
    let previous_before = fs::read(&previous).ok();
    save_bytes_atomic(&previous, &old_bytes)?;
    if let Err(error) = save_config_atomic(path, candidate) {
        restore_optional_snapshot(&previous, previous_before.as_deref());
        return Err(error);
    }

    if !was_running {
        return Ok(
            json!({"ok":true,"message":"配置已保存；上一版本快照已更新","hotReloaded":false}),
        );
    }

    if let Err(error) = stop_engine_and_wait().and_then(|()| start_engine(path).map(|_| ())) {
        save_bytes_atomic(path, &old_bytes).context("新配置失败，且无法恢复上一版本配置")?;
        restore_optional_snapshot(&previous, previous_before.as_deref());
        let recovery = if platform::engine_is_running()
            && !wait_for_engine_state(false, Duration::from_secs(15))
        {
            Err(anyhow!("旧引擎仍未完成退出"))
        } else {
            start_engine(path).map(|_| ())
        };
        let safe_recovery = recovery
            .as_ref()
            .err()
            .map(|_| recover_engine_from_safe_snapshot(path));
        return Err(anyhow!(
            "新配置热切换失败，已恢复上一版本{}{}：{error:#}",
            if recovery.is_ok() {
                "并重新启动"
            } else {
                "，但重新启动也失败"
            },
            safe_recovery.map_or_else(String::new, |result| match result {
                Ok(label) => format!("；已改用 {label}"),
                Err(recovery_error) => format!("；安全恢复失败：{recovery_error:#}"),
            })
        ));
    }
    Ok(json!({"ok":true,"message":"配置已保存并完成热切换","hotReloaded":true}))
}

fn rollback_previous_config(path: &Path) -> Result<Value> {
    let previous = previous_config_path(path)?;
    let candidate = EngineConfig::load(&previous)
        .with_context(|| format!("没有可用的上一版本快照：{}", previous.display()))?;
    let current = config::read_config_bytes(path)?;
    let was_running = platform::engine_is_running();
    if was_running {
        stop_engine_and_wait()?;
    }
    if let Err(error) = save_config_atomic(path, &candidate) {
        let _ = save_bytes_atomic(path, &current);
        if was_running {
            let _ = start_engine(path);
        }
        return Err(error.context("无法恢复上一版本配置"));
    }
    if was_running {
        if let Err(error) = start_engine(path) {
            let _ = stop_engine_and_wait();
            save_bytes_atomic(path, &current)
                .context("上一版本启动失败，且无法恢复当前安全配置")?;
            let recovery = start_engine(path);
            let safe_recovery = recovery
                .as_ref()
                .err()
                .map(|_| recover_engine_from_safe_snapshot(path));
            return Err(anyhow!(
                "上一版本无法启动；当前安全配置已恢复{}{}：{error:#}",
                if recovery.is_ok() {
                    "并重新启动"
                } else {
                    "，但重新启动也失败"
                },
                safe_recovery.map_or_else(String::new, |result| match result {
                    Ok(label) => format!("；已改用 {label}"),
                    Err(recovery_error) => format!("；安全恢复失败：{recovery_error:#}"),
                })
            ));
        }
    }
    save_bytes_atomic(&previous, &current).context("配置已回滚，但无法交换回滚快照")?;
    Ok(json!({"ok":true,"message":"已恢复上一版本配置","hotReloaded":was_running}))
}

fn restore_optional_snapshot(path: &Path, bytes: Option<&[u8]>) {
    if let Some(bytes) = bytes {
        let _ = save_bytes_atomic(path, bytes);
    } else if path.is_file() {
        let _ = fs::remove_file(path);
    }
}

fn enter_windows_safe_mode() -> Result<Value> {
    stop_engine_and_wait()?;
    crate::physics::clear_runtime_descriptor();
    Ok(json!({
        "ok":true,
        "message":"安全模式已启用：所有桌面层和动作均已停止，Windows 原生桌面未被替换",
        "engineRunning":false
    }))
}

fn folder_color_executable(config_path: &Path) -> Result<(std::path::PathBuf, std::path::PathBuf)> {
    let engine_config = EngineConfig::load(config_path)?;
    let base = config_path.parent().unwrap_or(Path::new("."));
    let (loaded, warnings) = plugins::discover(base, &engine_config.plugin_directories);
    let actions = plugins::trusted_actions(&loaded, &engine_config.trusted_plugin_ids);
    let action = actions
        .get("diywindows.folder-color.apply")
        .ok_or_else(|| anyhow!("文件夹颜色组件未安装或未被信任：{}", warnings.join("；")))?;
    Ok((action.executable.clone(), action.plugin_directory.clone()))
}

fn folder_color_command(config_path: &Path, arguments: &[&str]) -> Result<Value> {
    let (executable, directory) = folder_color_executable(config_path)?;
    let output = actions::run_controlled_output(
        &executable,
        &directory,
        arguments,
        Duration::from_secs(15),
        256 * 1024,
    )
    .with_context(|| format!("文件夹颜色操作失败：{}", executable.display()))?;
    if output.stdout.iter().all(u8::is_ascii_whitespace) {
        Ok(json!({"ok":true}))
    } else {
        serde_json::from_slice(&output.stdout).context("文件夹颜色组件返回了无效 JSON")
    }
}

fn string_array<'a>(value: &'a Value, name: &str) -> Result<Vec<&'a str>> {
    value
        .get(name)
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("{name} 必须是字符串数组"))?
        .iter()
        .map(|item| {
            item.as_str()
                .ok_or_else(|| anyhow!("{name} 必须是字符串数组"))
        })
        .collect()
}

fn update_folder_color_settings(config_path: &Path, body: &[u8]) -> Result<Value> {
    let request: Value = serde_json::from_slice(body).context("设置请求不是有效 JSON")?;
    let snapshot = folder_color_command(config_path, &["settings-get"])?;
    if snapshot.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Err(anyhow!("不支持的文件夹颜色设置版本"));
    }
    let preset = request
        .get("activePreset")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("activePreset 缺失"))?;
    let presets = string_array(&snapshot, "availablePresets")?;
    if !presets.contains(&preset) {
        return Err(anyhow!("未知文件夹颜色预设：{preset}"));
    }
    let order = string_array(&request, "colorOrder")?;
    let enabled = string_array(&request, "enabledColors")?;
    const COLORS: [&str; 7] = ["red", "orange", "yellow", "green", "blue", "purple", "gray"];
    let unique_order: HashSet<&str> = order.iter().copied().collect();
    let unique_enabled: HashSet<&str> = enabled.iter().copied().collect();
    if order.len() != COLORS.len()
        || unique_order.len() != COLORS.len()
        || COLORS.iter().any(|color| !unique_order.contains(color))
    {
        return Err(anyhow!("colorOrder 必须完整且不重复地包含 7 种颜色"));
    }
    if enabled.is_empty()
        || enabled.len() > COLORS.len()
        || unique_enabled.len() != enabled.len()
        || enabled.iter().any(|color| !COLORS.contains(color))
    {
        return Err(anyhow!("enabledColors 必须是至少一种已知颜色"));
    }
    let order_csv = order.join(",");
    let enabled_csv = enabled.join(",");
    let result = (|| {
        folder_color_command(config_path, &["settings-set-preset", preset])?;
        folder_color_command(config_path, &["settings-set-order", &order_csv])?;
        folder_color_command(config_path, &["settings-set-colors", &enabled_csv])
    })();
    if let Err(error) = result {
        let old_preset = snapshot
            .get("activePreset")
            .and_then(Value::as_str)
            .unwrap_or("classic");
        let old_order = string_array(&snapshot, "colorOrder")?.join(",");
        let old_enabled = string_array(&snapshot, "enabledColors")?.join(",");
        let rollback = (|| -> Result<()> {
            folder_color_command(config_path, &["settings-set-preset", old_preset])?;
            folder_color_command(config_path, &["settings-set-order", &old_order])?;
            folder_color_command(config_path, &["settings-set-colors", &old_enabled])?;
            Ok(())
        })();
        return Err(anyhow!(
            "文件夹颜色设置未能完整提交，已{}恢复原设置：{error:#}",
            if rollback.is_ok() {
                ""
            } else {
                "尝试但未能"
            }
        ));
    }
    folder_color_command(config_path, &["settings-get"])
}

fn apply_folder_color(config_path: &Path, body: &[u8]) -> Result<Value> {
    let request: Value = serde_json::from_slice(body).context("文件夹颜色请求不是有效 JSON")?;
    let path = request
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| !path.trim().is_empty())
        .ok_or_else(|| anyhow!("请选择目标文件夹"))?;
    if request.get("restore").and_then(Value::as_bool) == Some(true) {
        folder_color_command(config_path, &["restore", path])
    } else {
        let color = request
            .get("color")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("缺少颜色"))?;
        const COLORS: [&str; 7] = ["red", "orange", "yellow", "green", "blue", "purple", "gray"];
        if !COLORS.contains(&color) {
            return Err(anyhow!("未知颜色：{color}"));
        }
        folder_color_command(config_path, &["apply", color, path])
    }
}

struct HttpRequest {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn header_count(&self, name: &str) -> usize {
        self.headers
            .iter()
            .filter(|(key, _)| key.eq_ignore_ascii_case(name))
            .count()
    }
}

fn validate_local_request(request: &HttpRequest, port: u16) -> Result<()> {
    let expected_host = format!("127.0.0.1:{port}");
    if request.header_count("host") != 1 || request.header("host") != Some(&expected_host) {
        return Err(anyhow!("Host 必须是当前 Studio 环回地址"));
    }
    if request.header_count("origin") > 1 {
        return Err(anyhow!("Origin 头重复"));
    }
    if let Some(origin) = request.header("origin") {
        let expected_origin = format!("http://{expected_host}");
        if origin != expected_origin {
            return Err(anyhow!("Origin 与当前 Studio 不同源"));
        }
    }
    if request.header_count("x-diy-token") > 1 {
        return Err(anyhow!("会话令牌头重复"));
    }
    Ok(())
}

fn is_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

type ParsedRequestHead = (String, String, Vec<(String, String)>, usize);

fn parse_request_head(head: &[u8]) -> Result<ParsedRequestHead> {
    if head.is_empty() || !head.is_ascii() {
        return Err(anyhow!("HTTP 请求头必须是 ASCII"));
    }
    let head = std::str::from_utf8(head).context("HTTP 请求头无效")?;
    let bytes = head.as_bytes();
    if bytes.iter().enumerate().any(|(index, byte)| {
        (*byte == b'\n' && (index == 0 || bytes[index - 1] != b'\r'))
            || (*byte == b'\r' && bytes.get(index + 1) != Some(&b'\n'))
    }) {
        return Err(anyhow!("HTTP 请求头必须使用 CRLF 换行"));
    }
    let mut lines = head.split("\r\n");
    let first = lines.next().ok_or_else(|| anyhow!("HTTP 请求行缺失"))?;
    if first.len() > MAX_HEADER_LINE_BYTES {
        return Err(anyhow!("HTTP 请求行过长"));
    }
    let parts: Vec<&str> = first.split(' ').collect();
    if parts.len() != 3
        || parts.iter().any(|part| part.is_empty())
        || !matches!(parts[0], "GET" | "POST")
        || parts[2] != "HTTP/1.1"
        || !parts[1].starts_with('/')
        || parts[1].contains('#')
        || parts[1].bytes().any(|byte| byte <= b' ' || byte == 0x7f)
    {
        return Err(anyhow!("HTTP 请求行无效"));
    }

    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() || line.len() > MAX_HEADER_LINE_BYTES {
            return Err(anyhow!("HTTP 请求头行无效"));
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            return Err(anyhow!("HTTP 折叠请求头不受支持"));
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| anyhow!("HTTP 请求头缺少冒号"))?;
        if !is_header_name(name) {
            return Err(anyhow!("HTTP 请求头名称无效"));
        }
        let value = value.trim_matches([' ', '\t']);
        if value
            .bytes()
            .any(|byte| (byte < b' ' && byte != b'\t') || byte == 0x7f)
        {
            return Err(anyhow!("HTTP 请求头值无效"));
        }
        headers.push((name.to_ascii_lowercase(), value.to_owned()));
        if headers.len() > MAX_HEADER_COUNT {
            return Err(anyhow!("HTTP 请求头数量超过上限"));
        }
    }

    let content_lengths: Vec<&str> = headers
        .iter()
        .filter(|(name, _)| name == "content-length")
        .map(|(_, value)| value.as_str())
        .collect();
    if content_lengths.len() > 1 {
        return Err(anyhow!("重复的 Content-Length 不受支持"));
    }
    if headers.iter().any(|(name, _)| name == "transfer-encoding") {
        return Err(anyhow!("Transfer-Encoding 不受支持"));
    }
    let content_length = content_lengths
        .first()
        .map(|value| {
            if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(anyhow!("Content-Length 无效"));
            }
            value.parse::<usize>().context("Content-Length 无效")
        })
        .transpose()?
        .unwrap_or(0);
    Ok((
        parts[0].to_owned(),
        parts[1].to_owned(),
        headers,
        content_length,
    ))
}

fn read_request(stream: &mut TcpStream) -> Result<HttpRequest> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut data = Vec::with_capacity(8192);
    let mut chunk = [0_u8; 8192];
    let (header_end, content_length) = loop {
        if Instant::now() >= deadline {
            return Err(anyhow!("设计器请求超过总读取时限"));
        }
        let count = stream.read(&mut chunk).context("无法读取设计器请求")?;
        if count == 0 {
            return Err(anyhow!("设计器连接提前关闭"));
        }
        data.extend_from_slice(&chunk[..count]);
        if let Some(position) = find_bytes(&data, b"\r\n\r\n") {
            let header_end = position + 4;
            if header_end > MAX_HEADER_BYTES {
                return Err(anyhow!("HTTP 请求头超过 32 KiB 上限"));
            }
            let (_, _, _, length) = parse_request_head(&data[..position])?;
            if header_end
                .checked_add(length)
                .is_none_or(|total| total > MAX_REQUEST_BYTES)
            {
                return Err(anyhow!("设计器请求超过 1 MiB 上限"));
            }
            break (header_end, length);
        }
        if data.len() > MAX_HEADER_BYTES {
            return Err(anyhow!("HTTP 请求头超过 32 KiB 上限"));
        }
    };
    while data.len() < header_end + content_length {
        if Instant::now() >= deadline {
            return Err(anyhow!("设计器请求正文超过总读取时限"));
        }
        let count = stream.read(&mut chunk).context("无法读取设计器请求正文")?;
        if count == 0 {
            return Err(anyhow!("设计器请求正文不完整"));
        }
        data.extend_from_slice(&chunk[..count]);
    }
    if data.len() != header_end + content_length {
        return Err(anyhow!("单连接只允许一个 HTTP 请求"));
    }
    let (method, target, headers, parsed_length) = parse_request_head(&data[..header_end - 4])?;
    debug_assert_eq!(parsed_length, content_length);
    Ok(HttpRequest {
        method,
        target,
        headers,
        body: data[header_end..header_end + content_length].to_vec(),
    })
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn write_json(stream: &mut TcpStream, status: u16, value: &Value) -> Result<()> {
    write_response(
        stream,
        status,
        "application/json; charset=utf-8",
        &serde_json::to_vec(value)?,
    )
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        503 => "Service Unavailable",
        _ => "Error",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nPragma: no-cache\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nPermissions-Policy: camera=(), microphone=(), geolocation=()\r\nCross-Origin-Opener-Policy: same-origin\r\nCross-Origin-Resource-Policy: same-origin\r\nContent-Security-Policy: default-src 'self'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src 'self' data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; object-src 'none'\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

fn save_config_atomic(path: &Path, config: &EngineConfig) -> Result<()> {
    let mut encoded = serde_json::to_vec_pretty(config)?;
    encoded.push(b'\n');
    save_bytes_atomic(path, &encoded)
}

fn save_bytes_atomic(path: &Path, encoded: &[u8]) -> Result<()> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| anyhow!("配置文件名无效"))?;
    let temporary = path.with_file_name(format!(".{file_name}.studio-{}.tmp", session_token()?));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .with_context(|| format!("无法创建临时配置：{}", temporary.display()))?;
    if let Err(error) = (|| -> Result<()> {
        file.write_all(encoded)?;
        file.sync_all()?;
        drop(file);
        let source = wide_path(&temporary);
        let destination = wide_path(path);
        unsafe {
            MoveFileExW(
                PCWSTR(source.as_ptr()),
                PCWSTR(destination.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .with_context(|| format!("无法替换配置：{}", path.display()))?;
        Ok(())
    })() {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

const STUDIO_HTML: &str = include_str!("studio.html");

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDirectory(std::path::PathBuf);

    impl TestDirectory {
        fn new(label: &str) -> Self {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "diy-studio-{label}-{}-{unique}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn parse_head(raw: &str) -> Result<HttpRequest> {
        let (method, target, headers, content_length) = parse_request_head(raw.as_bytes())?;
        Ok(HttpRequest {
            method,
            target,
            headers,
            body: vec![0; content_length],
        })
    }

    #[test]
    fn studio_has_provider_editor_and_csrf_placeholder() {
        assert!(STUDIO_HTML.contains("__DIY_TOKEN__"));
        assert!(STUDIO_HTML.contains("动作提供器"));
        assert!(STUDIO_HTML.contains("/api/config"));
        assert!(STUDIO_HTML.contains("/api/engine/start"));
        assert!(STUDIO_HTML.contains("/api/config/rollback"));
        assert!(STUDIO_HTML.contains("/api/safe-mode"));
        assert!(STUDIO_HTML.contains("/api/folder-color/settings"));
        assert!(STUDIO_HTML.contains("beginZoneDrag"));
        assert!(STUDIO_HTML.contains("history.replaceState"));
        assert!(STUDIO_HTML.contains("id=\"monitor\""));
        assert!(STUDIO_HTML.contains("normalizeGridBounds"));
        assert!(STUDIO_HTML.contains("nearestFreePlacement"));
        assert!(STUDIO_HTML.contains("desktopGrids"));
        assert!(STUDIO_HTML.contains("moveZoneByKeyboard"));
        assert!(!STUDIO_HTML.contains("sx=20/rect.width"));
    }

    #[test]
    fn recovery_snapshots_are_created_and_last_good_is_replaceable() {
        let directory = TestDirectory::new("recovery-snapshots");
        let path = directory.0.join("config.json");
        fs::write(&path, include_bytes!("../config/default.json")).unwrap();
        ensure_recovery_snapshots(&path).unwrap();
        let factory = factory_safe_config_path(&path).unwrap();
        let last_good = last_known_good_config_path(&path).unwrap();
        EngineConfig::load(&factory).unwrap();
        EngineConfig::load(&last_good).unwrap();

        let mut changed = EngineConfig::load(&path).unwrap();
        changed.regions[0].label = "已验证配置".into();
        save_config_atomic(&path, &changed).unwrap();
        mark_last_known_good(&path).unwrap();
        assert_eq!(
            EngineConfig::load(&last_good).unwrap().regions[0].label,
            "已验证配置"
        );
    }

    #[test]
    fn byte_finder_locates_http_separator() {
        assert_eq!(find_bytes(b"GET / HTTP/1.1\r\n\r\n", b"\r\n\r\n"), Some(14));
    }

    #[test]
    fn strict_request_head_accepts_browser_shape() {
        let request = parse_head(
            "POST /api/config HTTP/1.1\r\nHost: 127.0.0.1:41234\r\nOrigin: http://127.0.0.1:41234\r\nX-DIY-Token: token\r\nContent-Length: 12",
        )
        .unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.target, "/api/config");
        assert_eq!(request.body.len(), 12);
        validate_local_request(&request, 41234).unwrap();
    }

    #[test]
    fn strict_request_line_rejects_ambiguous_forms() {
        for head in [
            "GET  / HTTP/1.1\r\nHost: 127.0.0.1:1",
            "GET / HTTP/1.0\r\nHost: 127.0.0.1:1",
            "GET http://127.0.0.1:1/ HTTP/1.1\r\nHost: 127.0.0.1:1",
            "GET /#fragment HTTP/1.1\r\nHost: 127.0.0.1:1",
            "PUT / HTTP/1.1\r\nHost: 127.0.0.1:1",
        ] {
            assert!(parse_head(head).is_err(), "unexpectedly accepted: {head:?}");
        }
    }

    #[test]
    fn malformed_and_oversized_header_sets_are_rejected() {
        for head in [
            "GET / HTTP/1.1\nHost: 127.0.0.1:1",
            "GET / HTTP/1.1\r\n Host: 127.0.0.1:1",
            "GET / HTTP/1.1\r\nHost 127.0.0.1:1",
            "GET / HTTP/1.1\r\nBad Name: value",
            "GET / HTTP/1.1\r\nHost: value\u{7f}",
        ] {
            assert!(parse_head(head).is_err(), "unexpectedly accepted: {head:?}");
        }

        let many_headers = std::iter::once("GET / HTTP/1.1".to_owned())
            .chain((0..=MAX_HEADER_COUNT).map(|index| format!("X-{index}: value")))
            .collect::<Vec<_>>()
            .join("\r\n");
        assert!(parse_head(&many_headers).is_err());
    }

    #[test]
    fn request_smuggling_headers_are_rejected() {
        for head in [
            "POST / HTTP/1.1\r\nHost: 127.0.0.1:1\r\nContent-Length: 1\r\nContent-Length: 1",
            "POST / HTTP/1.1\r\nHost: 127.0.0.1:1\r\nContent-Length: 1, 1",
            "POST / HTTP/1.1\r\nHost: 127.0.0.1:1\r\nTransfer-Encoding: chunked",
            "POST / HTTP/1.1\r\nHost: 127.0.0.1:1\r\nTransfer-Encoding: identity",
        ] {
            assert!(parse_head(head).is_err(), "unexpectedly accepted: {head:?}");
        }
    }

    #[test]
    fn host_origin_and_token_headers_are_unambiguous_and_same_origin() {
        for head in [
            "GET / HTTP/1.1\r\nHost: localhost:41234",
            "GET / HTTP/1.1\r\nHost: 127.0.0.1:41235",
            "GET / HTTP/1.1\r\nHost: 127.0.0.1:41234\r\nHost: 127.0.0.1:41234",
            "GET / HTTP/1.1\r\nHost: 127.0.0.1:41234\r\nOrigin: http://localhost:41234",
            "GET / HTTP/1.1\r\nHost: 127.0.0.1:41234\r\nOrigin: http://127.0.0.1:41234\r\nOrigin: http://127.0.0.1:41234",
            "GET / HTTP/1.1\r\nHost: 127.0.0.1:41234\r\nX-DIY-Token: one\r\nX-DIY-Token: two",
        ] {
            let request = parse_head(head).unwrap();
            assert!(
                validate_local_request(&request, 41234).is_err(),
                "unexpectedly accepted: {head:?}"
            );
        }
    }

    #[test]
    fn active_request_slots_are_atomic_and_raii_released() {
        let active = Arc::new(AtomicUsize::new(0));
        let guards: Vec<_> = (0..MAX_ACTIVE_REQUESTS)
            .map(|_| ActiveRequestGuard::try_acquire(active.clone()).unwrap())
            .collect();
        assert_eq!(active.load(Ordering::Acquire), MAX_ACTIVE_REQUESTS);
        assert!(ActiveRequestGuard::try_acquire(active.clone()).is_none());
        drop(guards);
        assert_eq!(active.load(Ordering::Acquire), 0);
    }

    #[test]
    fn wide_paths_preserve_unicode_without_lossy_conversion() {
        let path = Path::new(r"D:\配置\图标😀.json");
        let expected: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        assert_eq!(wide_path(path), expected);
    }

    #[test]
    fn responses_apply_local_console_security_policy() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        write_response(&mut server, 200, "text/plain", b"ok").unwrap();
        drop(server);

        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        for expected in [
            "Cache-Control: no-store\r\n",
            "X-Content-Type-Options: nosniff\r\n",
            "X-Frame-Options: DENY\r\n",
            "Referrer-Policy: no-referrer\r\n",
            "Permissions-Policy: camera=(), microphone=(), geolocation=()\r\n",
            "Cross-Origin-Opener-Policy: same-origin\r\n",
            "Cross-Origin-Resource-Policy: same-origin\r\n",
            "frame-ancestors 'none'",
        ] {
            assert!(response.contains(expected), "missing {expected:?}");
        }
    }
}
