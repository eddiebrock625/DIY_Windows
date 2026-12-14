use crate::config::{ActionConfig, ReliabilityConfig, ResourceGovernanceConfig};
use crate::events::EventHub;
use crate::plugins::{ActionOutputFormat, ActionRunMode, LoadedAction};
use crate::resources::ResourcePressure;
use anyhow::{anyhow, Context, Result};
use serde_json::json;
use std::collections::HashMap;
use std::ffi::{c_void, OsStr, OsString};
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::{Result as WinResult, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT,
    WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JobObjectCpuRateControlInformation, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_CPU_RATE_CONTROL_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_CPU_RATE_CONTROL_ENABLE,
    JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_JOB_MEMORY,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
    InitializeProcThreadAttributeList, UpdateProcThreadAttribute, WaitForSingleObject,
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};
use windows::Win32::UI::Shell::{
    FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName, ShellExecuteW,
    FILEOPERATION_FLAGS, FOFX_ADDUNDORECORD, FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO,
    FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

struct ActionRequest {
    request_id: u64,
    accepted_at: Instant,
    region_id: String,
    action: ActionConfig,
    paths: Vec<PathBuf>,
    budget: ActionBudgetLease,
}

struct ActionBudgetLease {
    queued_requests: Arc<AtomicUsize>,
    reserved_bytes: Arc<AtomicUsize>,
    byte_count: usize,
    queued: bool,
}

impl ActionBudgetLease {
    fn mark_dequeued(&mut self) {
        if self.queued {
            self.queued_requests.fetch_sub(1, Ordering::AcqRel);
            self.queued = false;
        }
    }
}

impl Drop for ActionBudgetLease {
    fn drop(&mut self) {
        self.mark_dequeued();
        self.reserved_bytes
            .fetch_sub(self.byte_count, Ordering::AcqRel);
    }
}

#[derive(Clone, Copy)]
struct ProcessLimits {
    job_memory_bytes: usize,
    active_process_limit: u32,
    cpu_rate_percent: u32,
}

#[derive(Debug)]
struct ActionFailure {
    code: &'static str,
    message: String,
}

impl std::fmt::Display for ActionFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ActionFailure {}

fn action_failure(code: &'static str, message: impl Into<String>) -> anyhow::Error {
    ActionFailure {
        code,
        message: message.into(),
    }
    .into()
}

fn failure_code(error: &anyhow::Error) -> &'static str {
    error
        .downcast_ref::<ActionFailure>()
        .map_or("ACTION_EXECUTION_FAILED", |failure| failure.code)
}

#[derive(Clone)]
struct ActionRuntimePolicy {
    process_limits: ProcessLimits,
    process_budget: Arc<ProcessBudget>,
    recycle_timeout: Duration,
    shell_timeout: Duration,
    config_directory: PathBuf,
}

struct ProcessBudget {
    state: Mutex<ProcessBudgetState>,
    changed: Condvar,
    max_concurrent: usize,
    max_reserved_bytes: usize,
}

#[derive(Default)]
struct ProcessBudgetState {
    active: usize,
    reserved_bytes: usize,
}

struct ProcessPermit<'a> {
    budget: &'a ProcessBudget,
    reserved_bytes: usize,
}

impl ProcessBudget {
    fn new(max_concurrent: usize, max_reserved_bytes: usize) -> Self {
        Self {
            state: Mutex::new(ProcessBudgetState::default()),
            changed: Condvar::new(),
            max_concurrent,
            max_reserved_bytes,
        }
    }

    fn acquire(
        &self,
        reserved_bytes: usize,
        deadline: Instant,
        cancelled: Option<&AtomicBool>,
        label: &str,
    ) -> Result<ProcessPermit<'_>> {
        if reserved_bytes > self.max_reserved_bytes {
            return Err(action_failure(
                "ACTION_PROCESS_BUDGET_EXCEEDED",
                format!("{label} 的进程内存预留超过全局预算"),
            ));
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        loop {
            if cancelled.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                return Err(action_failure(
                    "ACTION_CANCELLED",
                    format!("{label} 在等待进程执行许可时已取消"),
                ));
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(action_failure(
                    "ACTION_TIMEOUT",
                    format!("{label} 在等待进程执行许可时超过 deadline"),
                ));
            }
            let reserved_after = state.reserved_bytes.checked_add(reserved_bytes);
            if state.active < self.max_concurrent
                && reserved_after.is_some_and(|bytes| bytes <= self.max_reserved_bytes)
            {
                state.active += 1;
                state.reserved_bytes = reserved_after.expect("checked process reservation");
                return Ok(ProcessPermit {
                    budget: self,
                    reserved_bytes,
                });
            }
            let wait = deadline
                .saturating_duration_since(now)
                .min(Duration::from_millis(25));
            let (next, _) = self
                .changed
                .wait_timeout(state, wait)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state = next;
        }
    }
}

impl Drop for ProcessPermit<'_> {
    fn drop(&mut self) {
        let mut state = self
            .budget
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.active = state.active.saturating_sub(1);
        state.reserved_bytes = state.reserved_bytes.saturating_sub(self.reserved_bytes);
        drop(state);
        self.budget.changed.notify_one();
    }
}

fn default_controlled_process_budget() -> &'static ProcessBudget {
    static BUDGET: OnceLock<ProcessBudget> = OnceLock::new();
    BUDGET.get_or_init(|| ProcessBudget::new(2, 512 * 1024 * 1024))
}

const RECYCLE_REQUEST_MAGIC: &[u8; 8] = b"DIYREC01";
const MAX_RECYCLE_REQUEST_BYTES: usize = 64 * 1024 * 1024;
const SHELL_REQUEST_MAGIC: &[u8; 8] = b"DIYSHEL1";
const MAX_SHELL_REQUEST_BYTES: usize = 1024 * 1024;

#[derive(Clone)]
pub struct ActionDispatcher {
    senders: Arc<HashMap<String, SyncSender<ActionRequest>>>,
    events: EventHub,
    sequence: Arc<AtomicU64>,
    max_drop_items: usize,
    max_drop_path_bytes: usize,
    max_queued_requests: usize,
    max_queued_bytes: usize,
    queued_requests: Arc<AtomicUsize>,
    reserved_bytes: Arc<AtomicUsize>,
    pressure: ResourcePressure,
    accepting: Arc<AtomicBool>,
    admission: Arc<Mutex<()>>,
}

impl ActionDispatcher {
    pub fn submit(
        &self,
        region_id: String,
        action: ActionConfig,
        paths: Vec<PathBuf>,
    ) -> Result<u64> {
        if !self.accepting.load(Ordering::Acquire) {
            return Err(anyhow!("动作服务正在停止"));
        }
        if paths.len() > self.max_drop_items {
            return Err(anyhow!("拖放项目过多：最多允许 {} 项", self.max_drop_items));
        }
        if self.pressure.is_constrained() {
            return Err(anyhow!("资源处于受限状态，暂时拒绝新动作"));
        }
        let sender = self
            .senders
            .get(&region_id)
            .ok_or_else(|| anyhow!("区域动作线程不可用：{region_id}"))?;
        let path_bytes = path_payload_bytes(&paths)?;
        if path_bytes > self.max_drop_path_bytes {
            return Err(anyhow!(
                "拖放路径数据过大：最多允许 {} 字节",
                self.max_drop_path_bytes
            ));
        }
        let parameter_bytes = serde_json::to_vec(&action.parameters)?.len();
        let byte_count = path_bytes
            .checked_add(parameter_bytes)
            .and_then(|value| value.checked_add(512))
            .ok_or_else(|| anyhow!("动作内存预算溢出"))?;
        let _admission = self
            .admission
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !self.accepting.load(Ordering::Acquire) {
            return Err(anyhow!("动作服务正在停止"));
        }
        reserve_atomic(&self.queued_requests, 1, self.max_queued_requests)
            .map_err(|()| anyhow!("动作队列已满，请稍后重试"))?;
        if reserve_atomic(&self.reserved_bytes, byte_count, self.max_queued_bytes).is_err() {
            self.queued_requests.fetch_sub(1, Ordering::AcqRel);
            return Err(anyhow!(
                "动作队列内存预算已满：最多允许 {} 字节",
                self.max_queued_bytes
            ));
        }
        let request_id = self.sequence.fetch_add(1, Ordering::Relaxed) + 1;
        let accepted_at = Instant::now();
        let queued_payload = json!({
            "requestId": request_id,
            "provider": action.provider,
            "itemCount": paths.len(),
            "parameters": event_parameters(&action),
        });
        let request = ActionRequest {
            request_id,
            accepted_at,
            region_id: region_id.clone(),
            action,
            paths,
            budget: ActionBudgetLease {
                queued_requests: self.queued_requests.clone(),
                reserved_bytes: self.reserved_bytes.clone(),
                byte_count,
                queued: true,
            },
        };
        match sender.try_send(request) {
            Ok(()) => {
                self.events
                    .emit("action.queued", Some(&region_id), queued_payload);
                Ok(request_id)
            }
            Err(TrySendError::Full(_)) => Err(anyhow!("动作队列已满，请稍后重试")),
            Err(TrySendError::Disconnected(_)) => Err(anyhow!("动作服务不可用")),
        }
    }
}

pub struct ActionWorker {
    dispatcher: ActionDispatcher,
    workers: Vec<JoinHandle<()>>,
    cancelled: Arc<AtomicBool>,
}

pub struct ActionWorkerOptions<'a> {
    pub reliability: &'a ReliabilityConfig,
    pub governance: &'a ResourceGovernanceConfig,
    pub region_ids: Vec<String>,
    pub pressure: ResourcePressure,
    pub config_directory: &'a Path,
}

impl ActionWorker {
    pub fn dispatcher(&self) -> ActionDispatcher {
        self.dispatcher.clone()
    }

    fn stop(&mut self) {
        let admission = self
            .dispatcher
            .admission
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.dispatcher.accepting.store(false, Ordering::Release);
        self.cancelled.store(true, Ordering::Release);
        self.dispatcher.senders = Arc::new(HashMap::new());
        drop(admission);
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }

    pub fn shutdown(mut self) {
        self.stop();
    }
}

impl Drop for ActionWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn start_worker(
    events: EventHub,
    providers: HashMap<String, LoadedAction>,
    options: ActionWorkerOptions<'_>,
) -> Result<ActionWorker> {
    let ActionWorkerOptions {
        reliability,
        governance,
        region_ids,
        pressure,
        config_directory,
    } = options;
    let queue_capacity = reliability.action_queue_capacity;
    let worker_count = region_ids.len().max(1);
    let per_region_capacity = queue_capacity.div_ceil(worker_count).max(1);
    let cancelled = Arc::new(AtomicBool::new(false));
    let accepting = Arc::new(AtomicBool::new(true));
    let admission = Arc::new(Mutex::new(()));
    let providers = Arc::new(providers);
    let queued_requests = Arc::new(AtomicUsize::new(0));
    let reserved_bytes = Arc::new(AtomicUsize::new(0));
    let policy = Arc::new(ActionRuntimePolicy {
        process_limits: ProcessLimits {
            job_memory_bytes: mib_to_bytes(governance.plugin_job_memory_mib),
            active_process_limit: governance.plugin_max_processes,
            cpu_rate_percent: governance.plugin_cpu_rate_percent,
        },
        process_budget: Arc::new(ProcessBudget::new(
            governance.max_concurrent_plugin_processes,
            mib_to_bytes(governance.plugin_aggregate_memory_mib),
        )),
        recycle_timeout: Duration::from_millis(governance.recycle_timeout_ms),
        shell_timeout: Duration::from_millis(governance.shell_action_timeout_ms),
        config_directory: config_directory.to_path_buf(),
    });
    let mut senders = HashMap::new();
    let mut workers = Vec::with_capacity(region_ids.len());
    for region_id in region_ids {
        let (sender, receiver) = mpsc::sync_channel::<ActionRequest>(per_region_capacity);
        let worker_events = events.clone();
        let worker_providers = providers.clone();
        let worker_policy = policy.clone();
        let worker_cancelled = cancelled.clone();
        let worker_admission = admission.clone();
        let thread_region_id = region_id.clone();
        let worker = thread::Builder::new()
            .name(format!("action-{thread_region_id}"))
            .stack_size(256 * 1024)
            .spawn(move || {
                while !worker_cancelled.load(Ordering::Acquire) {
                    match receiver.recv_timeout(Duration::from_millis(50)) {
                        Ok(mut request) => {
                            request.budget.mark_dequeued();
                            {
                                let _admission = worker_admission
                                    .lock()
                                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                            }
                            if worker_cancelled.load(Ordering::Acquire) {
                                emit_cancelled(&worker_events, &request);
                            } else {
                                execute_request_safely(
                                    &worker_events,
                                    request,
                                    &worker_providers,
                                    &worker_cancelled,
                                    &worker_policy,
                                );
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }

                while let Ok(mut request) = receiver.try_recv() {
                    request.budget.mark_dequeued();
                    emit_cancelled(&worker_events, &request);
                }
            })?;
        senders.insert(region_id, sender.clone());
        workers.push(worker);
    }
    Ok(ActionWorker {
        dispatcher: ActionDispatcher {
            senders: Arc::new(senders),
            events,
            sequence: Arc::new(AtomicU64::new(0)),
            max_drop_items: reliability.max_drop_items,
            max_drop_path_bytes: reliability.max_drop_path_bytes,
            max_queued_requests: queue_capacity,
            max_queued_bytes: reliability.action_queue_memory_bytes,
            queued_requests,
            reserved_bytes,
            pressure,
            accepting,
            admission,
        },
        workers,
        cancelled,
    })
}

fn execute_request_safely(
    events: &EventHub,
    request: ActionRequest,
    providers: &HashMap<String, LoadedAction>,
    cancelled: &AtomicBool,
    policy: &ActionRuntimePolicy,
) {
    let request_id = request.request_id;
    let region_id = request.region_id.clone();
    let provider_id = request.action.provider.clone();
    let item_count = request.paths.len();
    let parameters = event_parameters(&request.action);
    if catch_unwind(AssertUnwindSafe(|| {
        execute_request(events, request, providers, cancelled, policy)
    }))
    .is_err()
    {
        events.emit(
            "action.failed",
            Some(&region_id),
            json!({
                "requestId": request_id,
                "provider": provider_id,
                "itemCount": item_count,
                "parameters": parameters,
                "code": "ACTION_WORKER_PANIC",
                "error": "动作执行器发生内部错误",
                "permissionPolicy": "no-elevation"
            }),
        );
    }
}

fn emit_cancelled(events: &EventHub, request: &ActionRequest) {
    events.emit(
        "action.failed",
        Some(&request.region_id),
        json!({
            "requestId": request.request_id,
            "provider": request.action.provider,
            "itemCount": request.paths.len(),
            "parameters": event_parameters(&request.action),
            "code": "ACTION_CANCELLED",
            "error": "动作因引擎停止而取消",
            "permissionPolicy": "no-elevation"
        }),
    );
}

fn execute_request(
    events: &EventHub,
    request: ActionRequest,
    providers: &HashMap<String, LoadedAction>,
    cancelled: &AtomicBool,
    policy: &ActionRuntimePolicy,
) {
    let item_count = request.paths.len();
    let provider_id = request.action.provider.clone();
    events.emit(
        "action.started",
        Some(&request.region_id),
        json!({"requestId": request.request_id, "provider": provider_id, "itemCount": item_count, "parameters": event_parameters(&request.action)}),
    );

    let result = perform_action(
        &request.action,
        &request.paths,
        &request.region_id,
        providers,
        cancelled,
        policy,
        request.accepted_at,
    );

    match result {
        Ok(output) => events.emit(
            "action.succeeded",
            Some(&request.region_id),
            json!({"requestId": request.request_id, "provider": provider_id, "itemCount": item_count, "parameters": event_parameters(&request.action), "output": output}),
        ),
        Err(error) => {
            let code = failure_code(&error);
            events.emit(
                "action.failed",
                Some(&request.region_id),
                json!({
                    "requestId": request.request_id,
                    "provider": provider_id,
                    "itemCount": item_count,
                    "parameters": event_parameters(&request.action),
                    "code": code,
                    "error": format!("{error:#}"),
                    "permissionPolicy": "no-elevation"
                }),
            )
        }
    }
}

fn perform_action(
    action: &ActionConfig,
    paths: &[PathBuf],
    region_id: &str,
    providers: &HashMap<String, LoadedAction>,
    cancelled: &AtomicBool,
    policy: &ActionRuntimePolicy,
    accepted_at: Instant,
) -> Result<Option<serde_json::Value>> {
    if cancelled.load(Ordering::Acquire) {
        return Err(anyhow!("动作因引擎停止而取消"));
    }
    match action.provider.as_str() {
        "engine.emit" => Ok(None),
        "windows.recycle" => {
            run_recycle_subprocess(paths, cancelled, policy, accepted_at).map(|()| None)
        }
        "windows.openUri" => run_shell_subprocess(
            ShellActionKind::Target,
            OsStr::new(action_string(action, "uri")?),
            cancelled,
            policy,
            accepted_at,
        )
        .map(|()| None),
        "windows.openShell" => run_shell_subprocess(
            ShellActionKind::Target,
            OsStr::new(action_string(action, "target")?),
            cancelled,
            policy,
            accepted_at,
        )
        .map(|()| None),
        "windows.openPath" => {
            let configured = Path::new(action_string(action, "path")?);
            let resolved = if configured.is_absolute() {
                configured.to_path_buf()
            } else {
                policy.config_directory.join(configured)
            };
            run_shell_subprocess(
                ShellActionKind::Path,
                resolved.as_os_str(),
                cancelled,
                policy,
                accepted_at,
            )
            .map(|()| None)
        }
        provider => providers
            .get(provider)
            .ok_or_else(|| anyhow!("动作提供器未加载或未被信任：{provider}"))
            .and_then(|loaded| {
                execute_external_provider(
                    loaded,
                    action,
                    paths,
                    region_id,
                    cancelled,
                    policy,
                    accepted_at,
                )
            }),
    }
}

pub fn invoke_once(
    action: ActionConfig,
    paths: Vec<PathBuf>,
    providers: HashMap<String, LoadedAction>,
    governance: &ResourceGovernanceConfig,
    config_directory: &Path,
) -> Result<Option<serde_json::Value>> {
    let cancelled = AtomicBool::new(false);
    let policy = ActionRuntimePolicy {
        process_limits: ProcessLimits {
            job_memory_bytes: mib_to_bytes(governance.plugin_job_memory_mib),
            active_process_limit: governance.plugin_max_processes,
            cpu_rate_percent: governance.plugin_cpu_rate_percent,
        },
        process_budget: Arc::new(ProcessBudget::new(
            governance.max_concurrent_plugin_processes,
            mib_to_bytes(governance.plugin_aggregate_memory_mib),
        )),
        recycle_timeout: Duration::from_millis(governance.recycle_timeout_ms),
        shell_timeout: Duration::from_millis(governance.shell_action_timeout_ms),
        config_directory: config_directory.to_path_buf(),
    };
    perform_action(
        &action,
        &paths,
        "cli.invoke",
        &providers,
        &cancelled,
        &policy,
        Instant::now(),
    )
}

fn event_parameters(action: &ActionConfig) -> serde_json::Value {
    if action.provider == "engine.emit" {
        return json!(action.parameters);
    }
    json!({
        "redacted": true,
        "names": action.parameters.keys().collect::<Vec<_>>()
    })
}

fn action_string<'a>(action: &'a ActionConfig, name: &str) -> Result<&'a str> {
    action
        .parameters
        .get(name)
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| anyhow!("动作参数 {name} 必须是字符串"))
}

fn execute_external_provider(
    provider: &LoadedAction,
    action: &ActionConfig,
    paths: &[PathBuf],
    region_id: &str,
    cancelled: &AtomicBool,
    policy: &ActionRuntimePolicy,
    accepted_at: Instant,
) -> Result<Option<serde_json::Value>> {
    let descriptor = &provider.descriptor;
    let request_deadline = accepted_at
        .checked_add(Duration::from_millis(descriptor.timeout_ms))
        .ok_or_else(|| action_failure("ACTION_TIMEOUT", "动作提供器 deadline 溢出"))?;
    if let Err(error) = provider.verify_executable_identity() {
        return Err(action_failure(
            "ACTION_PROVIDER_IDENTITY_CHANGED",
            format!(
                "动作提供器 {} 可执行文件身份已改变：{error:#}",
                descriptor.id
            ),
        ));
    }
    if paths.len() > descriptor.max_paths {
        return Err(anyhow!(
            "提供器 {} 单次最多接受 {} 个路径",
            descriptor.id,
            descriptor.max_paths
        ));
    }
    let allowed: std::collections::HashSet<&str> = descriptor
        .parameters
        .iter()
        .map(|parameter| parameter.name.as_str())
        .collect();
    if let Some(unknown) = action
        .parameters
        .keys()
        .find(|name| !allowed.contains(name.as_str()))
    {
        return Err(anyhow!("提供器 {} 不支持参数 {unknown}", descriptor.id));
    }
    for parameter in &descriptor.parameters {
        if parameter.required
            && !action.parameters.contains_key(&parameter.name)
            && parameter.default.is_null()
        {
            return Err(anyhow!(
                "提供器 {} 缺少必要参数 {}",
                descriptor.id,
                parameter.name
            ));
        }
        if !parameter.options.is_empty() {
            let value = action
                .parameters
                .get(&parameter.name)
                .unwrap_or(&parameter.default)
                .as_str()
                .ok_or_else(|| anyhow!("参数 {} 必须是字符串枚举", parameter.name))?;
            if !parameter.options.iter().any(|option| option == value) {
                return Err(anyhow!("参数 {} 的值不在提供器允许列表中", parameter.name));
            }
        }
    }

    match descriptor.run_mode {
        ActionRunMode::Once => run_external_process(
            provider,
            ExternalInvocation {
                action,
                paths,
                region_id,
                current_path: paths.first(),
                cancelled,
                deadline: request_deadline,
            },
            policy,
        ),
        ActionRunMode::PerPath => {
            if paths.is_empty() {
                return Err(anyhow!("提供器 {} 需要至少一个拖放路径", descriptor.id));
            }
            for path in paths {
                run_external_process(
                    provider,
                    ExternalInvocation {
                        action,
                        paths,
                        region_id,
                        current_path: Some(path),
                        cancelled,
                        deadline: request_deadline,
                    },
                    policy,
                )?;
            }
            Ok(None)
        }
    }
}

struct ExternalInvocation<'a> {
    action: &'a ActionConfig,
    paths: &'a [PathBuf],
    region_id: &'a str,
    current_path: Option<&'a PathBuf>,
    cancelled: &'a AtomicBool,
    deadline: Instant,
}

fn run_external_process(
    provider: &LoadedAction,
    invocation: ExternalInvocation<'_>,
    policy: &ActionRuntimePolicy,
) -> Result<Option<serde_json::Value>> {
    let arguments = provider
        .descriptor
        .arguments
        .iter()
        .map(|template| {
            expand_argument(
                template,
                provider,
                invocation.action,
                invocation.paths,
                invocation.region_id,
                invocation.current_path,
            )
        })
        .collect::<Result<Vec<_>>>()?;
    let output = run_supervised(SupervisorSpec {
        executable: &provider.executable,
        directory: &provider.plugin_directory,
        arguments: arguments.iter().map(OsString::from).collect(),
        environment: Vec::new(),
        stdin: None,
        capture_stdout: provider.descriptor.output_format == ActionOutputFormat::JsonV1,
        capture_stderr: provider.descriptor.output_format == ActionOutputFormat::JsonV1,
        output_budget: provider.descriptor.max_output_bytes,
        deadline: invocation.deadline,
        cancelled: Some(invocation.cancelled),
        limits: policy.process_limits,
        process_budget: &policy.process_budget,
        label: &provider.descriptor.id,
    })?;
    if output.exit_code != 0 {
        return Err(action_failure(
            "ACTION_PROCESS_EXIT_FAILED",
            format!(
                "动作提供器 {} 退出码 {}",
                provider.descriptor.id, output.exit_code
            ),
        ));
    }
    match provider.descriptor.output_format {
        ActionOutputFormat::None => Ok(None),
        ActionOutputFormat::JsonV1 => parse_json_v1_output(&output.stdout).map(Some),
    }
}

fn parse_json_v1_output(stdout: &[u8]) -> Result<serde_json::Value> {
    let value: serde_json::Value = serde_json::from_slice(stdout).map_err(|error| {
        action_failure(
            "ACTION_OUTPUT_INVALID",
            format!("json-v1 stdout 必须是单个 UTF-8 JSON 对象：{error}"),
        )
    })?;
    if !value.is_object() {
        return Err(action_failure(
            "ACTION_OUTPUT_INVALID",
            "json-v1 stdout 顶层必须是 JSON 对象",
        ));
    }
    Ok(value)
}

pub(crate) struct ControlledOutput {
    pub stdout: Vec<u8>,
}

pub(crate) fn run_controlled_output(
    executable: &Path,
    directory: &Path,
    arguments: &[&str],
    timeout: Duration,
    max_output_bytes: usize,
) -> Result<ControlledOutput> {
    let limits = ProcessLimits {
        job_memory_bytes: 256 * 1024 * 1024,
        active_process_limit: 4,
        cpu_rate_percent: 50,
    };
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| action_failure("ACTION_TIMEOUT", "受控进程 deadline 溢出"))?;
    let output = run_supervised(SupervisorSpec {
        executable,
        directory,
        arguments: arguments.iter().map(OsString::from).collect(),
        environment: vec![(
            OsString::from("FOLDERCOLOR_ERROR_STDERR"),
            OsString::from("1"),
        )],
        stdin: None,
        capture_stdout: true,
        capture_stderr: true,
        output_budget: max_output_bytes,
        deadline,
        cancelled: None,
        limits,
        process_budget: default_controlled_process_budget(),
        label: "controlled-output",
    })?;
    if output.exit_code != 0 {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(action_failure(
            "ACTION_PROCESS_EXIT_FAILED",
            format!(
                "受控进程退出码 {}{}",
                output.exit_code,
                if detail.is_empty() {
                    String::new()
                } else {
                    format!("：{detail}")
                }
            ),
        ));
    }
    Ok(ControlledOutput {
        stdout: output.stdout,
    })
}

struct ProcessJob(HANDLE);

impl ProcessJob {
    fn create(limits: ProcessLimits) -> Result<Self> {
        let job = unsafe { CreateJobObjectW(None, None) }.map_err(|error| {
            action_failure("ACTION_PROCESS_ISOLATION_FAILED", error.to_string())
        })?;
        let mut information = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        information.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_JOB_MEMORY;
        information.BasicLimitInformation.ActiveProcessLimit = limits.active_process_limit;
        information.JobMemoryLimit = limits.job_memory_bytes;
        let configured = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &information as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION as *const c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if let Err(error) = configured {
            unsafe {
                let _ = CloseHandle(job);
            }
            return Err(action_failure(
                "ACTION_PROCESS_ISOLATION_FAILED",
                format!("无法设置 Job Object 终止策略：{error}"),
            ));
        }
        if limits.cpu_rate_percent < 100 {
            let mut cpu = JOBOBJECT_CPU_RATE_CONTROL_INFORMATION {
                ControlFlags: JOB_OBJECT_CPU_RATE_CONTROL_ENABLE
                    | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP,
                ..Default::default()
            };
            cpu.Anonymous.CpuRate = limits.cpu_rate_percent.saturating_mul(100);
            let configured = unsafe {
                SetInformationJobObject(
                    job,
                    JobObjectCpuRateControlInformation,
                    &cpu as *const JOBOBJECT_CPU_RATE_CONTROL_INFORMATION as *const c_void,
                    std::mem::size_of::<JOBOBJECT_CPU_RATE_CONTROL_INFORMATION>() as u32,
                )
            };
            if let Err(error) = configured {
                unsafe {
                    let _ = CloseHandle(job);
                }
                return Err(action_failure(
                    "ACTION_PROCESS_ISOLATION_FAILED",
                    format!("无法设置 Job Object CPU 硬上限：{error}"),
                ));
            }
        }
        Ok(Self(job))
    }

    fn terminate(&self) -> Result<()> {
        unsafe { TerminateJobObject(self.0, 1) }
            .map_err(|error| action_failure("ACTION_PROCESS_TERMINATE_FAILED", error.to_string()))
    }
}

impl Drop for ProcessJob {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct OwnedWinHandle(HANDLE);

impl OwnedWinHandle {
    fn into_file(self) -> File {
        let handle = self.0;
        std::mem::forget(self);
        unsafe { File::from_raw_handle(handle.0 as RawHandle) }
    }
}

impl Drop for OwnedWinHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct PipePair {
    parent: OwnedWinHandle,
    child: OwnedWinHandle,
}

fn stdin_pipe() -> Result<PipePair> {
    let (read, write) = create_inheritable_pipe()?;
    clear_inherit(write.0)?;
    Ok(PipePair {
        parent: write,
        child: read,
    })
}

fn output_pipe() -> Result<PipePair> {
    let (read, write) = create_inheritable_pipe()?;
    clear_inherit(read.0)?;
    Ok(PipePair {
        parent: read,
        child: write,
    })
}

fn create_inheritable_pipe() -> Result<(OwnedWinHandle, OwnedWinHandle)> {
    let security = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: true.into(),
    };
    let mut read = HANDLE::default();
    let mut write = HANDLE::default();
    unsafe { CreatePipe(&mut read, &mut write, Some(&security), 0) }
        .map_err(|error| action_failure("ACTION_PROCESS_SPAWN_FAILED", error.to_string()))?;
    Ok((OwnedWinHandle(read), OwnedWinHandle(write)))
}

fn clear_inherit(handle: HANDLE) -> Result<()> {
    unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) }
        .map_err(|error| action_failure("ACTION_PROCESS_SPAWN_FAILED", error.to_string()))
}

fn open_null(read: bool) -> Result<OwnedWinHandle> {
    let security = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: true.into(),
    };
    let name = wide_os(OsStr::new("NUL"));
    let access = if read {
        FILE_GENERIC_READ.0
    } else {
        FILE_GENERIC_WRITE.0
    };
    let handle = unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            Some(&security),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .map_err(|error| action_failure("ACTION_PROCESS_SPAWN_FAILED", error.to_string()))?;
    Ok(OwnedWinHandle(handle))
}

struct AttributeList {
    storage: Vec<usize>,
    pointer: LPPROC_THREAD_ATTRIBUTE_LIST,
    job_value: Box<HANDLE>,
}

impl AttributeList {
    fn for_job_and_handles(job: HANDLE, handles: &[HANDLE]) -> Result<Self> {
        // UpdateProcThreadAttribute keeps the value pointer alive until CreateProcessW;
        // keep the HANDLE in stable heap storage instead of pointing at a stack copy.
        let job_value = Box::new(job);
        let mut bytes = 0usize;
        let _ = unsafe { InitializeProcThreadAttributeList(None, 2, None, &mut bytes) };
        if bytes == 0 {
            return Err(action_failure(
                "ACTION_PROCESS_ISOLATION_FAILED",
                "无法计算进程属性列表大小",
            ));
        }
        let words = bytes.div_ceil(std::mem::size_of::<usize>());
        let mut storage = vec![0usize; words];
        let pointer = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr() as *mut c_void);
        unsafe { InitializeProcThreadAttributeList(Some(pointer), 2, None, &mut bytes) }.map_err(
            |error| action_failure("ACTION_PROCESS_ISOLATION_FAILED", error.to_string()),
        )?;
        if let Err(error) = unsafe {
            UpdateProcThreadAttribute(
                pointer,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                Some(job_value.as_ref() as *const HANDLE as *const c_void),
                std::mem::size_of::<HANDLE>(),
                None,
                None,
            )
        } {
            unsafe { DeleteProcThreadAttributeList(pointer) };
            return Err(action_failure(
                "ACTION_PROCESS_ISOLATION_FAILED",
                format!("无法设置原子 Job 属性：{error}"),
            ));
        }
        if let Err(error) = unsafe {
            UpdateProcThreadAttribute(
                pointer,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(handles.as_ptr() as *const c_void),
                std::mem::size_of_val(handles),
                None,
                None,
            )
        } {
            unsafe { DeleteProcThreadAttributeList(pointer) };
            return Err(action_failure(
                "ACTION_PROCESS_ISOLATION_FAILED",
                format!("无法限制子进程继承句柄：{error}"),
            ));
        }
        Ok(Self {
            storage,
            pointer,
            job_value,
        })
    }
}

impl Drop for AttributeList {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.pointer) };
        let _ = self.storage.len();
        let _ = self.job_value.0;
    }
}

struct DirectProcess(OwnedWinHandle);

impl DirectProcess {
    fn try_wait(&self) -> Result<Option<u32>> {
        match unsafe { WaitForSingleObject(self.0 .0, 0) } {
            WAIT_OBJECT_0 => {
                let mut code = 0u32;
                unsafe { GetExitCodeProcess(self.0 .0, &mut code) }.map_err(|error| {
                    action_failure("ACTION_PROCESS_WAIT_FAILED", error.to_string())
                })?;
                Ok(Some(code))
            }
            WAIT_TIMEOUT => Ok(None),
            WAIT_FAILED => Err(action_failure(
                "ACTION_PROCESS_WAIT_FAILED",
                format!("WaitForSingleObject 失败：{}", unsafe {
                    GetLastError().0
                }),
            )),
            other => Err(action_failure(
                "ACTION_PROCESS_WAIT_FAILED",
                format!("未知等待结果：{}", other.0),
            )),
        }
    }

    fn wait_after_terminate(&self) -> Result<()> {
        match unsafe { WaitForSingleObject(self.0 .0, 2_000) } {
            WAIT_OBJECT_0 => Ok(()),
            WAIT_TIMEOUT => Err(action_failure(
                "ACTION_PROCESS_REAP_TIMEOUT",
                "终止进程树后根进程未在 2 秒内退出",
            )),
            _ => Err(action_failure(
                "ACTION_PROCESS_WAIT_FAILED",
                format!("WaitForSingleObject 失败：{}", unsafe {
                    GetLastError().0
                }),
            )),
        }
    }
}

struct SupervisorSpec<'a> {
    executable: &'a Path,
    directory: &'a Path,
    arguments: Vec<OsString>,
    environment: Vec<(OsString, OsString)>,
    stdin: Option<Vec<u8>>,
    capture_stdout: bool,
    capture_stderr: bool,
    output_budget: usize,
    deadline: Instant,
    cancelled: Option<&'a AtomicBool>,
    limits: ProcessLimits,
    process_budget: &'a ProcessBudget,
    label: &'a str,
}

#[derive(Debug)]
struct SupervisedOutput {
    exit_code: u32,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn run_supervised(spec: SupervisorSpec<'_>) -> Result<SupervisedOutput> {
    check_supervisor_admission(&spec, "创建进程前")?;
    let _permit = spec.process_budget.acquire(
        spec.limits.job_memory_bytes,
        spec.deadline,
        spec.cancelled,
        spec.label,
    )?;
    let job = ProcessJob::create(spec.limits)?;
    let stdin_pipe = if spec.stdin.is_some() {
        Some(stdin_pipe()?)
    } else {
        None
    };
    let stdout_pipe = if spec.capture_stdout {
        Some(output_pipe()?)
    } else {
        None
    };
    let stderr_pipe = if spec.capture_stderr {
        Some(output_pipe()?)
    } else {
        None
    };
    let null_stdin = if stdin_pipe.is_none() {
        Some(open_null(true)?)
    } else {
        None
    };
    let null_stdout = if stdout_pipe.is_none() {
        Some(open_null(false)?)
    } else {
        None
    };
    let null_stderr = if stderr_pipe.is_none() {
        Some(open_null(false)?)
    } else {
        None
    };
    check_supervisor_admission(&spec, "调用 CreateProcessW 前")?;
    let child_stdin = stdin_pipe
        .as_ref()
        .map_or_else(|| null_stdin.as_ref().unwrap().0, |pipe| pipe.child.0);
    let child_stdout = stdout_pipe
        .as_ref()
        .map_or_else(|| null_stdout.as_ref().unwrap().0, |pipe| pipe.child.0);
    let child_stderr = stderr_pipe
        .as_ref()
        .map_or_else(|| null_stderr.as_ref().unwrap().0, |pipe| pipe.child.0);
    let child_handles = [child_stdin, child_stdout, child_stderr];
    let attributes = AttributeList::for_job_and_handles(job.0, &child_handles)?;
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = child_stdin;
    startup.StartupInfo.hStdOutput = child_stdout;
    startup.StartupInfo.hStdError = child_stderr;
    startup.lpAttributeList = attributes.pointer;

    let application = wide_os(spec.executable.as_os_str());
    let directory = wide_os(spec.directory.as_os_str());
    let mut command_line = build_command_line(spec.executable.as_os_str(), &spec.arguments);
    let environment = build_environment_block(&spec.environment)?;
    check_supervisor_admission(&spec, "最终启动前")?;
    let mut information = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            PCWSTR(application.as_ptr()),
            Some(PWSTR(command_line.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            Some(environment.as_ptr() as *const c_void),
            PCWSTR(directory.as_ptr()),
            &startup.StartupInfo,
            &mut information,
        )
    }
    .map_err(|error| {
        action_failure(
            "ACTION_PROCESS_SPAWN_FAILED",
            format!("无法启动 {}：{error}", spec.label),
        )
    })?;
    let process = DirectProcess(OwnedWinHandle(information.hProcess));
    unsafe {
        let _ = CloseHandle(information.hThread);
    }
    drop(attributes);
    drop(null_stdin);
    drop(null_stdout);
    drop(null_stderr);

    let output_used = Arc::new(AtomicUsize::new(0));
    let output_overflow = Arc::new(AtomicBool::new(false));
    let stdin_thread = match (spec.stdin, stdin_pipe) {
        (Some(payload), Some(pipe)) => {
            let PipePair { parent, child } = pipe;
            drop(child);
            let mut input = parent.into_file();
            Some(
                thread::Builder::new()
                    .name("supervisor-stdin".into())
                    .stack_size(128 * 1024)
                    .spawn(move || {
                        input.write_all(&payload)?;
                        input.flush()
                    })
                    .map_err(|error| {
                        action_failure(
                            "ACTION_STDIN_FAILED",
                            format!("无法启动 stdin writer：{error}"),
                        )
                    })?,
            )
        }
        _ => None,
    };
    let stdout_thread = spawn_output_reader(
        "supervisor-stdout",
        stdout_pipe.map(|pipe| pipe.parent.into_file()),
        spec.output_budget,
        output_used.clone(),
        output_overflow.clone(),
    )?;
    let stderr_thread = spawn_output_reader(
        "supervisor-stderr",
        stderr_pipe.map(|pipe| pipe.parent.into_file()),
        spec.output_budget,
        output_used,
        output_overflow.clone(),
    )?;

    let mut terminal_error = None;
    let exit_code = loop {
        if output_overflow.load(Ordering::Acquire) {
            terminal_error = Some(action_failure(
                "ACTION_OUTPUT_LIMIT_EXCEEDED",
                format!(
                    "{} 的 stdout/stderr 联合输出超过 {} 字节",
                    spec.label, spec.output_budget
                ),
            ));
            break None;
        }
        if spec
            .cancelled
            .is_some_and(|cancelled| cancelled.load(Ordering::Acquire))
        {
            terminal_error = Some(action_failure(
                "ACTION_CANCELLED",
                format!("{} 已取消", spec.label),
            ));
            break None;
        }
        if Instant::now() >= spec.deadline {
            terminal_error = Some(action_failure(
                "ACTION_TIMEOUT",
                format!("{} 超过总 deadline", spec.label),
            ));
            break None;
        }
        match process.try_wait() {
            Ok(Some(code)) => break Some(code),
            Ok(None) => thread::sleep(Duration::from_millis(5)),
            Err(error) => {
                terminal_error = Some(error);
                break None;
            }
        }
    };

    let terminate_result = job.terminate();
    let reap_result = process.wait_after_terminate();
    let stdin_result = stdin_thread.map(|worker| {
        worker
            .join()
            .map_err(|_| action_failure("ACTION_STDIN_FAILED", "stdin writer 线程异常"))?
            .map_err(|error| action_failure("ACTION_STDIN_FAILED", error.to_string()))
    });
    let stdout = join_output_reader(stdout_thread, "stdout")?;
    let stderr = join_output_reader(stderr_thread, "stderr")?;

    if let Some(error) = terminal_error {
        let _ = terminate_result;
        let _ = reap_result;
        return Err(error);
    }
    terminate_result?;
    reap_result?;
    if let Some(result) = stdin_result {
        result?;
    }
    if output_overflow.load(Ordering::Acquire) {
        return Err(action_failure(
            "ACTION_OUTPUT_LIMIT_EXCEEDED",
            format!(
                "{} 的 stdout/stderr 联合输出超过 {} 字节",
                spec.label, spec.output_budget
            ),
        ));
    }
    Ok(SupervisedOutput {
        exit_code: exit_code.expect("进程正常等待必须返回退出码"),
        stdout,
        stderr,
    })
}

fn check_supervisor_admission(spec: &SupervisorSpec<'_>, phase: &str) -> Result<()> {
    if spec
        .cancelled
        .is_some_and(|cancelled| cancelled.load(Ordering::Acquire))
    {
        return Err(action_failure(
            "ACTION_CANCELLED",
            format!("{} 在{phase}已取消", spec.label),
        ));
    }
    if Instant::now() >= spec.deadline {
        return Err(action_failure(
            "ACTION_TIMEOUT",
            format!("{} 在{phase}已超过 deadline", spec.label),
        ));
    }
    Ok(())
}

type OutputReader = Option<JoinHandle<std::io::Result<Vec<u8>>>>;

fn spawn_output_reader(
    name: &str,
    file: Option<File>,
    limit: usize,
    used: Arc<AtomicUsize>,
    overflow: Arc<AtomicBool>,
) -> Result<OutputReader> {
    file.map(|mut file| {
        thread::Builder::new()
            .name(name.into())
            .stack_size(128 * 1024)
            .spawn(move || {
                let mut output = Vec::new();
                let mut buffer = [0u8; 4096];
                loop {
                    let count = file.read(&mut buffer)?;
                    if count == 0 {
                        return Ok(output);
                    }
                    let reserved = used.fetch_add(count, Ordering::AcqRel);
                    let remaining = limit.saturating_sub(reserved);
                    output.extend_from_slice(&buffer[..count.min(remaining)]);
                    if count > remaining {
                        overflow.store(true, Ordering::Release);
                        return Ok(output);
                    }
                }
            })
            .map_err(|error| {
                action_failure(
                    "ACTION_OUTPUT_READ_FAILED",
                    format!("无法启动 {name} reader：{error}"),
                )
            })
    })
    .transpose()
}

fn join_output_reader(reader: OutputReader, stream: &str) -> Result<Vec<u8>> {
    match reader {
        Some(reader) => reader
            .join()
            .map_err(|_| {
                action_failure(
                    "ACTION_OUTPUT_READ_FAILED",
                    format!("{stream} reader 线程异常"),
                )
            })?
            .map_err(|error| {
                action_failure(
                    "ACTION_OUTPUT_READ_FAILED",
                    format!("读取 {stream} 失败：{error}"),
                )
            }),
        None => Ok(Vec::new()),
    }
}

fn build_command_line(executable: &OsStr, arguments: &[OsString]) -> Vec<u16> {
    let mut command_line = Vec::new();
    append_windows_argument(&mut command_line, executable);
    for argument in arguments {
        command_line.push(b' ' as u16);
        append_windows_argument(&mut command_line, argument);
    }
    command_line.push(0);
    command_line
}

fn append_windows_argument(output: &mut Vec<u16>, argument: &OsStr) {
    let units = argument.encode_wide().collect::<Vec<_>>();
    let needs_quotes = units.is_empty()
        || units
            .iter()
            .any(|unit| *unit == b' ' as u16 || *unit == b'\t' as u16 || *unit == b'"' as u16);
    if !needs_quotes {
        output.extend(units);
        return;
    }
    output.push(b'"' as u16);
    let mut backslashes = 0usize;
    for unit in units {
        if unit == b'\\' as u16 {
            backslashes += 1;
        } else if unit == b'"' as u16 {
            output.extend(std::iter::repeat_n(b'\\' as u16, backslashes * 2 + 1));
            output.push(unit);
            backslashes = 0;
        } else {
            output.extend(std::iter::repeat_n(b'\\' as u16, backslashes));
            output.push(unit);
            backslashes = 0;
        }
    }
    output.extend(std::iter::repeat_n(b'\\' as u16, backslashes * 2));
    output.push(b'"' as u16);
}

fn build_environment_block(overrides: &[(OsString, OsString)]) -> Result<Vec<u16>> {
    let mut variables = std::env::vars_os().collect::<Vec<_>>();
    for (name, value) in overrides {
        if let Some(existing) = variables.iter_mut().find(|(candidate, _)| {
            candidate
                .to_string_lossy()
                .eq_ignore_ascii_case(&name.to_string_lossy())
        }) {
            existing.1 = value.clone();
        } else {
            variables.push((name.clone(), value.clone()));
        }
    }
    variables.sort_by_cached_key(|(name, _)| name.to_string_lossy().to_ascii_uppercase());
    let mut block = Vec::new();
    for (name, value) in variables {
        let name = name.encode_wide().collect::<Vec<_>>();
        let value = value.encode_wide().collect::<Vec<_>>();
        if name.is_empty()
            || name.contains(&0)
            || value.contains(&0)
            || (name[0] != b'=' as u16 && name.contains(&(b'=' as u16)))
        {
            return Err(action_failure(
                "ACTION_PROCESS_SPAWN_FAILED",
                "进程环境变量包含无效名称或 NUL",
            ));
        }
        block.extend(name);
        block.push(b'=' as u16);
        block.extend(value);
        block.push(0);
    }
    block.push(0);
    if block.len() == 1 {
        block.push(0);
    }
    Ok(block)
}

fn wide_os(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn expand_argument(
    template: &str,
    provider: &LoadedAction,
    action: &ActionConfig,
    paths: &[PathBuf],
    region_id: &str,
    current_path: Option<&PathBuf>,
) -> Result<OsString> {
    match template {
        "${input.path}" => current_path
            .map(|path| path.as_os_str().to_owned())
            .ok_or_else(|| anyhow!("参数模板需要输入路径")),
        "${input.pathCount}" => Ok(paths.len().to_string().into()),
        "${region.id}" => Ok(region_id.into()),
        value if value.starts_with("${parameter.") && value.ends_with('}') => {
            let name = &value[12..value.len() - 1];
            let parameter = action
                .parameters
                .get(name)
                .or_else(|| {
                    provider
                        .descriptor
                        .parameters
                        .iter()
                        .find(|parameter| parameter.name == name)
                        .map(|parameter| &parameter.default)
                })
                .ok_or_else(|| anyhow!("动作参数不存在：{name}"))?;
            match parameter {
                serde_json::Value::String(value) => Ok(value.into()),
                serde_json::Value::Bool(value) => Ok(if *value { "1" } else { "0" }.into()),
                serde_json::Value::Number(value) => Ok(value.to_string().into()),
                _ => Err(anyhow!("动作参数 {name} 不能转换为命令行参数")),
            }
        }
        value if value.contains("${") => Err(anyhow!("不支持的动作参数模板：{value}")),
        value => Ok(value.into()),
    }
}

fn reserve_atomic(
    counter: &AtomicUsize,
    amount: usize,
    maximum: usize,
) -> std::result::Result<(), ()> {
    let mut current = counter.load(Ordering::Acquire);
    loop {
        let next = current.checked_add(amount).ok_or(())?;
        if next > maximum {
            return Err(());
        }
        match counter.compare_exchange_weak(current, next, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return Ok(()),
            Err(actual) => current = actual,
        }
    }
}

pub(crate) fn path_payload_bytes(paths: &[PathBuf]) -> Result<usize> {
    paths.iter().try_fold(0_usize, |total, path| {
        let units = path.as_os_str().encode_wide().count();
        total
            .checked_add(
                units
                    .checked_add(1)
                    .and_then(|value| value.checked_mul(2))
                    .ok_or_else(|| anyhow!("路径长度预算溢出"))?,
            )
            .ok_or_else(|| anyhow!("路径总字节预算溢出"))
    })
}

fn mib_to_bytes(mib: usize) -> usize {
    mib.saturating_mul(1024 * 1024)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShellActionKind {
    Target = 1,
    Path = 2,
}

fn run_shell_subprocess(
    kind: ShellActionKind,
    target: &OsStr,
    cancelled: &AtomicBool,
    policy: &ActionRuntimePolicy,
    accepted_at: Instant,
) -> Result<()> {
    let deadline = accepted_at
        .checked_add(policy.shell_timeout)
        .ok_or_else(|| action_failure("ACTION_TIMEOUT", "Windows Shell deadline 溢出"))?;
    let executable = std::env::current_exe().context("无法定位 Shell 工作进程")?;
    let output = run_supervised(SupervisorSpec {
        executable: &executable,
        directory: executable.parent().unwrap_or_else(|| Path::new(".")),
        arguments: vec![OsString::from("internal-shell-worker")],
        environment: Vec::new(),
        stdin: Some(encode_shell_request(kind, target)?),
        capture_stdout: false,
        capture_stderr: true,
        output_budget: 64 * 1024,
        deadline,
        cancelled: Some(cancelled),
        limits: policy.process_limits,
        process_budget: &policy.process_budget,
        label: "windows.shell",
    })?;
    if output.exit_code == 0 {
        return Ok(());
    }
    let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(action_failure(
        "ACTION_PROCESS_EXIT_FAILED",
        format!(
            "Windows Shell 工作进程退出码 {}{}",
            output.exit_code,
            if detail.is_empty() {
                String::new()
            } else {
                format!("：{detail}")
            }
        ),
    ))
}

fn encode_shell_request(kind: ShellActionKind, target: &OsStr) -> Result<Vec<u8>> {
    let wide: Vec<u16> = target.encode_wide().collect();
    if wide.is_empty() || wide.len() > 32_767 {
        return Err(anyhow!("Windows Shell 目标为空或超过路径上限"));
    }
    let byte_length = wide
        .len()
        .checked_mul(2)
        .ok_or_else(|| anyhow!("Windows Shell 请求长度溢出"))?;
    let total = SHELL_REQUEST_MAGIC
        .len()
        .checked_add(1 + 4)
        .and_then(|value| value.checked_add(byte_length))
        .ok_or_else(|| anyhow!("Windows Shell 请求大小溢出"))?;
    if total > MAX_SHELL_REQUEST_BYTES {
        return Err(anyhow!("Windows Shell 请求超过内部协议上限"));
    }
    let mut encoded = Vec::with_capacity(total);
    encoded.extend_from_slice(SHELL_REQUEST_MAGIC);
    encoded.push(kind as u8);
    encoded.extend_from_slice(&(wide.len() as u32).to_le_bytes());
    for unit in wide {
        encoded.extend_from_slice(&unit.to_le_bytes());
    }
    Ok(encoded)
}

fn decode_shell_request(encoded: &[u8]) -> Result<(ShellActionKind, OsString)> {
    if encoded.len() < SHELL_REQUEST_MAGIC.len() + 5
        || &encoded[..SHELL_REQUEST_MAGIC.len()] != SHELL_REQUEST_MAGIC
    {
        return Err(anyhow!("Windows Shell 请求协议头无效"));
    }
    let kind = match encoded[SHELL_REQUEST_MAGIC.len()] {
        1 => ShellActionKind::Target,
        2 => ShellActionKind::Path,
        _ => return Err(anyhow!("Windows Shell 请求类型无效")),
    };
    let mut offset = SHELL_REQUEST_MAGIC.len() + 1;
    let length = read_u32(encoded, &mut offset)? as usize;
    if length == 0 || length > 32_767 {
        return Err(anyhow!("Windows Shell 请求目标长度无效"));
    }
    let byte_length = length
        .checked_mul(2)
        .ok_or_else(|| anyhow!("Windows Shell 请求目标长度溢出"))?;
    let end = offset
        .checked_add(byte_length)
        .filter(|end| *end == encoded.len())
        .ok_or_else(|| anyhow!("Windows Shell 请求目标数据不完整"))?;
    let wide = encoded[offset..end]
        .chunks_exact(2)
        .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
        .collect::<Vec<_>>();
    Ok((kind, OsString::from_wide(&wide)))
}

pub fn shell_worker_entry() -> Result<()> {
    let mut encoded = Vec::new();
    std::io::stdin()
        .take((MAX_SHELL_REQUEST_BYTES + 1) as u64)
        .read_to_end(&mut encoded)
        .context("无法读取 Windows Shell 请求")?;
    if encoded.len() > MAX_SHELL_REQUEST_BYTES {
        return Err(anyhow!("Windows Shell 请求超过内部协议上限"));
    }
    let (kind, target) = decode_shell_request(&encoded)?;
    match kind {
        ShellActionKind::Target => open_shell_target(&target.to_string_lossy()),
        ShellActionKind::Path => open_shell_path(Path::new(&target)),
    }
}

fn run_recycle_subprocess(
    paths: &[PathBuf],
    cancelled: &AtomicBool,
    policy: &ActionRuntimePolicy,
    accepted_at: Instant,
) -> Result<()> {
    if paths.is_empty() {
        return Err(anyhow!("没有收到可回收的文件系统项目"));
    }
    let deadline = accepted_at
        .checked_add(policy.recycle_timeout)
        .ok_or_else(|| action_failure("ACTION_TIMEOUT", "Windows 回收 deadline 溢出"))?;
    let payload = encode_recycle_request(paths)?;
    let executable = std::env::current_exe().context("无法定位回收工作进程")?;
    let output = run_supervised(SupervisorSpec {
        executable: &executable,
        directory: executable.parent().unwrap_or_else(|| Path::new(".")),
        arguments: vec![OsString::from("internal-recycle-worker")],
        environment: Vec::new(),
        stdin: Some(payload),
        capture_stdout: false,
        capture_stderr: true,
        output_budget: 64 * 1024,
        deadline,
        cancelled: Some(cancelled),
        limits: policy.process_limits,
        process_budget: &policy.process_budget,
        label: "windows.recycle",
    })?;
    if output.exit_code != 0 {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(action_failure(
            "ACTION_PROCESS_EXIT_FAILED",
            format!(
                "Windows 回收工作进程退出码 {}{}",
                output.exit_code,
                if detail.is_empty() {
                    String::new()
                } else {
                    format!("：{detail}")
                }
            ),
        ));
    }
    Ok(())
}

fn encode_recycle_request(paths: &[PathBuf]) -> Result<Vec<u8>> {
    let estimated = path_payload_bytes(paths)?
        .checked_add(RECYCLE_REQUEST_MAGIC.len() + 4 + paths.len() * 4)
        .ok_or_else(|| anyhow!("回收请求大小溢出"))?;
    if estimated > MAX_RECYCLE_REQUEST_BYTES {
        return Err(anyhow!("回收请求超过内部协议大小上限"));
    }
    let count = u32::try_from(paths.len()).context("回收项目数量过大")?;
    let mut encoded = Vec::with_capacity(estimated);
    encoded.extend_from_slice(RECYCLE_REQUEST_MAGIC);
    encoded.extend_from_slice(&count.to_le_bytes());
    for path in paths {
        let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        if wide.is_empty() || wide.len() > 32_767 {
            return Err(anyhow!("回收路径为空或超过 Windows 路径上限"));
        }
        encoded.extend_from_slice(&(wide.len() as u32).to_le_bytes());
        for unit in wide {
            encoded.extend_from_slice(&unit.to_le_bytes());
        }
    }
    Ok(encoded)
}

pub fn recycle_worker_entry() -> Result<()> {
    let mut encoded = Vec::new();
    std::io::stdin()
        .take((MAX_RECYCLE_REQUEST_BYTES + 1) as u64)
        .read_to_end(&mut encoded)
        .context("无法读取回收请求")?;
    if encoded.len() > MAX_RECYCLE_REQUEST_BYTES {
        return Err(anyhow!("回收请求超过内部协议大小上限"));
    }
    let paths = decode_recycle_request(&encoded)?;
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .context("回收工作进程 COM 初始化失败")?;
    let result = recycle_paths(&paths);
    unsafe {
        CoUninitialize();
    }
    result
}

fn decode_recycle_request(encoded: &[u8]) -> Result<Vec<PathBuf>> {
    if encoded.len() < 12 || &encoded[..8] != RECYCLE_REQUEST_MAGIC {
        return Err(anyhow!("回收请求协议头无效"));
    }
    let mut offset = 8_usize;
    let count = read_u32(encoded, &mut offset)? as usize;
    if count == 0 || count > 10_000 {
        return Err(anyhow!("回收请求项目数量无效"));
    }
    let mut paths = Vec::with_capacity(count);
    for _ in 0..count {
        let length = read_u32(encoded, &mut offset)? as usize;
        if length == 0 || length > 32_767 {
            return Err(anyhow!("回收请求路径长度无效"));
        }
        let byte_length = length
            .checked_mul(2)
            .ok_or_else(|| anyhow!("回收请求路径长度溢出"))?;
        let end = offset
            .checked_add(byte_length)
            .filter(|end| *end <= encoded.len())
            .ok_or_else(|| anyhow!("回收请求路径数据不完整"))?;
        let wide = encoded[offset..end]
            .chunks_exact(2)
            .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
            .collect::<Vec<_>>();
        offset = end;
        paths.push(PathBuf::from(std::ffi::OsString::from_wide(&wide)));
    }
    if offset != encoded.len() {
        return Err(anyhow!("回收请求包含多余数据"));
    }
    Ok(paths)
}

fn read_u32(encoded: &[u8], offset: &mut usize) -> Result<u32> {
    let end = offset
        .checked_add(4)
        .filter(|end| *end <= encoded.len())
        .ok_or_else(|| anyhow!("回收请求数据不完整"))?;
    let value = u32::from_le_bytes(encoded[*offset..end].try_into().unwrap());
    *offset = end;
    Ok(value)
}

fn recycle_paths(paths: &[PathBuf]) -> Result<()> {
    if paths.is_empty() {
        return Err(anyhow!("没有收到可回收的文件系统项目"));
    }
    for (index, path) in paths.iter().enumerate() {
        if !path.exists() {
            return Err(anyhow!("第 {} 个项目不存在或当前用户不可访问", index + 1));
        }
    }

    unsafe {
        let operation: IFileOperation =
            CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)
                .context("无法创建 Windows IFileOperation")?;
        let flags = FILEOPERATION_FLAGS(
            FOF_ALLOWUNDO.0
                | FOF_NOCONFIRMATION.0
                | FOF_NOERRORUI.0
                | FOF_SILENT.0
                | FOFX_RECYCLEONDELETE.0
                | FOFX_ADDUNDORECORD.0,
        );
        operation
            .SetOperationFlags(flags)
            .context("无法设置回收操作策略")?;
        for (index, path) in paths.iter().enumerate() {
            let item = shell_item(path)
                .with_context(|| format!("无法解析第 {} 个 Shell 项目", index + 1))?;
            operation
                .DeleteItem(&item, None)
                .with_context(|| format!("无法加入第 {} 个回收项目", index + 1))?;
        }
        let performed = operation.PerformOperations();
        let aborted = operation.GetAnyOperationsAborted()?.as_bool();
        if aborted {
            return Err(anyhow!("Windows 中止了全部或部分回收操作"));
        }
        performed.context("Windows 回收操作失败")?;
    }
    Ok(())
}

unsafe fn shell_item(path: &Path) -> WinResult<IShellItem> {
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)
}

pub(crate) fn open_shell_target(target: &str) -> Result<()> {
    let target_wide = wide(target);
    let verb = wide("open");
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target_wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        return Err(anyhow!("ShellExecuteW 失败，代码 {}", result.0 as isize));
    }
    Ok(())
}

fn open_shell_path(path: &Path) -> Result<()> {
    let target: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let verb = wide("open");
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        return Err(anyhow!("ShellExecuteW 失败，代码 {}", result.0 as isize));
    }
    Ok(())
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ReliabilityConfig;
    use crate::plugins::{ActionDescriptor, ActionParameterDescriptor};
    use serde_json::Value;
    use std::collections::BTreeMap;

    #[test]
    fn command_templates_expand_as_direct_arguments() {
        let executable = std::env::current_exe().unwrap().canonicalize().unwrap();
        let plugin_directory = executable.parent().unwrap().to_path_buf();
        let provider = LoadedAction::from_verified_parts(
            plugin_directory,
            ActionDescriptor {
                id: "vendor.color.apply".into(),
                display_name: "Apply".into(),
                executable: "action.exe".into(),
                arguments: vec![],
                run_mode: ActionRunMode::PerPath,
                timeout_ms: 1000,
                max_paths: 10,
                output_format: ActionOutputFormat::None,
                max_output_bytes: 64 * 1024,
                parameters: vec![ActionParameterDescriptor {
                    name: "color".into(),
                    display_name: "Color".into(),
                    required: true,
                    default: Value::String("blue".into()),
                    options: vec![],
                }],
            },
            executable,
        )
        .unwrap();
        let action = ActionConfig {
            provider: "vendor.color.apply".into(),
            parameters: BTreeMap::from([("color".into(), Value::String("green".into()))]),
        };
        let paths = vec![PathBuf::from(r"C:\Test Folder")];
        assert_eq!(
            expand_argument(
                "${parameter.color}",
                &provider,
                &action,
                &paths,
                "zone-one",
                paths.first()
            )
            .unwrap(),
            "green"
        );
        assert_eq!(
            expand_argument(
                "${input.path}",
                &provider,
                &action,
                &paths,
                "zone-one",
                paths.first()
            )
            .unwrap(),
            r"C:\Test Folder"
        );
        assert!(expand_argument(
            "prefix-${input.path}",
            &provider,
            &action,
            &paths,
            "zone-one",
            paths.first()
        )
        .is_err());
    }

    #[test]
    fn json_v1_output_requires_one_utf8_object() {
        assert_eq!(
            parse_json_v1_output(br#"{"ok":true,"count":2}"#).unwrap(),
            json!({"ok":true,"count":2})
        );
        for invalid in [
            b"".as_slice(),
            b"[]".as_slice(),
            b"{} trailing".as_slice(),
            &[0xff],
        ] {
            let error = parse_json_v1_output(invalid).unwrap_err();
            assert_eq!(failure_code(&error), "ACTION_OUTPUT_INVALID");
        }
    }

    #[test]
    fn regions_have_independent_bounded_workers() {
        let directory = std::env::temp_dir().join(format!(
            "diy-actions-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let event_path = directory.join("events.jsonl");
        let events = EventHub::start(0, event_path.clone(), &ReliabilityConfig::default()).unwrap();
        let workers = start_worker(
            events.clone(),
            HashMap::new(),
            ActionWorkerOptions {
                reliability: &ReliabilityConfig {
                    action_queue_capacity: 4,
                    max_drop_items: 8,
                    max_drop_path_bytes: 1024 * 1024,
                    action_queue_memory_bytes: 4 * 1024 * 1024,
                    ..ReliabilityConfig::default()
                },
                governance: &ResourceGovernanceConfig::default(),
                region_ids: vec!["left".into(), "right".into()],
                pressure: ResourcePressure::default(),
                config_directory: &directory,
            },
        )
        .unwrap();
        let dispatcher = workers.dispatcher();
        let observer = dispatcher.clone();
        assert_eq!(dispatcher.senders.len(), 2);
        dispatcher
            .submit("left".into(), ActionConfig::default(), Vec::new())
            .unwrap();
        dispatcher
            .submit("right".into(), ActionConfig::default(), Vec::new())
            .unwrap();
        drop(dispatcher);
        workers.shutdown();
        assert!(observer
            .submit("left".into(), ActionConfig::default(), Vec::new())
            .is_err());
        assert_eq!(observer.queued_requests.load(Ordering::Relaxed), 0);
        assert_eq!(observer.reserved_bytes.load(Ordering::Relaxed), 0);
        drop(observer);
        drop(events);
        let event_log = std::fs::read_to_string(&event_path).unwrap();
        assert_eq!(event_log.matches("\"event\":\"action.queued\"").count(), 2);
        assert_eq!(
            event_log.matches("\"event\":\"action.succeeded\"").count()
                + event_log.matches("\"event\":\"action.failed\"").count(),
            2
        );
        let _ = std::fs::remove_file(event_path);
        let _ = std::fs::remove_dir(directory);
    }

    #[test]
    fn concurrent_submit_and_shutdown_preserve_accepted_lifecycles_and_budgets() {
        let directory = std::env::temp_dir().join(format!(
            "diy-actions-race-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let event_path = directory.join("events.jsonl");
        let events = EventHub::start(0, event_path.clone(), &ReliabilityConfig::default()).unwrap();
        let worker = start_worker(
            events.clone(),
            HashMap::new(),
            ActionWorkerOptions {
                reliability: &ReliabilityConfig {
                    action_queue_capacity: 128,
                    max_drop_items: 8,
                    max_drop_path_bytes: 1024 * 1024,
                    action_queue_memory_bytes: 8 * 1024 * 1024,
                    ..ReliabilityConfig::default()
                },
                governance: &ResourceGovernanceConfig::default(),
                region_ids: vec!["race".into()],
                pressure: ResourcePressure::default(),
                config_directory: &directory,
            },
        )
        .unwrap();
        let observer = worker.dispatcher();
        let barrier = Arc::new(std::sync::Barrier::new(33));
        let submitters = (0..32)
            .map(|_| {
                let dispatcher = observer.clone();
                let barrier = barrier.clone();
                thread::spawn(move || {
                    barrier.wait();
                    dispatcher.submit("race".into(), ActionConfig::default(), Vec::new())
                })
            })
            .collect::<Vec<_>>();
        let shutdown_barrier = barrier.clone();
        let shutdown = thread::spawn(move || {
            shutdown_barrier.wait();
            worker.shutdown();
        });
        let accepted = submitters
            .into_iter()
            .filter_map(|submitter| submitter.join().unwrap().ok())
            .collect::<Vec<_>>();
        shutdown.join().unwrap();
        assert_eq!(observer.queued_requests.load(Ordering::Acquire), 0);
        assert_eq!(observer.reserved_bytes.load(Ordering::Acquire), 0);
        drop(observer);
        drop(events);
        let event_log = std::fs::read_to_string(&event_path).unwrap();
        assert_eq!(
            event_log.matches("\"event\":\"action.queued\"").count(),
            accepted.len()
        );
        assert_eq!(
            event_log.matches("\"event\":\"action.succeeded\"").count()
                + event_log.matches("\"event\":\"action.failed\"").count(),
            accepted.len()
        );
        for request_id in accepted {
            assert!(event_log.contains(&format!("\"requestId\":{request_id}")));
        }
        let _ = std::fs::remove_file(event_path);
        let _ = std::fs::remove_dir(directory);
    }

    #[test]
    fn recycle_protocol_is_bounded_and_preserves_utf16() {
        let original = PathBuf::from(std::ffi::OsString::from_wide(&[
            b'C' as u16,
            b':' as u16,
            b'\\' as u16,
            0xD800,
        ]));
        let encoded = encode_recycle_request(std::slice::from_ref(&original)).unwrap();
        let decoded = decode_recycle_request(&encoded).unwrap();
        assert_eq!(
            decoded[0].as_os_str().encode_wide().collect::<Vec<_>>(),
            original.as_os_str().encode_wide().collect::<Vec<_>>()
        );
        assert!(decode_recycle_request(b"invalid").is_err());
    }

    #[test]
    fn shell_worker_protocol_is_bounded_and_preserves_utf16_paths() {
        let original = OsString::from_wide(&[b'C' as u16, b':' as u16, b'\\' as u16, 0xD800]);
        let encoded = encode_shell_request(ShellActionKind::Path, &original).unwrap();
        let (kind, decoded) = decode_shell_request(&encoded).unwrap();
        assert_eq!(kind, ShellActionKind::Path);
        assert_eq!(
            decoded.encode_wide().collect::<Vec<_>>(),
            original.encode_wide().collect::<Vec<_>>()
        );
        assert!(decode_shell_request(b"invalid").is_err());
    }

    #[test]
    fn atomic_budget_never_exceeds_the_limit() {
        let budget = AtomicUsize::new(0);
        assert!(reserve_atomic(&budget, 7, 10).is_ok());
        assert!(reserve_atomic(&budget, 4, 10).is_err());
        assert_eq!(budget.load(Ordering::Relaxed), 7);
    }

    #[test]
    fn process_budget_enforces_concurrency_memory_and_deadline() {
        let budget = Arc::new(ProcessBudget::new(1, 128));
        let permit = budget
            .acquire(96, Instant::now() + Duration::from_secs(1), None, "first")
            .unwrap();
        let waiting = budget.clone();
        let blocked = thread::spawn(move || {
            waiting
                .acquire(
                    32,
                    Instant::now() + Duration::from_millis(50),
                    None,
                    "blocked",
                )
                .err()
                .map(|error| failure_code(&error))
        });
        assert_eq!(blocked.join().unwrap(), Some("ACTION_TIMEOUT"));
        drop(permit);
        assert!(budget
            .acquire(128, Instant::now() + Duration::from_secs(1), None, "next")
            .is_ok());
        let error =
            match budget.acquire(129, Instant::now() + Duration::from_secs(1), None, "large") {
                Ok(_) => panic!("超出聚合内存预算的进程许可不应成功"),
                Err(error) => error,
            };
        assert_eq!(failure_code(&error), "ACTION_PROCESS_BUDGET_EXCEEDED");
    }

    fn test_process_limits() -> ProcessLimits {
        ProcessLimits {
            job_memory_bytes: 128 * 1024 * 1024,
            active_process_limit: 4,
            cpu_rate_percent: 100,
        }
    }

    fn command_interpreter() -> PathBuf {
        std::env::var_os("ComSpec")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32\cmd.exe"))
    }

    #[test]
    fn windows_command_line_quoting_handles_spaces_quotes_and_slashes() {
        let command_line = build_command_line(
            OsStr::new(r"C:\Program Files\tool.exe"),
            &[
                OsString::from("plain"),
                OsString::from("two words"),
                OsString::from("quote\"inside"),
                OsString::from("trailing\\"),
            ],
        );
        assert_eq!(
            String::from_utf16(&command_line[..command_line.len() - 1]).unwrap(),
            r#""C:\Program Files\tool.exe" plain "two words" "quote\"inside" trailing\"#
        );
    }

    #[test]
    fn supervisor_atomically_runs_in_job_and_captures_both_streams() {
        let executable = command_interpreter();
        let directory = std::env::current_dir().unwrap();
        let output = run_supervised(SupervisorSpec {
            executable: &executable,
            directory: &directory,
            arguments: ["/D", "/S", "/C", "echo output& echo error 1>&2"]
                .into_iter()
                .map(OsString::from)
                .collect(),
            environment: Vec::new(),
            stdin: None,
            capture_stdout: true,
            capture_stderr: true,
            output_budget: 1024,
            deadline: Instant::now() + Duration::from_secs(5),
            cancelled: None,
            limits: test_process_limits(),
            process_budget: default_controlled_process_budget(),
            label: "supervisor-capture-test",
        })
        .unwrap();
        assert_eq!(output.exit_code, 0);
        assert!(String::from_utf8_lossy(&output.stdout).contains("output"));
        assert!(String::from_utf8_lossy(&output.stderr).contains("error"));
    }

    #[test]
    fn supervisor_combines_stdout_and_stderr_budget() {
        let executable = command_interpreter();
        let directory = std::env::current_dir().unwrap();
        let error = run_supervised(SupervisorSpec {
            executable: &executable,
            directory: &directory,
            arguments: ["/D", "/S", "/C", "echo 123456789& echo 123456789 1>&2"]
                .into_iter()
                .map(OsString::from)
                .collect(),
            environment: Vec::new(),
            stdin: None,
            capture_stdout: true,
            capture_stderr: true,
            output_budget: 12,
            deadline: Instant::now() + Duration::from_secs(5),
            cancelled: None,
            limits: test_process_limits(),
            process_budget: default_controlled_process_budget(),
            label: "supervisor-budget-test",
        })
        .unwrap_err();
        assert_eq!(failure_code(&error), "ACTION_OUTPUT_LIMIT_EXCEEDED");
    }

    #[test]
    fn supervisor_deadline_interrupts_blocked_stdin_writer() {
        let executable = command_interpreter();
        let directory = std::env::current_dir().unwrap();
        let started = Instant::now();
        let error = run_supervised(SupervisorSpec {
            executable: &executable,
            directory: &directory,
            arguments: ["/D", "/S", "/C", "ping -n 30 127.0.0.1 >nul"]
                .into_iter()
                .map(OsString::from)
                .collect(),
            environment: Vec::new(),
            stdin: Some(vec![0x5a; 4 * 1024 * 1024]),
            capture_stdout: false,
            capture_stderr: true,
            output_budget: 1024,
            deadline: Instant::now() + Duration::from_millis(100),
            cancelled: None,
            limits: test_process_limits(),
            process_budget: default_controlled_process_budget(),
            label: "supervisor-stdin-deadline-test",
        })
        .unwrap_err();
        assert_eq!(failure_code(&error), "ACTION_TIMEOUT");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn supervisor_rejects_cancelled_request_before_spawn() {
        let cancelled = AtomicBool::new(true);
        let error = run_supervised(SupervisorSpec {
            executable: Path::new("does-not-exist.exe"),
            directory: Path::new("."),
            arguments: Vec::new(),
            environment: Vec::new(),
            stdin: None,
            capture_stdout: false,
            capture_stderr: false,
            output_budget: 0,
            deadline: Instant::now() + Duration::from_secs(5),
            cancelled: Some(&cancelled),
            limits: test_process_limits(),
            process_budget: default_controlled_process_budget(),
            label: "supervisor-cancel-before-spawn-test",
        })
        .unwrap_err();
        assert_eq!(failure_code(&error), "ACTION_CANCELLED");
    }

    #[test]
    fn per_path_uses_request_acceptance_as_total_deadline() {
        let executable = command_interpreter().canonicalize().unwrap();
        let provider = LoadedAction::from_verified_parts(
            executable.parent().unwrap().to_path_buf(),
            ActionDescriptor {
                id: "vendor.deadline-test".into(),
                display_name: "Deadline test".into(),
                executable: executable
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                arguments: vec!["/D".into(), "/C".into(), "exit /b 0".into()],
                run_mode: ActionRunMode::PerPath,
                timeout_ms: 10,
                max_paths: 2,
                output_format: ActionOutputFormat::None,
                max_output_bytes: 64 * 1024,
                parameters: Vec::new(),
            },
            executable,
        )
        .unwrap();
        let action = ActionConfig {
            provider: "vendor.deadline-test".into(),
            parameters: BTreeMap::new(),
        };
        let cancelled = AtomicBool::new(false);
        let accepted_at = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
        let policy = ActionRuntimePolicy {
            process_limits: test_process_limits(),
            process_budget: Arc::new(ProcessBudget::new(2, 256 * 1024 * 1024)),
            recycle_timeout: Duration::from_secs(1),
            shell_timeout: Duration::from_secs(1),
            config_directory: std::env::temp_dir(),
        };
        let error = execute_external_provider(
            &provider,
            &action,
            &[PathBuf::from("one"), PathBuf::from("two")],
            "deadline-region",
            &cancelled,
            &policy,
            accepted_at,
        )
        .unwrap_err();
        assert_eq!(failure_code(&error), "ACTION_TIMEOUT");
    }
}
