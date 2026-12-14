use crate::config::ResourceGovernanceConfig;
use crate::events::EventHub;
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, WPARAM};
use windows::Win32::System::Memory::{
    CreateMemoryResourceNotification, LowMemoryResourceNotification,
    QueryMemoryResourceNotification,
};
use windows::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetGuiResources, GetProcessHandleCount, GR_GDIOBJECTS, GR_USEROBJECTS,
};
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};

#[derive(Clone, Default)]
pub struct ResourcePressure {
    constrained: Arc<AtomicBool>,
}

impl ResourcePressure {
    pub fn is_constrained(&self) -> bool {
        self.constrained.load(Ordering::Acquire)
    }

    fn set_constrained(&self, value: bool) -> bool {
        self.constrained.swap(value, Ordering::AcqRel) != value
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceSnapshot {
    pub working_set_bytes: usize,
    pub peak_working_set_bytes: usize,
    pub private_bytes: usize,
    pub pagefile_bytes: usize,
    pub process_handles: Option<u32>,
    pub gdi_objects: u32,
    pub user_objects: u32,
}

pub struct ResourceGovernor {
    stop: Option<mpsc::Sender<()>>,
    worker: Option<JoinHandle<()>>,
    events: EventHub,
}

struct LowMemoryNotification(HANDLE);

impl LowMemoryNotification {
    fn create() -> Option<Self> {
        unsafe { CreateMemoryResourceNotification(LowMemoryResourceNotification) }
            .ok()
            .map(Self)
    }

    fn is_low(&self) -> Option<bool> {
        let mut low = windows::core::BOOL::default();
        unsafe { QueryMemoryResourceNotification(self.0, &mut low) }
            .ok()
            .map(|()| low.as_bool())
    }
}

impl Drop for LowMemoryNotification {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

impl ResourceGovernor {
    pub fn start(
        config: &ResourceGovernanceConfig,
        events: EventHub,
        main_thread_id: u32,
        pressure: ResourcePressure,
    ) -> Result<Option<Self>> {
        if !config.enabled {
            return Ok(None);
        }
        let policy = config.clone();
        let (stop, receiver) = mpsc::channel();
        let worker_events = events.clone();
        let worker = thread::Builder::new()
            .name("resource-governor".into())
            .stack_size(256 * 1024)
            .spawn(move || monitor_loop(policy, worker_events, main_thread_id, pressure, receiver))
            .context("无法启动资源治理线程")?;
        Ok(Some(Self {
            stop: Some(stop),
            worker: Some(worker),
            events,
        }))
    }

    fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                self.events.emit(
                    "engine.error",
                    None,
                    json!({"code":"RESOURCE_GOVERNOR_PANICKED","message":"资源治理线程异常终止"}),
                );
            }
        }
    }

    pub fn shutdown(mut self) {
        self.stop();
    }
}

impl Drop for ResourceGovernor {
    fn drop(&mut self) {
        self.stop();
    }
}

fn monitor_loop(
    policy: ResourceGovernanceConfig,
    events: EventHub,
    main_thread_id: u32,
    pressure: ResourcePressure,
    stop: mpsc::Receiver<()>,
) {
    let interval = Duration::from_millis(policy.sample_interval_ms);
    let soft_bytes = policy.soft_private_memory_mib.saturating_mul(1024 * 1024);
    let hard_bytes = policy.hard_private_memory_mib.saturating_mul(1024 * 1024);
    let recovery_bytes = soft_bytes.saturating_mul(80) / 100;
    let soft_duration = Duration::from_millis(policy.soft_limit_duration_ms);
    let hard_duration = Duration::from_millis(policy.hard_limit_duration_ms);
    let recovery_duration = Duration::from_millis(policy.recovery_duration_ms);
    let mut soft_since: Option<std::time::Instant> = None;
    let mut hard_since: Option<std::time::Instant> = None;
    let mut recovery_since: Option<std::time::Instant> = None;
    let mut sampling_failed = false;
    let low_memory = LowMemoryNotification::create();

    loop {
        match stop.recv_timeout(interval) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let Some(snapshot) = snapshot() else {
            if !sampling_failed {
                sampling_failed = true;
                events.emit(
                    "engine.warning",
                    None,
                    json!({"code":"RESOURCE_SAMPLING_FAILED","message":"无法读取当前进程资源计数"}),
                );
            }
            continue;
        };
        sampling_failed = false;
        let system_low_memory = low_memory.as_ref().and_then(LowMemoryNotification::is_low);
        let sampled_at_unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        events.emit_transient(
            "engine.health",
            None,
            json!({
                "resources":snapshot,
                "systemLowMemory":system_low_memory,
                "constrained":pressure.is_constrained(),
                "resourceSampling":{"healthy":true,"sampledAtUnixMs":sampled_at_unix_ms}
            }),
        );

        let soft_exceeded = snapshot.private_bytes >= soft_bytes || system_low_memory == Some(true);
        let hard_exceeded = snapshot.private_bytes >= hard_bytes
            || snapshot
                .process_handles
                .is_some_and(|count| count >= policy.max_process_handles)
            || snapshot.gdi_objects >= policy.max_gdi_objects
            || snapshot.user_objects >= policy.max_user_objects;

        let now = std::time::Instant::now();
        update_threshold_since(&mut soft_since, soft_exceeded, now);
        update_threshold_since(&mut hard_since, hard_exceeded, now);

        if hard_exceeded && pressure.set_constrained(true) {
            events.emit(
                "engine.resource-constrained",
                None,
                json!({
                    "reason":"hard-limit",
                    "resources":snapshot,
                    "systemLowMemory":system_low_memory,
                    "policy":{"physicsTickDivisor":2,"newActionsAccepted":false}
                }),
            );
        } else if (system_low_memory == Some(true)
            || elapsed_at_least(soft_since, now, soft_duration))
            && pressure.set_constrained(true)
        {
            events.emit(
                "engine.resource-constrained",
                None,
                json!({
                    "reason":"soft-limit",
                    "resources":snapshot,
                    "systemLowMemory":system_low_memory,
                    "policy":{
                        "softPrivateMemoryMib":policy.soft_private_memory_mib,
                        "physicsTickDivisor":2,
                        "newActionsAccepted":false
                    }
                }),
            );
        }

        if pressure.is_constrained()
            && snapshot.private_bytes <= recovery_bytes
            && !hard_exceeded
            && system_low_memory != Some(true)
        {
            update_threshold_since(&mut recovery_since, true, now);
            if elapsed_at_least(recovery_since, now, recovery_duration)
                && pressure.set_constrained(false)
            {
                recovery_since = None;
                soft_since = None;
                events.emit(
                    "engine.resource-recovered",
                    None,
                    json!({"resources":snapshot}),
                );
            }
        } else {
            recovery_since = None;
        }

        if policy.auto_safe_mode && elapsed_at_least(hard_since, now, hard_duration) {
            pressure.set_constrained(true);
            events.emit(
                "engine.error",
                None,
                json!({
                    "code":"RESOURCE_HARD_LIMIT",
                    "message":"资源连续超过硬上限，引擎正在安全退出并恢复 Windows 原生桌面",
                    "resources":snapshot
                }),
            );
            let posted = unsafe {
                PostThreadMessageW(main_thread_id, WM_QUIT, WPARAM(0), LPARAM(0)).is_ok()
            };
            if !posted {
                events.emit(
                    "engine.error",
                    None,
                    json!({
                        "code":"RESOURCE_SAFE_MODE_SIGNAL_FAILED",
                        "message":"无法通知主线程安全退出，将在看门狗期限后终止本进程"
                    }),
                );
            }
            match stop.recv_timeout(Duration::from_secs(10)) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    // If the UI thread cannot complete cleanup, terminating this asInvoker
                    // process removes every owned desktop window and closes all Job handles.
                    std::process::exit(75);
                }
            }
        }
    }
}

fn update_threshold_since(
    since: &mut Option<std::time::Instant>,
    active: bool,
    now: std::time::Instant,
) {
    if active {
        since.get_or_insert(now);
    } else {
        *since = None;
    }
}

fn elapsed_at_least(
    since: Option<std::time::Instant>,
    now: std::time::Instant,
    duration: Duration,
) -> bool {
    since.is_some_and(|started| now.saturating_duration_since(started) >= duration)
}

pub fn snapshot() -> Option<ResourceSnapshot> {
    let process = unsafe { GetCurrentProcess() };
    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    let succeeded = unsafe {
        K32GetProcessMemoryInfo(
            process,
            &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
            counters.cb,
        )
        .as_bool()
    };
    if !succeeded {
        return None;
    }
    let mut handles = 0_u32;
    let process_handles = unsafe { GetProcessHandleCount(process, &mut handles) }
        .ok()
        .map(|()| handles);
    Some(ResourceSnapshot {
        working_set_bytes: counters.WorkingSetSize,
        peak_working_set_bytes: counters.PeakWorkingSetSize,
        private_bytes: counters.PrivateUsage,
        pagefile_bytes: counters.PagefileUsage,
        process_handles,
        gdi_objects: unsafe { GetGuiResources(process, GR_GDIOBJECTS) },
        user_objects: unsafe { GetGuiResources(process, GR_USEROBJECTS) },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn current_process_resource_snapshot_is_available() {
        let snapshot = snapshot().unwrap();
        assert!(snapshot.working_set_bytes > 0);
        assert!(snapshot.private_bytes > 0);
        assert!(snapshot.process_handles.unwrap_or_default() > 0);
    }

    #[test]
    fn threshold_duration_requires_continuous_pressure() {
        let started = Instant::now();
        let mut since = None;
        update_threshold_since(&mut since, true, started);
        assert!(!elapsed_at_least(
            since,
            started + Duration::from_millis(999),
            Duration::from_secs(1)
        ));
        assert!(elapsed_at_least(
            since,
            started + Duration::from_secs(1),
            Duration::from_secs(1)
        ));
        update_threshold_since(&mut since, false, started + Duration::from_secs(2));
        assert!(since.is_none());
    }
}
