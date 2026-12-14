use crate::actions::{self, ActionDispatcher};
use crate::config::{
    self, ActionConfig, BoundsUnit, EngineConfig, InputMode, MonitorSelector, RegionConfig,
};
use crate::events::EventHub;
use crate::physics::{PhysicsHub, PositionUpdate, WM_PHYSICS_POSITION};
use crate::plugins;
use crate::resources::{self, ResourceGovernor, ResourcePressure};
use anyhow::{anyhow, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use windows::core::{implement, w, Ref, BOOL, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, COLORREF, ERROR_ALREADY_EXISTS, HANDLE, HGLOBAL, HWND, LPARAM,
    LRESULT, POINTL, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    EnumDisplayMonitors, FillRect, GetMonitorInfoW, InvalidateRect, Rectangle, SelectObject,
    SetBkMode, SetTextColor, UpdateWindow, DT_CENTER, DT_END_ELLIPSIS, DT_SINGLELINE, DT_VCENTER,
    HDC, HMONITOR, MONITORINFO, MONITORINFOEXW, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, OleUninitialize, RegisterDragDrop,
    ReleaseStgMedium, RevokeDragDrop, DROPEFFECT, DROPEFFECT_COPY,
};
use windows::Win32::System::SystemInformation::{
    GetTickCount64, VerSetConditionMask, VerifyVersionInfoW, IMAGE_FILE_MACHINE,
    IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64, IMAGE_FILE_MACHINE_I386,
    IMAGE_FILE_MACHINE_UNKNOWN, OSVERSIONINFOEXW, VER_BUILDNUMBER, VER_MAJORVERSION,
    VER_MINORVERSION,
};
use windows::Win32::System::SystemServices::{MODIFIERKEYS_FLAGS, VER_GREATER_EQUAL};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, GetCurrentProcess, GetCurrentThreadId, IsWow64Process2, OpenEventW,
    OpenMutexW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE,
    SYNCHRONIZATION_SYNCHRONIZE,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, FindWindowExW,
    FindWindowW, GetClientRect, GetMessageW, GetWindow, LoadCursorW, PeekMessageW, PostQuitMessage,
    PostThreadMessageW, RegisterClassW, RegisterWindowMessageW, SetLayeredWindowAttributes,
    SetTimer, SetWindowPos, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, GW_HWNDPREV,
    HTTRANSPARENT, HWND_BOTTOM, IDC_ARROW, LWA_ALPHA, MONITORINFOF_PRIMARY, MSG, PM_NOREMOVE,
    SM_CXICONSPACING, SM_CYICONSPACING, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_NOZORDER, SW_SHOWNOACTIVATE, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_ERASEBKGND, WM_LBUTTONUP, WM_NCHITTEST, WM_PAINT, WM_QUIT, WM_SETTINGCHANGE, WM_TIMER,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

static REGIONS: OnceLock<Mutex<HashMap<isize, Arc<RegionRuntime>>>> = OnceLock::new();
static ENGINE_EVENTS: OnceLock<Mutex<Option<EventHub>>> = OnceLock::new();
static LAST_LAYOUT_SIGNATURE: AtomicU64 = AtomicU64::new(0);
static LAST_LAYOUT_EVENT_MS: AtomicU64 = AtomicU64::new(0);
static TASKBAR_CREATED_MESSAGE: AtomicU32 = AtomicU32::new(0);
const ENGINE_SHUTDOWN_EVENT_NAME: windows::core::PCWSTR =
    w!("Local\\DIYWindows.DesktopEngine.Shutdown");
const ENGINE_INSTANCE_MUTEX_NAME: windows::core::PCWSTR = w!("Local\\DIYWindows.DesktopEngine");

struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn new(handle: HANDLE) -> Self {
        Self(handle)
    }

    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct UiRuntime {
    ole_initialized: bool,
    windows: Vec<HWND>,
    drop_targets: Vec<IDropTarget>,
}

impl UiRuntime {
    fn after_ole_initialize() -> Self {
        Self {
            ole_initialized: true,
            windows: Vec::new(),
            drop_targets: Vec::new(),
        }
    }

    fn shutdown(&mut self) {
        unsafe {
            for hwnd in &self.windows {
                let _ = RevokeDragDrop(*hwnd);
            }
        }
        self.drop_targets.clear();
        unsafe {
            for hwnd in self.windows.drain(..) {
                let _ = DestroyWindow(hwnd);
            }
            if self.ole_initialized {
                OleUninitialize();
                self.ole_initialized = false;
            }
        }
        if let Some(regions) = REGIONS.get() {
            if let Ok(mut regions) = regions.lock() {
                regions.clear();
            }
        }
    }
}

impl Drop for UiRuntime {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MonitorSnapshot {
    index: usize,
    device: String,
    primary: bool,
    rect: SimpleRect,
    work_area: SimpleRect,
    dpi: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DesktopGridSnapshot {
    index: usize,
    device: String,
    primary: bool,
    dpi: u32,
    screen_width: i32,
    screen_height: i32,
    work_width: i32,
    work_height: i32,
    cell_width: i32,
    cell_height: i32,
    screen_columns: i32,
    screen_rows: i32,
    work_columns: i32,
    work_rows: i32,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SimpleRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct GridSurfaceKey {
    monitor_index: usize,
    use_work_area: bool,
}

#[derive(Clone, Copy, Debug)]
struct GridSpec {
    key: GridSurfaceKey,
    base: SimpleRect,
    cell_width: i32,
    cell_height: i32,
    columns: i32,
    rows: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct GridPlacement {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

#[derive(Clone, Copy, Debug)]
struct ResolvedRegionLayout {
    rect: SimpleRect,
    grid: Option<GridPlacement>,
    requested_grid: Option<GridPlacement>,
    reflowed: bool,
}

impl SimpleRect {
    fn width(self) -> i32 {
        self.right - self.left
    }
    fn height(self) -> i32 {
        self.bottom - self.top
    }
}

struct RegionRuntime {
    order: usize,
    config: RegionConfig,
    active: AtomicBool,
    hwnd: AtomicIsize,
    events: EventHub,
    actions: ActionDispatcher,
    max_drop_items: usize,
    max_drop_path_bytes: usize,
    drag_over_interval_ms: u64,
    last_drag_over_ms: AtomicU64,
    show_label: bool,
    background_color: u32,
    border_color: u32,
    active_background_color: u32,
    active_border_color: u32,
}

impl RegionRuntime {
    fn set_active(&self, active: bool) {
        self.active.store(active, Ordering::Relaxed);
        let hwnd = HWND(self.hwnd.load(Ordering::Relaxed) as *mut c_void);
        if !hwnd.0.is_null() {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
        }
    }

    fn emit(&self, event: &str, payload: Value) {
        self.events.emit(
            event,
            Some(&self.config.id),
            self.decorate_payload(event, payload),
        );
    }

    fn emit_transient(&self, event: &str, payload: Value) {
        self.events.emit_transient(
            event,
            Some(&self.config.id),
            self.decorate_payload(event, payload),
        );
    }

    fn decorate_payload(&self, event: &str, payload: Value) -> Value {
        let animation_id = self.config.animation_bindings.get(event).cloned();
        match payload {
            Value::Object(mut map) => {
                if let Some(animation_id) = animation_id {
                    map.insert("animationId".into(), Value::String(animation_id));
                }
                Value::Object(map)
            }
            value => json!({"value": value, "animationId": animation_id}),
        }
    }

    fn request_action(&self, paths: Vec<PathBuf>) {
        if let Err(error) =
            self.actions
                .submit(self.config.id.clone(), self.config.action.clone(), paths)
        {
            self.emit(
                "action.failed",
                json!({"code": "ACTION_REJECTED", "error": error.to_string(), "permissionPolicy": "no-elevation"}),
            );
        }
    }
}

#[implement(IDropTarget)]
struct RegionDropTarget {
    runtime: Arc<RegionRuntime>,
}

impl IDropTarget_Impl for RegionDropTarget_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _key_state: MODIFIERKEYS_FLAGS,
        _point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let accepted = data.as_ref().is_some_and(data_has_files);
        unsafe {
            if !effect.is_null() {
                *effect = if accepted {
                    DROPEFFECT_COPY
                } else {
                    DROPEFFECT(0)
                };
            }
        }
        self.runtime.set_active(accepted);
        self.runtime
            .emit("drag.enter", json!({"accepted": accepted}));
        Ok(())
    }

    fn DragOver(
        &self,
        _key_state: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        unsafe {
            if !effect.is_null() {
                *effect = if self.runtime.active.load(Ordering::Relaxed) {
                    DROPEFFECT_COPY
                } else {
                    DROPEFFECT(0)
                };
            }
        }
        let now = unsafe { GetTickCount64() };
        let previous = self.runtime.last_drag_over_ms.load(Ordering::Relaxed);
        if now.saturating_sub(previous) >= self.runtime.drag_over_interval_ms {
            self.runtime.last_drag_over_ms.store(now, Ordering::Relaxed);
            self.runtime
                .emit_transient("drag.over", json!({"x": point.x, "y": point.y}));
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        self.runtime.set_active(false);
        self.runtime.emit("drag.leave", json!({}));
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _key_state: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        self.runtime.set_active(false);
        let mut data_rejected = false;
        let paths = match data.as_ref() {
            Some(data) => match extract_file_paths(
                data,
                self.runtime.max_drop_items,
                self.runtime.max_drop_path_bytes,
            ) {
                Ok(paths) => paths,
                Err(error) => {
                    data_rejected = true;
                    self.runtime.emit(
                        "action.failed",
                        json!({"code": "DROP_DATA_REJECTED", "error": error.to_string(), "permissionPolicy": "no-elevation"}),
                    );
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        unsafe {
            if !effect.is_null() {
                *effect = if paths.is_empty() {
                    DROPEFFECT(0)
                } else {
                    DROPEFFECT_COPY
                };
            }
        }
        self.runtime.emit(
            "drag.drop",
            json!({
                "x": point.x,
                "y": point.y,
                "itemCount": paths.len(),
                "containsFiles": !paths.is_empty()
            }),
        );
        if data_rejected {
            return Ok(());
        }
        if paths.is_empty() {
            self.runtime.emit(
                "action.failed",
                json!({"error": "拖放对象不包含文件系统路径"}),
            );
        } else {
            self.runtime.request_action(paths);
        }
        Ok(())
    }
}

pub fn entry() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("studio");
    match command {
        "run" => {
            ensure_supported_windows()?;
            run_engine(
                config_argument(&args)?,
                None,
                named_argument(&args, "--ready-event"),
            )
        }
        "smoke" => {
            ensure_supported_windows()?;
            run_engine(
                config_argument(&args)?,
                Some(Duration::from_millis(duration_argument(&args)?)),
                None,
            )
        }
        "validate" => validate_config(config_argument(&args)?),
        "init-config" => init_config(config_argument(&args)?),
        "doctor" => doctor(config_argument(&args)?),
        "studio" => crate::studio::run(config_argument(&args)?),
        "invoke" => {
            ensure_supported_windows()?;
            invoke_action(&args)
        }
        "internal-recycle-worker" => actions::recycle_worker_entry(),
        "internal-shell-worker" => actions::shell_worker_entry(),
        "physics" => crate::physics::invoke_cli(&args),
        "diagnostics" => crate::diagnostics::run(&args, engine_is_running()),
        "list-monitors" => list_monitors(),
        "help" | "--help" | "-h" => {
            print_help();
            Ok(())
        }
        other => Err(anyhow!("未知命令：{other}。使用 help 查看命令。")),
    }
}

pub(crate) fn engine_is_running() -> bool {
    let Ok(mutex) = (unsafe {
        OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE,
            false,
            ENGINE_INSTANCE_MUTEX_NAME,
        )
    }) else {
        return false;
    };
    let _mutex = OwnedHandle::new(mutex);
    true
}

pub(crate) fn request_engine_shutdown() -> Result<()> {
    let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, ENGINE_SHUTDOWN_EVENT_NAME) }
        .context("桌面引擎当前没有运行")?;
    let event = OwnedHandle::new(event);
    unsafe {
        SetEvent(event.raw()).context("无法向桌面引擎发送停止请求")?;
    }
    Ok(())
}

fn config_argument(args: &[String]) -> Result<Option<&str>> {
    for (index, value) in args.iter().enumerate().skip(1) {
        if value == "--config" {
            return args
                .get(index + 1)
                .map(String::as_str)
                .map(Some)
                .ok_or_else(|| anyhow!("--config 后需要配置文件路径"));
        }
        if let Some(value) = value.strip_prefix("--config=") {
            return Ok(Some(value));
        }
    }
    Ok(args
        .get(1)
        .filter(|value| !value.starts_with('-'))
        .map(String::as_str))
}

fn duration_argument(args: &[String]) -> Result<u64> {
    let mut value = None;
    for (index, argument) in args.iter().enumerate().skip(1) {
        if argument == "--duration-ms" {
            value = args.get(index + 1).map(String::as_str);
            break;
        }
        if let Some(inline) = argument.strip_prefix("--duration-ms=") {
            value = Some(inline);
            break;
        }
    }
    let milliseconds = value
        .unwrap_or("5000")
        .parse::<u64>()
        .context("--duration-ms 必须是整数")?;
    if !(1000..=60_000).contains(&milliseconds) {
        return Err(anyhow!("--duration-ms 必须位于 1000..60000"));
    }
    Ok(milliseconds)
}

fn print_help() {
    println!("DIY Desktop Engine {}", env!("CARGO_PKG_VERSION"));
    println!("  run [--config] [path]       启动桌面区域引擎");
    println!("  smoke [--config path] [--duration-ms 5000]  自动退出冒烟测试");
    println!("  validate [--config] [path]  验证配置与插件清单");
    println!("  doctor [--config] [path]    输出迁移诊断信息");
    println!("  studio [--config] [path]    打开本地桌面设计器");
    println!("  invoke --provider id [--path path] [--parameters JSON]  调用动作提供器");
    println!("  physics --command snapshot|impulse|setVelocity|teleport|reset  调用物理接口");
    println!("  diagnostics export --output <新目录>  导出本机诊断包");
    println!("  diagnostics delete              删除允许列表内的诊断文件");
    println!("  list-monitors         输出显示器、工作区和 DPI");
    println!("  init-config [path]    生成默认配置");
}

fn init_config(argument: Option<&str>) -> Result<()> {
    let path = PathBuf::from(argument.unwrap_or("config.json"));
    config::write_default_config(&path)?;
    println!("已生成配置：{}", path.display());
    Ok(())
}

fn invoke_action(args: &[String]) -> Result<()> {
    let config_path = config::resolve_config_path(config_argument(args)?)?;
    let mut engine_config = EngineConfig::load(&config_path)?;
    let provider = named_argument(args, "--provider")
        .ok_or_else(|| anyhow!("invoke 需要 --provider id"))?
        .to_owned();
    let parameters: BTreeMap<String, Value> = match named_argument(args, "--parameters") {
        Some(raw) => serde_json::from_str(raw).context("--parameters 必须是 JSON 对象")?,
        None => BTreeMap::new(),
    };
    let paths: Vec<PathBuf> = repeated_arguments(args, "--path")
        .into_iter()
        .map(PathBuf::from)
        .collect();
    if paths.len() > engine_config.reliability.max_drop_items {
        return Err(anyhow!(
            "--path 数量超过 maxDropItems={} 上限",
            engine_config.reliability.max_drop_items
        ));
    }
    if actions::path_payload_bytes(&paths)? > engine_config.reliability.max_drop_path_bytes {
        return Err(anyhow!(
            "--path 总字节超过 maxDropPathBytes={} 上限",
            engine_config.reliability.max_drop_path_bytes
        ));
    }
    let action = ActionConfig {
        provider,
        parameters,
    };
    engine_config.regions[0].action = action.clone();
    engine_config.regions[0].input = InputMode::Interactive;
    engine_config.validate()?;
    let base = config_path.parent().unwrap_or(Path::new("."));
    let (loaded, warnings) = plugins::discover(base, &engine_config.plugin_directories);
    if !warnings.is_empty() {
        return Err(anyhow!("插件加载失败：{}", warnings.join("；")));
    }
    let providers = plugins::trusted_actions(&loaded, &engine_config.trusted_plugin_ids);
    let provider_id = action.provider.clone();
    let path_count = paths.len();
    let output = actions::invoke_once(
        action,
        paths,
        providers,
        &engine_config.resource_governance,
        base,
    )?;
    println!(
        "{}",
        serde_json::to_string(&json!({
            "ok": true,
            "provider": provider_id,
            "pathCount": path_count,
            "output": output,
        }))?
    );
    Ok(())
}

fn named_argument<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().enumerate().skip(1).find_map(|(index, value)| {
        if value == name {
            args.get(index + 1).map(String::as_str)
        } else {
            value
                .strip_prefix(name)
                .and_then(|suffix| suffix.strip_prefix('='))
        }
    })
}

fn repeated_arguments<'a>(args: &'a [String], name: &str) -> Vec<&'a str> {
    args.iter()
        .enumerate()
        .skip(1)
        .filter_map(|(index, value)| {
            if value == name {
                args.get(index + 1).map(String::as_str)
            } else {
                value
                    .strip_prefix(name)
                    .and_then(|suffix| suffix.strip_prefix('='))
            }
        })
        .collect()
}

fn validate_config(argument: Option<&str>) -> Result<()> {
    let path = config::resolve_config_path(argument)?;
    let (engine_config, mut warnings) = EngineConfig::load_with_warnings(&path)?;
    let base = path.parent().unwrap_or(Path::new("."));
    let (loaded, plugin_discovery_warnings) =
        plugins::discover(base, &engine_config.plugin_directories);
    warnings.extend(plugin_discovery_warnings);
    warnings.extend(plugins::binding_warnings(
        &engine_config.regions,
        &loaded,
        &engine_config.trusted_plugin_ids,
    ));
    validate_region_grid_layouts(&engine_config.regions)?;
    println!("配置有效：{}", path.display());
    println!(
        "区域：{}，插件：{}",
        engine_config.regions.len(),
        loaded.len()
    );
    for warning in warnings {
        println!("警告：{warning}");
    }
    Ok(())
}

fn list_monitors() -> Result<()> {
    println!("{}", serde_json::to_string_pretty(&enumerate_monitors()?)?);
    Ok(())
}

fn doctor(argument: Option<&str>) -> Result<()> {
    let path = config::resolve_config_path(argument)?;
    let config_result = EngineConfig::load(&path);
    let monitors = enumerate_monitors()?;
    let (region_count, plugin_count, plugin_warnings, log_path, reliability) =
        if let Ok(config) = &config_result {
            let base = path.parent().unwrap_or(Path::new("."));
            let (loaded, mut warnings) = plugins::discover(base, &config.plugin_directories);
            warnings.extend(plugins::binding_warnings(
                &config.regions,
                &loaded,
                &config.trusted_plugin_ids,
            ));
            (
                Some(config.regions.len()),
                Some(loaded.len()),
                warnings,
                Some(resolve_log_path(base, config.log_directory.as_deref())),
                serde_json::to_value(&config.reliability).ok(),
            )
        } else {
            (None, None, Vec::new(), None, None)
        };
    let grid_layout_error = config_result.as_ref().ok().and_then(|config| {
        validate_region_grid_layouts(&config.regions)
            .err()
            .map(|error| format!("{error:#}"))
    });
    let grid_layout_valid = config_result.is_ok() && grid_layout_error.is_none();
    let desktop_grids = desktop_grid_snapshots().unwrap_or_default();
    let report = json!({
        "engineVersion": env!("CARGO_PKG_VERSION"),
        "architecture": std::env::consts::ARCH,
        "systemArchitecture": system_architecture(),
        "operatingSystem": std::env::consts::OS,
        "configPath": path,
        "configValid": config_result.is_ok(),
        "configError": config_result.as_ref().err().map(|error| format!("{error:#}")),
        "regionCount": region_count,
        "pluginCount": plugin_count,
        "pluginWarnings": plugin_warnings,
        "logPath": log_path,
        "reliability": reliability,
        "physics": config_result.as_ref().ok().map(|config| &config.physics),
        "resourceGovernance": config_result.as_ref().ok().map(|config| &config.resource_governance),
        "windowsBaseline": "10.0.17763",
        "windowsBaselineSupported": ensure_supported_windows().is_ok(),
        "resources": resources::snapshot(),
        "monitorCount": monitors.len(),
        "monitors": monitors,
        "desktopGrids": desktop_grids,
        "gridLayoutValid": grid_layout_valid,
        "gridLayoutError": grid_layout_error,
        "permissions": {
            "executionLevel": "asInvoker",
            "uiAccess": false,
            "automaticElevation": false
        }
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn run_engine(
    argument: Option<&str>,
    smoke_duration: Option<Duration>,
    ready_event_name: Option<&str>,
) -> Result<()> {
    let _instance_mutex = OwnedHandle::new(unsafe {
        CreateMutexW(None, true, ENGINE_INSTANCE_MUTEX_NAME).context("无法创建单实例互斥锁")?
    });
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Err(anyhow!("DIY Desktop Engine 已经在当前会话运行"));
    }

    let path = config::resolve_config_path(argument)?;
    let engine_config = EngineConfig::load(&path)?;
    let config_dir = path.parent().unwrap_or(Path::new("."));
    let log_path = resolve_log_path(config_dir, engine_config.log_directory.as_deref());
    let events = EventHub::start(
        engine_config.event_port,
        log_path,
        &engine_config.reliability,
    )?;
    *ENGINE_EVENTS
        .get_or_init(|| Mutex::new(None))
        .lock()
        .expect("engine event registry poisoned") = Some(events.clone());
    let resource_pressure = ResourcePressure::default();
    let main_thread_id = unsafe { GetCurrentThreadId() };
    unsafe {
        let mut message = MSG::default();
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
    }
    let mut resource_governor = ResourceGovernor::start(
        &engine_config.resource_governance,
        events.clone(),
        main_thread_id,
        resource_pressure.clone(),
    )?;
    let (loaded_plugins, mut plugin_warnings) =
        plugins::discover(config_dir, &engine_config.plugin_directories);
    plugin_warnings.extend(plugins::binding_warnings(
        &engine_config.regions,
        &loaded_plugins,
        &engine_config.trusted_plugin_ids,
    ));
    let monitors = enumerate_monitors()?;
    if monitors.is_empty() {
        return Err(anyhow!("Windows 没有返回可用显示器"));
    }
    LAST_LAYOUT_SIGNATURE.store(layout_signature(&monitors), Ordering::Relaxed);
    let layouts = resolve_region_layouts(&engine_config.regions, &monitors)?;
    validate_desktop_surface_budget(
        &layouts,
        engine_config
            .resource_governance
            .max_desktop_surface_megapixels,
    )?;

    let providers = plugins::trusted_actions(&loaded_plugins, &engine_config.trusted_plugin_ids);
    let action_worker = actions::start_worker(
        events.clone(),
        providers,
        actions::ActionWorkerOptions {
            reliability: &engine_config.reliability,
            governance: &engine_config.resource_governance,
            region_ids: engine_config
                .regions
                .iter()
                .filter(|region| region.enabled)
                .map(|region| region.id.clone())
                .collect(),
            pressure: resource_pressure.clone(),
            config_directory: config_dir,
        },
    )?;
    let actions = action_worker.dispatcher();
    events.engine_started(
        engine_config.event_port,
        describe_regions(&engine_config.regions),
        serde_json::to_value(&monitors)?,
        plugins::describe_for_event(
            &loaded_plugins,
            &engine_config.trusted_plugin_ids,
            &plugin_warnings,
        ),
    );
    for warning in &plugin_warnings {
        events.emit(
            "engine.warning",
            None,
            json!({"code": "PLUGIN_WARNING", "message": warning}),
        );
    }
    for region in engine_config.regions.iter().filter(|region| region.enabled) {
        if let Some(layout) = layouts.get(&region.id).filter(|layout| layout.reflowed) {
            events.emit(
                "engine.warning",
                Some(&region.id),
                json!({
                    "code": "LAYOUT_REFLOWED",
                    "message": "请求的 Windows 图标槽位越界或被占用，已稳定移动到最近空位",
                    "requested": layout.requested_grid,
                    "allocated": layout.grid,
                }),
            );
        }
    }

    unsafe {
        OleInitialize(None).context("OLE 初始化失败")?;
    }
    let mut ui_runtime = UiRuntime::after_ole_initialize();
    unsafe {
        register_window_class()?;
    }
    TASKBAR_CREATED_MESSAGE.store(
        unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        Ordering::Relaxed,
    );
    let mut physics_windows = HashMap::new();

    for (order, region) in engine_config
        .regions
        .iter()
        .filter(|region| region.enabled)
        .enumerate()
    {
        let layout = layouts
            .get(&region.id)
            .ok_or_else(|| anyhow!("区域 {} 缺少已解析布局", region.id))?;
        let runtime = Arc::new(RegionRuntime {
            order,
            config: region.clone(),
            active: AtomicBool::new(false),
            hwnd: AtomicIsize::new(0),
            events: events.clone(),
            actions: actions.clone(),
            max_drop_items: engine_config.reliability.max_drop_items,
            max_drop_path_bytes: engine_config.reliability.max_drop_path_bytes,
            drag_over_interval_ms: engine_config.reliability.drag_over_interval_ms,
            last_drag_over_ms: AtomicU64::new(0),
            show_label: engine_config.show_test_labels,
            background_color: config::parse_rgb(&region.appearance.background)?,
            border_color: config::parse_rgb(&region.appearance.border)?,
            active_background_color: config::parse_rgb(&region.appearance.active_background)?,
            active_border_color: config::parse_rgb(&region.appearance.active_border)?,
        });
        let hwnd = create_region_window(&runtime, layout.rect)?;
        runtime.hwnd.store(hwnd.0 as isize, Ordering::Relaxed);
        REGIONS
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .expect("region registry poisoned")
            .insert(hwnd.0 as isize, runtime.clone());

        if matches!(region.input, InputMode::DropOnly | InputMode::Interactive) {
            let target: IDropTarget = RegionDropTarget { runtime }.into();
            unsafe {
                RegisterDragDrop(hwnd, &target).context("无法注册 OLE 拖放区域")?;
            }
            ui_runtime.drop_targets.push(target);
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = UpdateWindow(hwnd);
            let _ = SetTimer(Some(hwnd), 1, 5_000, None);
        }
        let desktop_layer = anchor_desktop_window(hwnd);
        physics_windows.insert(region.id.clone(), hwnd.0 as isize);
        ui_runtime.windows.push(hwnd);
        events.emit(
            "region.ready",
            Some(&region.id),
            json!({
                "input": region.input,
                "action": action_kind(&region.action),
                "desktopLayer": desktop_layer,
                "gridPlacement": layout.grid,
                "layoutReflowed": layout.reflowed,
            }),
        );
    }

    let mut message_loop_failed = false;
    let (position_sender, position_receiver) = mpsc::sync_channel::<PositionUpdate>(1_024);
    let mut physics_hub = PhysicsHub::start(
        &engine_config.physics,
        &engine_config.regions,
        &physics_windows,
        events.clone(),
        resource_pressure.clone(),
        main_thread_id,
        position_sender,
    )?;

    println!("DIY Desktop Engine 已启动");
    println!("配置：{}", path.display());
    println!(
        "事件：127.0.0.1:{} (JSONL，需 events.runtime.json 令牌认证)",
        engine_config.event_port
    );
    println!("日志：{}", events.log_path().display());
    if let Some(memory) = resources::snapshot() {
        println!(
            "内存：工作集 {:.2} MiB，私有提交 {:.2} MiB",
            memory.working_set_bytes as f64 / 1_048_576.0,
            memory.private_bytes as f64 / 1_048_576.0
        );
        events.emit(
            "engine.health",
            None,
            json!({
                "memory": memory,
                "eventBufferBudgetBytes": engine_config.reliability.event_queue_capacity
                    * engine_config.reliability.max_event_bytes,
                "actionQueueBudgetBytes": engine_config.reliability.action_queue_memory_bytes,
            }),
        );
    }

    if let Some(name) = ready_event_name {
        let name = wide_string(name);
        let ready = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) }
            .context("无法打开 Studio 启动就绪事件")?;
        let ready = OwnedHandle::new(ready);
        unsafe {
            SetEvent(ready.raw()).context("无法发送 Studio 启动就绪信号")?;
        }
    }

    let shutdown_event = OwnedHandle::new(unsafe {
        CreateEventW(None, true, false, ENGINE_SHUTDOWN_EVENT_NAME)
            .context("无法创建桌面引擎控制事件")?
    });
    let shutdown_event_value = shutdown_event.raw().0 as isize;
    let shutdown_thread = thread::Builder::new()
        .name("engine-shutdown-control".into())
        .stack_size(128 * 1024)
        .spawn(move || unsafe {
            let event = windows::Win32::Foundation::HANDLE(shutdown_event_value as *mut c_void);
            if WaitForSingleObject(event, INFINITE).0 == 0 {
                let _ = PostThreadMessageW(main_thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        })
        .context("无法启动桌面引擎控制线程")?;

    let smoke_thread = smoke_duration
        .map(|duration| {
            let thread_id = main_thread_id;
            let cancel_event = shutdown_event_value;
            thread::Builder::new()
                .name("smoke-shutdown".into())
                .stack_size(128 * 1024)
                .spawn(move || {
                    let wait_ms = duration.as_millis().min(u32::MAX as u128) as u32;
                    let result = unsafe {
                        WaitForSingleObject(HANDLE(cancel_event as *mut c_void), wait_ms)
                    };
                    if result.0 == 0x0000_0102 {
                        unsafe {
                            let _ = PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
                        }
                    }
                })
                .context("无法启动冒烟测试定时器")
        })
        .transpose()?;

    unsafe {
        let mut message = MSG::default();
        loop {
            let status = GetMessageW(&mut message, None, 0, 0);
            if status.0 == -1 {
                events.emit("engine.error", None, json!({"code": "MESSAGE_LOOP_FAILED"}));
                message_loop_failed = true;
                break;
            }
            if status.0 == 0 {
                break;
            }
            if message.message == WM_PHYSICS_POSITION {
                while let Ok(position) = position_receiver.try_recv() {
                    let _ = SetWindowPos(
                        HWND(position.hwnd as *mut c_void),
                        None,
                        position.x,
                        position.y,
                        0,
                        0,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE,
                    );
                }
                continue;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }

        if let Some(governor) = resource_governor.take() {
            governor.shutdown();
        }
        if let Some(hub) = physics_hub.take() {
            hub.shutdown();
        }
        ui_runtime.shutdown();
    }
    drop(actions);
    action_worker.shutdown();
    if let Some(smoke_thread) = smoke_thread {
        let _ = smoke_thread.join();
    }
    unsafe {
        let _ = SetEvent(shutdown_event.raw());
    }
    let _ = shutdown_thread.join();
    let final_memory = resources::snapshot();
    events.emit(
        "engine.stopped",
        None,
        json!({"events": events.health(), "memory": final_memory}),
    );
    if let Some(memory) = final_memory {
        println!(
            "退出内存：工作集 {:.2} MiB，私有提交 {:.2} MiB",
            memory.working_set_bytes as f64 / 1_048_576.0,
            memory.private_bytes as f64 / 1_048_576.0
        );
    }
    if let Some(registry) = ENGINE_EVENTS.get() {
        if let Ok(mut registry) = registry.lock() {
            *registry = None;
        }
    }
    let event_shutdown = events.flush_and_shutdown();
    if message_loop_failed {
        return Err(anyhow!("Windows 消息循环异常终止"));
    }
    event_shutdown.context("事件日志未能完整刷新")?;
    Ok(())
}

fn ensure_supported_windows() -> Result<()> {
    let mut version = OSVERSIONINFOEXW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOEXW>() as u32,
        dwMajorVersion: 10,
        dwMinorVersion: 0,
        dwBuildNumber: 17_763,
        ..Default::default()
    };
    let type_mask = VER_MAJORVERSION | VER_MINORVERSION | VER_BUILDNUMBER;
    let mut condition_mask = 0;
    unsafe {
        condition_mask =
            VerSetConditionMask(condition_mask, VER_MAJORVERSION, VER_GREATER_EQUAL as u8);
        condition_mask =
            VerSetConditionMask(condition_mask, VER_MINORVERSION, VER_GREATER_EQUAL as u8);
        condition_mask =
            VerSetConditionMask(condition_mask, VER_BUILDNUMBER, VER_GREATER_EQUAL as u8);
        VerifyVersionInfoW(&mut version, type_mask, condition_mask).map_err(|_| {
            anyhow!("需要 Windows 10 1809 (build 17763) 或更高版本的 Windows 10/11")
        })?;
    }
    Ok(())
}

fn system_architecture() -> Value {
    let mut process_machine = IMAGE_FILE_MACHINE_UNKNOWN;
    let mut native_machine = IMAGE_FILE_MACHINE_UNKNOWN;
    let result = unsafe {
        IsWow64Process2(
            GetCurrentProcess(),
            &mut process_machine,
            Some(&mut native_machine),
        )
    };
    if result.is_err() {
        return json!({"process": std::env::consts::ARCH, "native": "unknown", "emulated": false});
    }
    json!({
        "process": if process_machine == IMAGE_FILE_MACHINE_UNKNOWN {
            machine_name(native_machine)
        } else {
            machine_name(process_machine)
        },
        "native": machine_name(native_machine),
        "emulated": process_machine != IMAGE_FILE_MACHINE_UNKNOWN,
    })
}

fn machine_name(machine: IMAGE_FILE_MACHINE) -> &'static str {
    if machine == IMAGE_FILE_MACHINE_AMD64 {
        "x64"
    } else if machine == IMAGE_FILE_MACHINE_ARM64 {
        "arm64"
    } else if machine == IMAGE_FILE_MACHINE_I386 {
        "x86"
    } else {
        "unknown"
    }
}

fn resolve_log_path(config_directory: &Path, configured: Option<&Path>) -> PathBuf {
    if let Some(directory) = configured {
        let directory = if directory.is_absolute() {
            directory.to_path_buf()
        } else {
            config_directory.join(directory)
        };
        return directory.join("events.jsonl");
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        PathBuf::from(local)
            .join("DIYWindows")
            .join("DesktopEngine")
            .join("logs")
            .join("events.jsonl")
    } else {
        PathBuf::from("logs/events.jsonl")
    }
}

fn describe_regions(regions: &[RegionConfig]) -> Value {
    Value::Array(
        regions
            .iter()
            .map(|region| {
                json!({
                    "id": region.id,
                    "enabled": region.enabled,
                    "label": region.label,
                    "monitor": region.monitor,
                    "bounds": region.bounds,
                    "input": region.input,
                    "action": action_kind(&region.action),
                    "animationBindings": region.animation_bindings,
                    "physics": region.physics,
                })
            })
            .collect(),
    )
}

fn action_kind(action: &ActionConfig) -> &str {
    &action.provider
}

unsafe fn register_window_class() -> Result<()> {
    let module = GetModuleHandleW(None)?;
    let class = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(region_window_proc),
        hInstance: module.into(),
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        lpszClassName: w!("DIYWindows.DesktopRegion"),
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return Err(anyhow!("无法注册桌面区域窗口类"));
    }
    Ok(())
}

fn create_region_window(runtime: &Arc<RegionRuntime>, rect: SimpleRect) -> Result<HWND> {
    let module = unsafe { GetModuleHandleW(None)? };
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            w!("DIYWindows.DesktopRegion"),
            w!("DIY Desktop Region"),
            WS_POPUP,
            rect.left,
            rect.top,
            rect.width(),
            rect.height(),
            None,
            None,
            Some(module.into()),
            None,
        )?
    };
    unsafe {
        SetLayeredWindowAttributes(
            hwnd,
            COLORREF(0),
            runtime.config.appearance.opacity,
            LWA_ALPHA,
        )?;
    }
    Ok(hwnd)
}

unsafe extern "system" fn region_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let runtime = REGIONS
        .get()
        .and_then(|regions| regions.lock().ok()?.get(&(hwnd.0 as isize)).cloned());

    let taskbar_created = TASKBAR_CREATED_MESSAGE.load(Ordering::Relaxed);
    if taskbar_created != 0 && message == taskbar_created {
        if let Ok(monitors) = enumerate_monitors() {
            LAST_LAYOUT_SIGNATURE.store(layout_signature(&monitors), Ordering::Relaxed);
            let _ = refresh_region_layouts(&monitors);
        }
        reanchor_all_regions();
        return LRESULT(0);
    }

    match message {
        WM_PAINT => {
            if let Some(runtime) = runtime {
                paint_region(hwnd, &runtime);
                return LRESULT(0);
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_NCHITTEST => {
            if let Some(runtime) = runtime {
                if runtime.config.input == InputMode::PassThrough {
                    return LRESULT(HTTRANSPARENT as isize);
                }
            }
        }
        WM_LBUTTONUP => {
            if let Some(runtime) = runtime {
                if matches!(
                    runtime.config.input,
                    InputMode::ClickOnly | InputMode::Interactive
                ) {
                    runtime.emit("pointer.click", json!({"button": "left"}));
                    runtime.request_action(Vec::new());
                    return LRESULT(0);
                }
            }
        }
        WM_DPICHANGED => {
            if let Some(runtime) = runtime {
                runtime.emit("dpi.changed", json!({}));
            }
            let now = GetTickCount64();
            let previous = LAST_LAYOUT_EVENT_MS.swap(now, Ordering::AcqRel);
            if now.saturating_sub(previous) >= 100 {
                if let Ok(monitors) = enumerate_monitors() {
                    LAST_LAYOUT_SIGNATURE.store(layout_signature(&monitors), Ordering::Relaxed);
                    let result = refresh_region_layouts(&monitors);
                    if result.is_ok() {
                        crate::physics::notify_layout_changed();
                    }
                    if let (Err(error), Some(events)) = (result, engine_event_hub()) {
                        events.emit(
                            "engine.warning",
                            None,
                            json!({"code": "DPI_LAYOUT_REFRESH_FAILED", "message": error.to_string()}),
                        );
                    }
                }
            }
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            let now = GetTickCount64();
            let previous = LAST_LAYOUT_EVENT_MS.swap(now, Ordering::AcqRel);
            if now.saturating_sub(previous) < 250 {
                return LRESULT(0);
            }
            if let Ok(monitors) = enumerate_monitors() {
                let signature = layout_signature(&monitors);
                if LAST_LAYOUT_SIGNATURE.swap(signature, Ordering::Relaxed) != signature {
                    let result = refresh_region_layouts(&monitors);
                    if result.is_ok() {
                        crate::physics::notify_layout_changed();
                    }
                    if let Some(events) = engine_event_hub() {
                        match result {
                            Ok(()) => events.emit(
                                "display.changed",
                                None,
                                json!({"monitors": monitors, "layoutRefreshed": true}),
                            ),
                            Err(error) => events.emit(
                                "engine.warning",
                                None,
                                json!({"code": "LAYOUT_REFRESH_FAILED", "message": error.to_string()}),
                            ),
                        }
                    }
                }
            }
            reanchor_all_regions();
            return LRESULT(0);
        }
        WM_TIMER => {
            let _ = anchor_desktop_window(hwnd);
            return LRESULT(0);
        }
        WM_CLOSE => {
            let _ = RevokeDragDrop(hwnd);
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        WM_DESTROY => {
            if let Some(regions) = REGIONS.get() {
                if let Ok(mut regions) = regions.lock() {
                    regions.remove(&(hwnd.0 as isize));
                    if regions.is_empty() {
                        PostQuitMessage(0);
                    }
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, message, wparam, lparam)
}

fn reanchor_all_regions() {
    let windows: Vec<HWND> = REGIONS
        .get()
        .and_then(|regions| {
            regions.lock().ok().map(|regions| {
                regions
                    .keys()
                    .map(|value| HWND(*value as *mut c_void))
                    .collect()
            })
        })
        .unwrap_or_default();
    for hwnd in windows {
        let _ = anchor_desktop_window(hwnd);
    }
}

fn anchor_desktop_window(hwnd: HWND) -> &'static str {
    let (desktop, mode) = desktop_icon_host()
        .map(|host| (host, "explorer-icon-host"))
        .or_else(|| unsafe { FindWindowW(w!("Progman"), None).ok() }.map(|host| (host, "progman")))
        .unwrap_or((HWND_BOTTOM, "z-order-bottom-fallback"));
    let insert_after = if desktop == HWND_BOTTOM {
        HWND_BOTTOM
    } else {
        unsafe { GetWindow(desktop, GW_HWNDPREV).unwrap_or(desktop) }
    };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(insert_after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
    mode
}

fn desktop_icon_host() -> Option<HWND> {
    unsafe extern "system" fn find_def_view(window: HWND, state: LPARAM) -> BOOL {
        if FindWindowExW(Some(window), None, w!("SHELLDLL_DefView"), None).is_ok() {
            *(state.0 as *mut HWND) = window;
            return false.into();
        }
        true.into()
    }

    if let Ok(progman) = unsafe { FindWindowW(w!("Progman"), None) } {
        if unsafe { FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None) }.is_ok() {
            return Some(progman);
        }
    }
    let mut host = HWND::default();
    unsafe {
        let _ = EnumWindows(
            Some(find_def_view),
            LPARAM((&mut host as *mut HWND) as isize),
        );
    }
    (!host.0.is_null()).then_some(host)
}

unsafe fn paint_region(hwnd: HWND, runtime: &RegionRuntime) {
    let mut paint = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut paint);
    let mut rect = RECT::default();
    let _ = GetClientRect(hwnd, &mut rect);
    let active = runtime.active.load(Ordering::Relaxed);
    let background_color = if active {
        runtime.active_background_color
    } else {
        runtime.background_color
    };
    let border_color = if active {
        runtime.active_border_color
    } else {
        runtime.border_color
    };
    let brush = CreateSolidBrush(COLORREF(background_color));
    FillRect(hdc, &rect, brush);
    let pen = CreatePen(
        PS_SOLID,
        runtime.config.appearance.border_width.max(1),
        COLORREF(border_color),
    );
    let old_brush = SelectObject(hdc, brush.into());
    let old_pen = SelectObject(hdc, pen.into());
    let _ = Rectangle(hdc, rect.left, rect.top, rect.right, rect.bottom);
    SelectObject(hdc, old_pen);
    SelectObject(hdc, old_brush);
    let _ = DeleteObject(pen.into());
    let _ = DeleteObject(brush.into());

    if runtime.show_label && !runtime.config.label.is_empty() {
        let mut label: Vec<u16> = runtime.config.label.encode_utf16().collect();
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, COLORREF(0x00F4F4F4));
        DrawTextW(
            hdc,
            &mut label,
            &mut rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
    let _ = EndPaint(hwnd, &paint);
}

fn data_has_files(data: &IDataObject) -> bool {
    let format = file_drop_format();
    unsafe { data.QueryGetData(&format).is_ok() }
}

fn extract_file_paths(
    data: &IDataObject,
    max_items: usize,
    max_path_bytes: usize,
) -> Result<Vec<PathBuf>> {
    let format = file_drop_format();
    let mut medium = unsafe { data.GetData(&format) }.context("IDataObject 不包含 CF_HDROP")?;
    let result = (|| {
        if medium.tymed != TYMED_HGLOBAL.0 as u32 {
            return Err(anyhow!("拖放数据不是 TYMED_HGLOBAL"));
        }
        let global: HGLOBAL = unsafe { medium.u.hGlobal };
        let drop_handle = HDROP(global.0);
        let count = unsafe { DragQueryFileW(drop_handle, u32::MAX, None) };
        if count as usize > max_items {
            return Err(anyhow!("拖放项目过多：最多允许 {max_items} 项"));
        }
        let mut paths = Vec::with_capacity(count as usize);
        let mut path_bytes = 0_usize;
        for index in 0..count {
            let length = unsafe { DragQueryFileW(drop_handle, index, None) };
            if length > 32_767 {
                return Err(anyhow!("拖放项目路径超过 Windows 支持上限"));
            }
            let item_bytes = (length as usize + 1)
                .checked_mul(2)
                .ok_or_else(|| anyhow!("拖放路径大小溢出"))?;
            path_bytes = path_bytes
                .checked_add(item_bytes)
                .ok_or_else(|| anyhow!("拖放路径总大小溢出"))?;
            if path_bytes > max_path_bytes {
                return Err(anyhow!("拖放路径数据超过 {max_path_bytes} 字节上限"));
            }
            let mut buffer = vec![0u16; length as usize + 1];
            let copied = unsafe { DragQueryFileW(drop_handle, index, Some(&mut buffer)) };
            if copied > 0 {
                buffer.truncate(copied as usize);
                paths.push(PathBuf::from(std::ffi::OsString::from_wide(&buffer)));
            }
        }
        Ok(paths)
    })();
    unsafe {
        ReleaseStgMedium(&mut medium);
    }
    result
}

fn file_drop_format() -> FORMATETC {
    FORMATETC {
        cfFormat: 15,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn engine_event_hub() -> Option<EventHub> {
    ENGINE_EVENTS
        .get()
        .and_then(|registry| registry.lock().ok()?.as_ref().cloned())
}

fn refresh_region_layouts(monitors: &[MonitorSnapshot]) -> Result<()> {
    let mut runtimes: Vec<Arc<RegionRuntime>> = REGIONS
        .get()
        .and_then(|regions| {
            regions
                .lock()
                .ok()
                .map(|regions| regions.values().cloned().collect())
        })
        .unwrap_or_default();
    runtimes.sort_by_key(|runtime| runtime.order);
    let configs: Vec<RegionConfig> = runtimes
        .iter()
        .map(|runtime| runtime.config.clone())
        .collect();
    let layouts = resolve_region_layouts(&configs, monitors)?;
    for runtime in runtimes {
        let layout = layouts
            .get(&runtime.config.id)
            .ok_or_else(|| anyhow!("区域 {} 缺少刷新布局", runtime.config.id))?;
        let rect = layout.rect;
        let hwnd = HWND(runtime.hwnd.load(Ordering::Relaxed) as *mut c_void);
        if hwnd.0.is_null() {
            continue;
        }
        unsafe {
            SetWindowPos(
                hwnd,
                None,
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .with_context(|| format!("无法刷新区域 {}", runtime.config.id))?;
        }
        if layout.reflowed {
            runtime.emit(
                "layout.reflowed",
                json!({
                    "requested": layout.requested_grid,
                    "allocated": layout.grid,
                }),
            );
        }
    }
    Ok(())
}

fn layout_signature(monitors: &[MonitorSnapshot]) -> u64 {
    let mut hash = 14695981039346656037u64;
    let mut add = |value: u64| {
        hash ^= value;
        hash = hash.wrapping_mul(1099511628211);
    };
    for monitor in monitors {
        for byte in monitor.device.bytes() {
            add(byte as u64);
        }
        add(monitor.primary as u64);
        add(monitor.dpi as u64);
        let (cell_width, cell_height) = icon_grid_cell_size(monitor.dpi);
        add(cell_width as u64);
        add(cell_height as u64);
        for value in [
            monitor.rect.left,
            monitor.rect.top,
            monitor.rect.right,
            monitor.rect.bottom,
            monitor.work_area.left,
            monitor.work_area.top,
            monitor.work_area.right,
            monitor.work_area.bottom,
        ] {
            add(value as i64 as u64);
        }
    }
    hash
}

fn enumerate_monitors() -> Result<Vec<MonitorSnapshot>> {
    let mut raw: Vec<(HMONITOR, MONITORINFOEXW)> = Vec::new();
    unsafe extern "system" fn callback(
        monitor: HMONITOR,
        _dc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let monitors = &mut *(data.0 as *mut Vec<(HMONITOR, MONITORINFOEXW)>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(monitor, &mut info.monitorInfo as *mut MONITORINFO).as_bool() {
            monitors.push((monitor, info));
        }
        true.into()
    }
    unsafe {
        if !EnumDisplayMonitors(
            None,
            None,
            Some(callback),
            LPARAM((&mut raw as *mut Vec<(HMONITOR, MONITORINFOEXW)>) as isize),
        )
        .as_bool()
        {
            return Err(anyhow!("EnumDisplayMonitors 失败"));
        }
    }

    Ok(raw
        .into_iter()
        .enumerate()
        .map(|(index, (monitor, info))| {
            let end = info
                .szDevice
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(info.szDevice.len());
            let mut dpi_x = 96;
            let mut dpi_y = 96;
            unsafe {
                let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
            }
            MonitorSnapshot {
                index,
                device: String::from_utf16_lossy(&info.szDevice[..end]),
                primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                rect: simple_rect(info.monitorInfo.rcMonitor),
                work_area: simple_rect(info.monitorInfo.rcWork),
                dpi: dpi_x,
            }
        })
        .collect())
}

pub(crate) fn desktop_grid_snapshots() -> Result<Vec<DesktopGridSnapshot>> {
    enumerate_monitors().map(|monitors| {
        monitors
            .into_iter()
            .map(|monitor| {
                let (cell_width, cell_height) = icon_grid_cell_size(monitor.dpi);
                DesktopGridSnapshot {
                    index: monitor.index,
                    device: monitor.device,
                    primary: monitor.primary,
                    dpi: monitor.dpi.max(96),
                    screen_width: monitor.rect.width(),
                    screen_height: monitor.rect.height(),
                    work_width: monitor.work_area.width(),
                    work_height: monitor.work_area.height(),
                    cell_width,
                    cell_height,
                    screen_columns: grid_slot_count(monitor.rect.width(), cell_width),
                    screen_rows: grid_slot_count(monitor.rect.height(), cell_height),
                    work_columns: grid_slot_count(monitor.work_area.width(), cell_width),
                    work_rows: grid_slot_count(monitor.work_area.height(), cell_height),
                }
            })
            .collect()
    })
}

fn icon_grid_cell_size(dpi: u32) -> (i32, i32) {
    unsafe {
        (
            GetSystemMetricsForDpi(SM_CXICONSPACING, dpi.max(96)).max(32),
            GetSystemMetricsForDpi(SM_CYICONSPACING, dpi.max(96)).max(32),
        )
    }
}

fn grid_slot_count(length: i32, cell: i32) -> i32 {
    length.max(cell).div_euclid(cell.max(1)).max(1)
}

fn simple_rect(rect: RECT) -> SimpleRect {
    SimpleRect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

fn wide_string(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn monitor_for_region<'a>(
    region: &RegionConfig,
    monitors: &'a [MonitorSnapshot],
) -> Result<&'a MonitorSnapshot> {
    match &region.monitor {
        MonitorSelector::Primary => monitors
            .iter()
            .find(|monitor| monitor.primary)
            .or_else(|| monitors.first()),
        MonitorSelector::Index { index } => monitors.get(*index),
        MonitorSelector::Device { name } => monitors.iter().find(|monitor| &monitor.device == name),
    }
    .ok_or_else(|| anyhow!("区域 {} 找不到显示器", region.id))
}

fn grid_spec_for_region(region: &RegionConfig, monitors: &[MonitorSnapshot]) -> Result<GridSpec> {
    let monitor = monitor_for_region(region, monitors)?;
    let base = if region.bounds.use_work_area {
        monitor.work_area
    } else {
        monitor.rect
    };
    let (cell_width, cell_height) = icon_grid_cell_size(monitor.dpi);
    Ok(GridSpec {
        key: GridSurfaceKey {
            monitor_index: monitor.index,
            use_work_area: region.bounds.use_work_area,
        },
        base,
        cell_width,
        cell_height,
        columns: grid_slot_count(base.width(), cell_width),
        rows: grid_slot_count(base.height(), cell_height),
    })
}

fn requested_grid_placement(region: &RegionConfig) -> GridPlacement {
    GridPlacement {
        x: region.bounds.x.round().max(0.0) as i32,
        y: region.bounds.y.round().max(0.0) as i32,
        width: region.bounds.width.round().max(1.0) as i32,
        height: region.bounds.height.round().max(1.0) as i32,
    }
}

fn grid_placements_overlap(left: GridPlacement, right: GridPlacement) -> bool {
    left.x < right.x.saturating_add(right.width)
        && left.x.saturating_add(left.width) > right.x
        && left.y < right.y.saturating_add(right.height)
        && left.y.saturating_add(left.height) > right.y
}

fn grid_placement_is_free(candidate: GridPlacement, occupied: &[GridPlacement]) -> bool {
    occupied
        .iter()
        .all(|placement| !grid_placements_overlap(candidate, *placement))
}

fn allocate_grid_placement(
    region_id: &str,
    spec: GridSpec,
    requested: GridPlacement,
    occupied: &[GridPlacement],
) -> Result<GridPlacement> {
    if requested.width > spec.columns || requested.height > spec.rows {
        return Err(anyhow!(
            "区域 {region_id} 需要 {}×{} 个图标槽位，但目标 Windows 网格只有 {}×{}",
            requested.width,
            requested.height,
            spec.columns,
            spec.rows
        ));
    }
    let max_x = spec.columns - requested.width;
    let max_y = spec.rows - requested.height;
    let target_x = requested.x.clamp(0, max_x);
    let target_y = requested.y.clamp(0, max_y);
    let target = GridPlacement {
        x: target_x,
        y: target_y,
        ..requested
    };
    if grid_placement_is_free(target, occupied) {
        return Ok(target);
    }

    let mut best: Option<(i32, i32, GridPlacement)> = None;
    for x in 0..=max_x {
        for y in 0..=max_y {
            let candidate = GridPlacement { x, y, ..requested };
            if !grid_placement_is_free(candidate, occupied) {
                continue;
            }
            let distance = (x - target_x).abs().saturating_add((y - target_y).abs());
            let column_first_order = x.saturating_mul(spec.rows).saturating_add(y);
            let is_better = match best.as_ref() {
                None => true,
                Some((best_distance, best_order, _)) => {
                    distance < *best_distance
                        || (distance == *best_distance && column_first_order < *best_order)
                }
            };
            if is_better {
                best = Some((distance, column_first_order, candidate));
            }
        }
    }
    best.map(|(_, _, placement)| placement).ok_or_else(|| {
        anyhow!(
            "区域 {region_id} 无法放入目标 Windows 图标网格：{}×{} 槽位已无连续空间",
            spec.columns,
            spec.rows
        )
    })
}

fn grid_placement_rect(spec: GridSpec, placement: GridPlacement) -> SimpleRect {
    let left = spec
        .base
        .left
        .saturating_add(placement.x.saturating_mul(spec.cell_width));
    let top = spec
        .base
        .top
        .saturating_add(placement.y.saturating_mul(spec.cell_height));
    let width = placement.width.saturating_mul(spec.cell_width);
    let height = placement.height.saturating_mul(spec.cell_height);
    SimpleRect {
        left,
        top,
        right: left.saturating_add(width),
        bottom: top.saturating_add(height),
    }
}

fn resolve_non_grid_region_rect(
    region: &RegionConfig,
    monitors: &[MonitorSnapshot],
) -> Result<SimpleRect> {
    let monitor = monitor_for_region(region, monitors)?;
    let base = if region.bounds.use_work_area {
        monitor.work_area
    } else {
        monitor.rect
    };
    let dpi = monitor.dpi.max(96);
    let (x, y, width, height) = match region.bounds.unit {
        BoundsUnit::Pixels => {
            let scale = dpi as f64 / 96.0;
            (
                region.bounds.x * scale,
                region.bounds.y * scale,
                region.bounds.width * scale,
                region.bounds.height * scale,
            )
        }
        BoundsUnit::Percent => (
            base.width() as f64 * region.bounds.x / 100.0,
            base.height() as f64 * region.bounds.y / 100.0,
            base.width() as f64 * region.bounds.width / 100.0,
            base.height() as f64 * region.bounds.height / 100.0,
        ),
        BoundsUnit::IconGrid => unreachable!("iconGrid 必须通过批量网格分配器解析"),
    };
    let width = (width.round() as i32).clamp(16, base.width().max(16));
    let height = (height.round() as i32).clamp(16, base.height().max(16));
    let left = base
        .left
        .saturating_add(x.round() as i32)
        .clamp(base.left, base.right - width);
    let top = base
        .top
        .saturating_add(y.round() as i32)
        .clamp(base.top, base.bottom - height);
    Ok(SimpleRect {
        left,
        top,
        right: left + width,
        bottom: top + height,
    })
}

fn resolve_region_layouts(
    regions: &[RegionConfig],
    monitors: &[MonitorSnapshot],
) -> Result<BTreeMap<String, ResolvedRegionLayout>> {
    let mut layouts = BTreeMap::new();
    let mut occupied: HashMap<GridSurfaceKey, Vec<GridPlacement>> = HashMap::new();
    for region in regions.iter().filter(|region| region.enabled) {
        let layout = if matches!(region.bounds.unit, BoundsUnit::IconGrid) {
            let spec = grid_spec_for_region(region, monitors)?;
            let requested = requested_grid_placement(region);
            let surface = occupied.entry(spec.key).or_default();
            let allocated = allocate_grid_placement(&region.id, spec, requested, surface)?;
            surface.push(allocated);
            ResolvedRegionLayout {
                rect: grid_placement_rect(spec, allocated),
                grid: Some(allocated),
                requested_grid: Some(requested),
                reflowed: allocated != requested,
            }
        } else {
            ResolvedRegionLayout {
                rect: resolve_non_grid_region_rect(region, monitors)?,
                grid: None,
                requested_grid: None,
                reflowed: false,
            }
        };
        layouts.insert(region.id.clone(), layout);
    }
    Ok(layouts)
}

#[cfg(test)]
fn resolve_region_rect(region: &RegionConfig, monitors: &[MonitorSnapshot]) -> Result<SimpleRect> {
    resolve_region_layouts(std::slice::from_ref(region), monitors)?
        .remove(&region.id)
        .map(|layout| layout.rect)
        .ok_or_else(|| anyhow!("区域 {} 未启用，无法解析布局", region.id))
}

pub(crate) fn validate_region_grid_layouts(regions: &[RegionConfig]) -> Result<()> {
    let monitors = enumerate_monitors()?;
    if monitors.is_empty() {
        return Err(anyhow!("Windows 没有返回可用显示器"));
    }
    let layouts = resolve_region_layouts(regions, &monitors)?;
    let reflowed: Vec<String> = regions
        .iter()
        .filter_map(|region| {
            layouts
                .get(&region.id)
                .filter(|layout| layout.reflowed)
                .map(|layout| {
                    let requested = layout.requested_grid.expect("reflowed grid layout");
                    let allocated = layout.grid.expect("reflowed grid layout");
                    format!(
                        "{}：请求 ({},{})，可用槽位 ({},{})",
                        region.id, requested.x, requested.y, allocated.x, allocated.y
                    )
                })
        })
        .collect();
    if !reflowed.is_empty() {
        return Err(anyhow!(
            "Windows 图标网格存在越界或重叠区域：{}",
            reflowed.join("；")
        ));
    }
    Ok(())
}

fn validate_desktop_surface_budget(
    layouts: &BTreeMap<String, ResolvedRegionLayout>,
    maximum_megapixels: u32,
) -> Result<()> {
    let mut pixels = 0_u64;
    for layout in layouts.values() {
        let rect = layout.rect;
        let area = (rect.width().max(0) as u64).saturating_mul(rect.height().max(0) as u64);
        pixels = pixels
            .checked_add(area)
            .ok_or_else(|| anyhow!("桌面窗口表面预算溢出"))?;
    }
    let maximum = u64::from(maximum_megapixels).saturating_mul(1_000_000);
    if pixels > maximum {
        return Err(anyhow!(
            "所有启用区域的窗口表面合计 {:.2} MP，超过资源上限 {} MP",
            pixels as f64 / 1_000_000.0,
            maximum_megapixels
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_argument_accepts_flag_and_direct_path() {
        let direct = vec!["validate".into(), "direct.json".into()];
        let flagged = vec!["validate".into(), "--config".into(), "flagged.json".into()];
        assert_eq!(config_argument(&direct).unwrap(), Some("direct.json"));
        assert_eq!(config_argument(&flagged).unwrap(), Some("flagged.json"));
        let mixed = vec![
            "smoke".into(),
            "--duration-ms".into(),
            "1000".into(),
            "--config".into(),
            "mixed.json".into(),
        ];
        assert_eq!(config_argument(&mixed).unwrap(), Some("mixed.json"));
        assert_eq!(duration_argument(&mixed).unwrap(), 1000);
    }

    #[test]
    fn invoke_arguments_support_repeated_paths_and_json_parameters() {
        let args = vec![
            "invoke".into(),
            "--provider=diywindows.folder-color.apply".into(),
            "--path".into(),
            r"C:\One".into(),
            "--path=C:\\Two".into(),
            "--parameters".into(),
            r#"{"color":"blue"}"#.into(),
        ];
        assert_eq!(
            named_argument(&args, "--provider"),
            Some("diywindows.folder-color.apply")
        );
        assert_eq!(
            repeated_arguments(&args, "--path"),
            vec![r"C:\One", r"C:\Two"]
        );
        assert_eq!(
            named_argument(&args, "--parameters"),
            Some(r#"{"color":"blue"}"#)
        );
    }

    #[test]
    fn current_test_machine_meets_windows_baseline_and_reports_memory() {
        ensure_supported_windows().unwrap();
        let memory = resources::snapshot().unwrap();
        assert!(memory.working_set_bytes > 0);
        assert!(memory.private_bytes > 0);
    }

    #[test]
    fn percent_region_resolves_inside_monitor() {
        let region = RegionConfig {
            id: "test".into(),
            enabled: true,
            label: String::new(),
            monitor: MonitorSelector::Primary,
            bounds: crate::config::RegionBounds {
                unit: BoundsUnit::Percent,
                x: 10.0,
                y: 20.0,
                width: 25.0,
                height: 30.0,
                use_work_area: false,
            },
            input: InputMode::PassThrough,
            action: crate::config::ActionConfig::default(),
            appearance: Default::default(),
            animation_bindings: Default::default(),
            physics: Default::default(),
        };
        let monitors = vec![MonitorSnapshot {
            index: 0,
            device: "test".into(),
            primary: true,
            rect: SimpleRect {
                left: 0,
                top: 0,
                right: 1000,
                bottom: 800,
            },
            work_area: SimpleRect {
                left: 0,
                top: 0,
                right: 1000,
                bottom: 760,
            },
            dpi: 96,
        }];
        let result = resolve_region_rect(&region, &monitors).unwrap();
        assert_eq!(result.left, 100);
        assert_eq!(result.top, 160);
        assert_eq!(result.width(), 250);
        assert_eq!(result.height(), 240);
    }

    fn test_grid_spec(columns: i32, rows: i32) -> GridSpec {
        GridSpec {
            key: GridSurfaceKey {
                monitor_index: 0,
                use_work_area: true,
            },
            base: SimpleRect {
                left: -100,
                top: 40,
                right: -100 + columns * 10,
                bottom: 40 + rows * 20,
            },
            cell_width: 10,
            cell_height: 20,
            columns,
            rows,
        }
    }

    #[test]
    fn grid_allocator_uses_windows_column_first_tie_break() {
        let spec = test_grid_spec(3, 3);
        let requested = GridPlacement {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        let allocated = allocate_grid_placement("test", spec, requested, &[requested]).unwrap();
        assert_eq!(
            allocated,
            GridPlacement {
                x: 0,
                y: 1,
                width: 1,
                height: 1
            }
        );
    }

    #[test]
    fn grid_allocator_reserves_complete_multi_cell_rectangles() {
        let spec = test_grid_spec(4, 4);
        let occupied = GridPlacement {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
        };
        let requested = occupied;
        let allocated = allocate_grid_placement("test", spec, requested, &[occupied]).unwrap();
        assert_eq!(allocated.x, 0);
        assert_eq!(allocated.y, 2);
        assert!(!grid_placements_overlap(occupied, allocated));
    }

    #[test]
    fn grid_allocator_reports_full_surface() {
        let spec = test_grid_spec(1, 1);
        let slot = GridPlacement {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        assert!(allocate_grid_placement("full", spec, slot, &[slot]).is_err());
    }

    #[test]
    fn grid_rect_uses_work_area_origin_and_physical_cell_size() {
        let rect = grid_placement_rect(
            test_grid_spec(4, 4),
            GridPlacement {
                x: 2,
                y: 1,
                width: 2,
                height: 3,
            },
        );
        assert_eq!(rect.left, -80);
        assert_eq!(rect.top, 60);
        assert_eq!(rect.width(), 20);
        assert_eq!(rect.height(), 60);
    }

    #[test]
    fn selectors_resolving_to_same_monitor_share_grid_occupancy() {
        let make_region = |id: &str, monitor: MonitorSelector| RegionConfig {
            id: id.into(),
            enabled: true,
            label: String::new(),
            monitor,
            bounds: crate::config::RegionBounds {
                unit: BoundsUnit::IconGrid,
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
                use_work_area: true,
            },
            input: InputMode::PassThrough,
            action: crate::config::ActionConfig::default(),
            appearance: Default::default(),
            animation_bindings: Default::default(),
            physics: Default::default(),
        };
        let regions = vec![
            make_region("primary", MonitorSelector::Primary),
            make_region("index", MonitorSelector::Index { index: 0 }),
        ];
        let monitors = vec![MonitorSnapshot {
            index: 0,
            device: "test".into(),
            primary: true,
            rect: SimpleRect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            work_area: SimpleRect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            },
            dpi: 96,
        }];
        let layouts = resolve_region_layouts(&regions, &monitors).unwrap();
        assert!(!layouts["primary"].reflowed);
        assert!(layouts["index"].reflowed);
        assert_ne!(layouts["primary"].grid, layouts["index"].grid);
    }
}
