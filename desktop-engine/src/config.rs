use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

pub const CURRENT_SCHEMA_VERSION: u32 = 2;
pub const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EngineConfig {
    pub schema_version: u32,
    #[serde(default = "default_event_port")]
    pub event_port: u16,
    #[serde(default)]
    pub show_test_labels: bool,
    #[serde(default)]
    pub plugin_directories: Vec<PathBuf>,
    #[serde(default)]
    pub trusted_plugin_ids: Vec<String>,
    #[serde(default)]
    pub log_directory: Option<PathBuf>,
    #[serde(default)]
    pub reliability: ReliabilityConfig,
    #[serde(default)]
    pub physics: PhysicsConfig,
    #[serde(default)]
    pub resource_governance: ResourceGovernanceConfig,
    #[serde(default)]
    pub regions: Vec<RegionConfig>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhysicsConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_physics_port")]
    pub command_port: u16,
    #[serde(default = "default_physics_tick_hz")]
    pub tick_hz: u32,
    #[serde(default = "default_physics_max_speed")]
    pub max_speed: f64,
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            command_port: default_physics_port(),
            tick_hz: default_physics_tick_hz(),
            max_speed: default_physics_max_speed(),
        }
    }
}

fn default_physics_port() -> u16 {
    47362
}

fn default_physics_tick_hz() -> u32 {
    60
}

fn default_physics_max_speed() -> f64 {
    2400.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceGovernanceConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_resource_sample_interval_ms")]
    pub sample_interval_ms: u64,
    #[serde(default = "default_soft_private_memory_mib")]
    pub soft_private_memory_mib: usize,
    #[serde(default = "default_hard_private_memory_mib")]
    pub hard_private_memory_mib: usize,
    #[serde(default = "default_max_process_handles")]
    pub max_process_handles: u32,
    #[serde(default = "default_max_gdi_objects")]
    pub max_gdi_objects: u32,
    #[serde(default = "default_max_user_objects")]
    pub max_user_objects: u32,
    #[serde(default = "default_hard_limit_samples")]
    pub hard_limit_samples: u32,
    #[serde(default = "default_soft_limit_duration_ms")]
    pub soft_limit_duration_ms: u64,
    #[serde(default = "default_hard_limit_duration_ms")]
    pub hard_limit_duration_ms: u64,
    #[serde(default = "default_recovery_duration_ms")]
    pub recovery_duration_ms: u64,
    #[serde(default = "default_true")]
    pub auto_safe_mode: bool,
    #[serde(default = "default_plugin_job_memory_mib")]
    pub plugin_job_memory_mib: usize,
    #[serde(default = "default_plugin_max_processes")]
    pub plugin_max_processes: u32,
    #[serde(default = "default_max_concurrent_plugin_processes")]
    pub max_concurrent_plugin_processes: usize,
    #[serde(default = "default_plugin_aggregate_memory_mib")]
    pub plugin_aggregate_memory_mib: usize,
    #[serde(default = "default_plugin_cpu_rate_percent")]
    pub plugin_cpu_rate_percent: u32,
    #[serde(default = "default_recycle_timeout_ms")]
    pub recycle_timeout_ms: u64,
    #[serde(default = "default_shell_action_timeout_ms")]
    pub shell_action_timeout_ms: u64,
    #[serde(default = "default_max_desktop_surface_megapixels")]
    pub max_desktop_surface_megapixels: u32,
    #[serde(default = "default_max_physics_updates_per_second")]
    pub max_physics_updates_per_second: u32,
}

impl Default for ResourceGovernanceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            sample_interval_ms: default_resource_sample_interval_ms(),
            soft_private_memory_mib: default_soft_private_memory_mib(),
            hard_private_memory_mib: default_hard_private_memory_mib(),
            max_process_handles: default_max_process_handles(),
            max_gdi_objects: default_max_gdi_objects(),
            max_user_objects: default_max_user_objects(),
            hard_limit_samples: default_hard_limit_samples(),
            soft_limit_duration_ms: default_soft_limit_duration_ms(),
            hard_limit_duration_ms: default_hard_limit_duration_ms(),
            recovery_duration_ms: default_recovery_duration_ms(),
            auto_safe_mode: true,
            plugin_job_memory_mib: default_plugin_job_memory_mib(),
            plugin_max_processes: default_plugin_max_processes(),
            max_concurrent_plugin_processes: default_max_concurrent_plugin_processes(),
            plugin_aggregate_memory_mib: default_plugin_aggregate_memory_mib(),
            plugin_cpu_rate_percent: default_plugin_cpu_rate_percent(),
            recycle_timeout_ms: default_recycle_timeout_ms(),
            shell_action_timeout_ms: default_shell_action_timeout_ms(),
            max_desktop_surface_megapixels: default_max_desktop_surface_megapixels(),
            max_physics_updates_per_second: default_max_physics_updates_per_second(),
        }
    }
}

fn default_resource_sample_interval_ms() -> u64 {
    5_000
}
fn default_soft_private_memory_mib() -> usize {
    192
}
fn default_hard_private_memory_mib() -> usize {
    384
}
fn default_max_process_handles() -> u32 {
    4_096
}
fn default_max_gdi_objects() -> u32 {
    2_048
}
fn default_max_user_objects() -> u32 {
    2_048
}
fn default_hard_limit_samples() -> u32 {
    3
}
fn default_soft_limit_duration_ms() -> u64 {
    15_000
}
fn default_hard_limit_duration_ms() -> u64 {
    15_000
}
fn default_recovery_duration_ms() -> u64 {
    30_000
}
fn default_plugin_job_memory_mib() -> usize {
    256
}
fn default_plugin_max_processes() -> u32 {
    8
}
fn default_max_concurrent_plugin_processes() -> usize {
    4
}
fn default_plugin_aggregate_memory_mib() -> usize {
    512
}
fn default_plugin_cpu_rate_percent() -> u32 {
    50
}
fn default_recycle_timeout_ms() -> u64 {
    120_000
}
fn default_shell_action_timeout_ms() -> u64 {
    15_000
}
fn default_max_desktop_surface_megapixels() -> u32 {
    64
}
fn default_max_physics_updates_per_second() -> u32 {
    7_680
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReliabilityConfig {
    #[serde(default = "default_event_queue_capacity")]
    pub event_queue_capacity: usize,
    #[serde(default = "default_max_event_bytes")]
    pub max_event_bytes: usize,
    #[serde(default = "default_action_queue_capacity")]
    pub action_queue_capacity: usize,
    #[serde(default = "default_max_drop_items")]
    pub max_drop_items: usize,
    #[serde(default = "default_max_drop_path_bytes")]
    pub max_drop_path_bytes: usize,
    #[serde(default = "default_action_queue_memory_bytes")]
    pub action_queue_memory_bytes: usize,
    #[serde(default = "default_max_log_bytes")]
    pub max_log_bytes: u64,
    #[serde(default = "default_retained_log_files")]
    pub retained_log_files: usize,
    #[serde(default = "default_max_event_clients")]
    pub max_event_clients: usize,
    #[serde(default = "default_drag_over_interval_ms")]
    pub drag_over_interval_ms: u64,
}

impl Default for ReliabilityConfig {
    fn default() -> Self {
        Self {
            event_queue_capacity: default_event_queue_capacity(),
            max_event_bytes: default_max_event_bytes(),
            action_queue_capacity: default_action_queue_capacity(),
            max_drop_items: default_max_drop_items(),
            max_drop_path_bytes: default_max_drop_path_bytes(),
            action_queue_memory_bytes: default_action_queue_memory_bytes(),
            max_log_bytes: default_max_log_bytes(),
            retained_log_files: default_retained_log_files(),
            max_event_clients: default_max_event_clients(),
            drag_over_interval_ms: default_drag_over_interval_ms(),
        }
    }
}

fn default_event_queue_capacity() -> usize {
    512
}
fn default_max_event_bytes() -> usize {
    64 * 1024
}
fn default_action_queue_capacity() -> usize {
    64
}
fn default_max_drop_items() -> usize {
    512
}
fn default_max_drop_path_bytes() -> usize {
    4 * 1024 * 1024
}
fn default_action_queue_memory_bytes() -> usize {
    32 * 1024 * 1024
}
fn default_max_log_bytes() -> u64 {
    10 * 1024 * 1024
}
fn default_retained_log_files() -> usize {
    5
}
fn default_max_event_clients() -> usize {
    8
}
fn default_drag_over_interval_ms() -> u64 {
    50
}

fn default_event_port() -> u16 {
    47361
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegionConfig {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub monitor: MonitorSelector,
    pub bounds: RegionBounds,
    #[serde(default)]
    pub input: InputMode,
    #[serde(default)]
    pub action: ActionConfig,
    #[serde(default)]
    pub appearance: AppearanceConfig,
    #[serde(default)]
    pub animation_bindings: BTreeMap<String, String>,
    #[serde(default)]
    pub physics: PhysicsBodyConfig,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhysicsBodyConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub gravity_x: f64,
    #[serde(default)]
    pub gravity_y: f64,
    #[serde(default = "default_physics_damping")]
    pub damping: f64,
    #[serde(default = "default_physics_restitution")]
    pub restitution: f64,
}

impl Default for PhysicsBodyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            gravity_x: 0.0,
            gravity_y: 0.0,
            damping: default_physics_damping(),
            restitution: default_physics_restitution(),
        }
    }
}

fn default_physics_damping() -> f64 {
    0.995
}

fn default_physics_restitution() -> f64 {
    0.65
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type", deny_unknown_fields)]
pub enum MonitorSelector {
    #[default]
    Primary,
    Index {
        index: usize,
    },
    Device {
        name: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegionBounds {
    #[serde(default)]
    pub unit: BoundsUnit,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub use_work_area: bool,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BoundsUnit {
    #[default]
    Pixels,
    Percent,
    IconGrid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InputMode {
    PassThrough,
    #[default]
    DropOnly,
    ClickOnly,
    Interactive,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActionConfig {
    #[serde(default = "default_action_provider")]
    pub provider: String,
    #[serde(default)]
    pub parameters: BTreeMap<String, Value>,
}

impl Default for ActionConfig {
    fn default() -> Self {
        Self {
            provider: default_action_provider(),
            parameters: BTreeMap::new(),
        }
    }
}

fn default_action_provider() -> String {
    "engine.emit".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppearanceConfig {
    #[serde(default = "default_background")]
    pub background: String,
    #[serde(default = "default_border")]
    pub border: String,
    #[serde(default = "default_active_background")]
    pub active_background: String,
    #[serde(default = "default_active_border")]
    pub active_border: String,
    #[serde(default = "default_opacity")]
    pub opacity: u8,
    #[serde(default = "default_border_width")]
    pub border_width: i32,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            background: default_background(),
            border: default_border(),
            active_background: default_active_background(),
            active_border: default_active_border(),
            opacity: default_opacity(),
            border_width: default_border_width(),
        }
    }
}

fn default_background() -> String {
    "#16181D".into()
}
fn default_border() -> String {
    "#68707D".into()
}
fn default_active_background() -> String {
    "#29171B".into()
}
fn default_active_border() -> String {
    "#FF6070".into()
}
fn default_opacity() -> u8 {
    210
}
fn default_border_width() -> i32 {
    2
}

impl EngineConfig {
    pub fn load(path: &Path) -> Result<Self> {
        Self::load_with_warnings(path).map(|(config, _warnings)| config)
    }

    pub fn load_with_warnings(path: &Path) -> Result<(Self, Vec<String>)> {
        let raw = read_config_bytes(path)?;
        let mut config: Self = serde_json::from_slice(&raw)
            .with_context(|| format!("配置不是有效 JSON：{}", path.display()))?;
        let warnings = config.normalize_legacy_icon_grid();
        config.validate()?;
        Ok((config, warnings))
    }

    pub fn normalize_legacy_icon_grid(&mut self) -> Vec<String> {
        let mut warnings = Vec::new();
        for region in &mut self.regions {
            if !matches!(region.bounds.unit, BoundsUnit::IconGrid) {
                continue;
            }
            let values = [
                region.bounds.x,
                region.bounds.y,
                region.bounds.width,
                region.bounds.height,
            ];
            if values.iter().any(|value| !value.is_finite())
                || region.bounds.x < 0.0
                || region.bounds.y < 0.0
                || region.bounds.width <= 0.0
                || region.bounds.height <= 0.0
            {
                continue;
            }
            let normalized = [
                region.bounds.x.round().max(0.0),
                region.bounds.y.round().max(0.0),
                region.bounds.width.round().max(1.0),
                region.bounds.height.round().max(1.0),
            ];
            if values != normalized {
                region.bounds.x = normalized[0];
                region.bounds.y = normalized[1];
                region.bounds.width = normalized[2];
                region.bounds.height = normalized[3];
                warnings.push(format!(
                    "区域 {} 使用旧版小数 iconGrid，已在内存中吸附为整数槽位；保存配置后永久迁移",
                    region.id
                ));
            }
        }
        warnings
    }

    pub fn validate(&self) -> Result<()> {
        if self.schema_version != CURRENT_SCHEMA_VERSION {
            bail!(
                "不支持的 schemaVersion={}，当前引擎只支持 {}",
                self.schema_version,
                CURRENT_SCHEMA_VERSION
            );
        }
        if self.event_port == 0 {
            bail!("eventPort 不能为 0");
        }
        if self.physics.enabled && self.physics.command_port == 0 {
            bail!("physics.commandPort 不能为 0");
        }
        if self.physics.enabled && self.physics.command_port == self.event_port {
            bail!("physics.commandPort 不能与 eventPort 相同");
        }
        if !(15..=240).contains(&self.physics.tick_hz) {
            bail!("physics.tickHz 必须位于 15..240");
        }
        if !self.physics.max_speed.is_finite()
            || !(1.0..=20_000.0).contains(&self.physics.max_speed)
        {
            bail!("physics.maxSpeed 必须位于 1..20000");
        }
        validate_range(
            "reliability.eventQueueCapacity",
            self.reliability.event_queue_capacity,
            64,
            65_536,
        )?;
        validate_range(
            "reliability.maxEventBytes",
            self.reliability.max_event_bytes,
            1024,
            1024 * 1024,
        )?;
        validate_range(
            "reliability.actionQueueCapacity",
            self.reliability.action_queue_capacity,
            1,
            4_096,
        )?;
        validate_range(
            "reliability.maxDropItems",
            self.reliability.max_drop_items,
            1,
            10_000,
        )?;
        validate_range(
            "reliability.maxDropPathBytes",
            self.reliability.max_drop_path_bytes,
            64 * 1024,
            64 * 1024 * 1024,
        )?;
        validate_range(
            "reliability.actionQueueMemoryBytes",
            self.reliability.action_queue_memory_bytes,
            1024 * 1024,
            256 * 1024 * 1024,
        )?;
        if self.reliability.action_queue_memory_bytes < self.reliability.max_drop_path_bytes {
            bail!("actionQueueMemoryBytes 不能小于 maxDropPathBytes");
        }
        validate_range(
            "reliability.retainedLogFiles",
            self.reliability.retained_log_files,
            1,
            20,
        )?;
        validate_range(
            "reliability.maxEventClients",
            self.reliability.max_event_clients,
            1,
            64,
        )?;
        if !(10..=1000).contains(&self.reliability.drag_over_interval_ms) {
            bail!("reliability.dragOverIntervalMs 必须位于 10..1000");
        }
        let event_budget = self
            .reliability
            .event_queue_capacity
            .checked_mul(self.reliability.max_event_bytes)
            .ok_or_else(|| anyhow::anyhow!("事件缓冲预算溢出"))?;
        if event_budget > 32 * 1024 * 1024 {
            bail!("eventQueueCapacity × maxEventBytes 不能超过 33554432 字节");
        }
        if !(64 * 1024..=1024 * 1024 * 1024).contains(&self.reliability.max_log_bytes) {
            bail!("reliability.maxLogBytes 必须位于 65536..1073741824");
        }
        let governance = &self.resource_governance;
        if !(1_000..=60_000).contains(&governance.sample_interval_ms) {
            bail!("resourceGovernance.sampleIntervalMs 必须位于 1000..60000");
        }
        if !(32..=8_192).contains(&governance.soft_private_memory_mib)
            || !(64..=16_384).contains(&governance.hard_private_memory_mib)
            || governance.soft_private_memory_mib >= governance.hard_private_memory_mib
        {
            bail!("resourceGovernance 私有内存软阈值必须小于硬阈值，且位于允许范围");
        }
        if !(256..=65_535).contains(&governance.max_process_handles)
            || !(128..=10_000).contains(&governance.max_gdi_objects)
            || !(128..=10_000).contains(&governance.max_user_objects)
        {
            bail!("resourceGovernance 句柄/GDI/USER 上限无效");
        }
        if !(1..=10).contains(&governance.hard_limit_samples)
            || !(1_000..=300_000).contains(&governance.soft_limit_duration_ms)
            || !(1_000..=300_000).contains(&governance.hard_limit_duration_ms)
            || !(1_000..=600_000).contains(&governance.recovery_duration_ms)
            || !(32..=4_096).contains(&governance.plugin_job_memory_mib)
            || !(1..=64).contains(&governance.plugin_max_processes)
            || !(1..=32).contains(&governance.max_concurrent_plugin_processes)
            || !(32..=8_192).contains(&governance.plugin_aggregate_memory_mib)
            || !(5..=100).contains(&governance.plugin_cpu_rate_percent)
            || !(1_000..=300_000).contains(&governance.recycle_timeout_ms)
            || !(1_000..=60_000).contains(&governance.shell_action_timeout_ms)
            || !(8..=512).contains(&governance.max_desktop_surface_megapixels)
            || !(240..=30_720).contains(&governance.max_physics_updates_per_second)
        {
            bail!("resourceGovernance 的动作、桌面或物理资源上限无效");
        }
        if governance.plugin_aggregate_memory_mib < governance.plugin_job_memory_mib {
            bail!("resourceGovernance.pluginAggregateMemoryMib 不能小于 pluginJobMemoryMib");
        }
        let parent_budget = self
            .reliability
            .action_queue_memory_bytes
            .checked_add(event_budget)
            .ok_or_else(|| anyhow::anyhow!("父进程内存预算组合溢出"))?;
        let hard_parent_budget = governance
            .hard_private_memory_mib
            .saturating_mul(1024 * 1024)
            .saturating_mul(3)
            / 4;
        if parent_budget > hard_parent_budget {
            bail!("动作队列与事件缓冲预算合计不能超过私有内存硬阈值的 75%");
        }
        if self.regions.len() > 128 {
            bail!("regions 最多允许 128 个区域");
        }
        if !self.regions.iter().any(|region| region.enabled) {
            bail!("至少需要一个 enabled=true 的区域");
        }
        let physics_body_count = self
            .regions
            .iter()
            .filter(|region| region.enabled && region.physics.enabled)
            .count() as u32;
        if self.physics.enabled
            && physics_body_count.saturating_mul(self.physics.tick_hz)
                > governance.max_physics_updates_per_second
        {
            bail!(
                "启用的物理区域数 × tickHz 不能超过 {}",
                governance.max_physics_updates_per_second
            );
        }
        if self.plugin_directories.len() > 32 {
            bail!("pluginDirectories 最多允许 32 项");
        }
        for directory in &self.plugin_directories {
            validate_config_path("pluginDirectories", directory)?;
        }
        if self.trusted_plugin_ids.len() > 32 {
            bail!("trustedPluginIds 最多允许 32 项");
        }
        let mut trusted_ids = HashSet::new();
        for plugin_id in &self.trusted_plugin_ids {
            validate_plugin_trust_entry(plugin_id)?;
            if !trusted_ids.insert(plugin_id.as_str()) {
                bail!("trustedPluginIds 包含重复项：{plugin_id}");
            }
        }
        if let Some(directory) = &self.log_directory {
            validate_config_path("logDirectory", directory)?;
        }

        let mut ids = HashSet::new();
        for region in &self.regions {
            validate_identifier("区域 id", &region.id)?;
            if !ids.insert(region.id.as_str()) {
                bail!("区域 id 重复：{}", region.id);
            }
            if region.label.chars().count() > 128 {
                bail!("区域 {} 的 label 最多 128 个字符", region.id);
            }
            let values = [
                region.bounds.x,
                region.bounds.y,
                region.bounds.width,
                region.bounds.height,
            ];
            if values.iter().any(|value| !value.is_finite()) {
                bail!("区域 {} 的坐标必须是有限数值", region.id);
            }
            if region.bounds.width <= 0.0 || region.bounds.height <= 0.0 {
                bail!("区域 {} 的 width/height 必须大于 0", region.id);
            }
            if matches!(region.bounds.unit, BoundsUnit::Pixels)
                && (region.bounds.x.abs() > 1_000_000.0
                    || region.bounds.y.abs() > 1_000_000.0
                    || region.bounds.width > 1_000_000.0
                    || region.bounds.height > 1_000_000.0)
            {
                bail!("区域 {} 的像素坐标或尺寸超过安全范围", region.id);
            }
            if matches!(region.bounds.unit, BoundsUnit::Percent)
                && (region.bounds.x < 0.0
                    || region.bounds.y < 0.0
                    || region.bounds.x + region.bounds.width > 100.0
                    || region.bounds.y + region.bounds.height > 100.0)
            {
                bail!("区域 {} 的百分比范围必须位于 0..100", region.id);
            }
            if matches!(region.bounds.unit, BoundsUnit::IconGrid)
                && (region.bounds.x < 0.0
                    || region.bounds.y < 0.0
                    || region.bounds.x > 1_000.0
                    || region.bounds.y > 1_000.0
                    || region.bounds.width > 100.0
                    || region.bounds.height > 100.0)
            {
                bail!("区域 {} 的 iconGrid 范围无效", region.id);
            }
            if matches!(region.bounds.unit, BoundsUnit::IconGrid)
                && values.iter().any(|value| value.fract() != 0.0)
            {
                bail!(
                    "区域 {} 的 iconGrid 必须使用整数列、行和跨度；请通过 Studio 吸附迁移旧配置",
                    region.id
                );
            }
            if matches!(region.bounds.unit, BoundsUnit::IconGrid) && region.physics.enabled {
                bail!(
                    "区域 {} 使用固定 iconGrid 时不能启用 physics；请改用 pixels/percent 或关闭区域物理",
                    region.id
                );
            }
            if region.action.provider == "windows.recycle"
                && !matches!(region.input, InputMode::DropOnly | InputMode::Interactive)
            {
                bail!("回收区域 {} 必须允许拖放输入", region.id);
            }
            validate_action(&region.id, &region.action)?;
            parse_rgb(&region.appearance.background)?;
            parse_rgb(&region.appearance.border)?;
            parse_rgb(&region.appearance.active_background)?;
            parse_rgb(&region.appearance.active_border)?;
            if !(1..=32).contains(&region.appearance.border_width) {
                bail!("区域 {} 的 borderWidth 必须位于 1..32", region.id);
            }
            if region.appearance.opacity == 0 && !matches!(region.input, InputMode::PassThrough) {
                bail!("区域 {} 不可在截获输入时使用 opacity=0", region.id);
            }
            if region.animation_bindings.len() > 128
                || serde_json::to_vec(&region.animation_bindings)?.len() > 64 * 1024
            {
                bail!("区域 {} 的 animationBindings 超过数量或字节上限", region.id);
            }
            for (event, animation) in &region.animation_bindings {
                if event.is_empty() || event.len() > 128 {
                    bail!("区域 {} 包含无效动画事件名", region.id);
                }
                validate_identifier("animationId", animation)?;
            }
            let physics = &region.physics;
            if [
                physics.gravity_x,
                physics.gravity_y,
                physics.damping,
                physics.restitution,
            ]
            .iter()
            .any(|value| !value.is_finite())
            {
                bail!("区域 {} 的物理参数必须是有限数值", region.id);
            }
            if !(0.0..=1.0).contains(&physics.damping)
                || !(0.0..=1.0).contains(&physics.restitution)
            {
                bail!("区域 {} 的 damping/restitution 必须位于 0..1", region.id);
            }
        }
        Ok(())
    }
}

fn validate_range(name: &str, value: usize, minimum: usize, maximum: usize) -> Result<()> {
    if !(minimum..=maximum).contains(&value) {
        bail!("{name} 必须位于 {minimum}..{maximum}");
    }
    Ok(())
}

fn validate_identifier(name: &str, value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 128
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        bail!("{name} 必须为 1..128 位 ASCII 字母、数字、点、下划线或连字符：{value}");
    }
    Ok(())
}

fn validate_plugin_trust_entry(value: &str) -> Result<()> {
    if let Some((plugin_id, digest)) = value.split_once("@sha256:") {
        validate_identifier("trustedPluginIds plugin id", plugin_id)?;
        if digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        {
            bail!("trustedPluginIds 的 sha256 摘要必须是 64 位小写十六进制");
        }
        return Ok(());
    }
    validate_identifier("trustedPluginIds", value)
}

fn validate_config_path(name: &str, path: &Path) -> Result<()> {
    if path.as_os_str().is_empty() {
        bail!("{name} 不能包含空路径");
    }
    if !path.is_absolute()
        && path.components().any(|part| {
            matches!(
                part,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        bail!("{name} 的相对路径不能逃逸配置目录：{}", path.display());
    }
    Ok(())
}

fn validate_action(region_id: &str, action: &ActionConfig) -> Result<()> {
    validate_identifier("动作 provider", &action.provider)?;
    if action.parameters.len() > 64 {
        bail!("区域 {region_id} 的动作参数最多允许 64 项");
    }
    if serde_json::to_vec(&action.parameters)?.len() > 64 * 1024 {
        bail!("区域 {region_id} 的动作参数不能超过 65536 字节");
    }
    for key in action.parameters.keys() {
        validate_identifier("动作参数名", key)?;
    }

    match action.provider.as_str() {
        "engine.emit" => {}
        "windows.recycle" => require_only_parameters(region_id, action, &[])?,
        "windows.openUri" => {
            require_only_parameters(region_id, action, &["uri"])?;
            let uri = string_parameter(region_id, action, "uri")?;
            if uri.len() > 2048 {
                bail!("区域 {region_id} 的 URI 过长");
            }
            let (scheme, rest) = uri
                .split_once(':')
                .ok_or_else(|| anyhow::anyhow!("区域 {region_id} 的 URI 缺少协议"))?;
            if scheme.is_empty()
                || rest.is_empty()
                || !scheme.bytes().enumerate().all(|(index, byte)| {
                    if index == 0 {
                        byte.is_ascii_alphabetic()
                    } else {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')
                    }
                })
            {
                bail!("区域 {region_id} 的 URI 协议无效");
            }
        }
        "windows.openShell" => {
            require_only_parameters(region_id, action, &["target"])?;
            let target = string_parameter(region_id, action, "target")?;
            if target.len() > 2048 || !target.to_ascii_lowercase().starts_with("shell:") {
                bail!("区域 {region_id} 的 openShell 必须是 shell: 目标");
            }
        }
        "windows.openPath" => {
            require_only_parameters(region_id, action, &["path"])?;
            let path = string_parameter(region_id, action, "path")?;
            validate_config_path("openPath", Path::new(path))?;
        }
        _ => {}
    }
    Ok(())
}

fn string_parameter<'a>(region_id: &str, action: &'a ActionConfig, name: &str) -> Result<&'a str> {
    action
        .parameters
        .get(name)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow::anyhow!("区域 {region_id} 的动作参数 {name} 必须是非空字符串"))
}

fn require_only_parameters(region_id: &str, action: &ActionConfig, allowed: &[&str]) -> Result<()> {
    if let Some(key) = action
        .parameters
        .keys()
        .find(|key| !allowed.contains(&key.as_str()))
    {
        bail!(
            "区域 {region_id} 的提供器 {} 不支持参数 {key}",
            action.provider
        );
    }
    Ok(())
}

pub fn read_config_bytes(path: &Path) -> Result<Vec<u8>> {
    let file = fs::File::open(path).with_context(|| format!("无法打开配置：{}", path.display()))?;
    let mut raw = Vec::with_capacity((MAX_CONFIG_BYTES.min(64 * 1024)) as usize);
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut raw)
        .with_context(|| format!("无法读取配置：{}", path.display()))?;
    if raw.len() as u64 > MAX_CONFIG_BYTES {
        bail!(
            "配置文件超过 {} 字节上限：{}",
            MAX_CONFIG_BYTES,
            path.display()
        );
    }
    Ok(raw)
}

pub fn resolve_config_path(argument: Option<&str>) -> Result<PathBuf> {
    if let Some(path) = argument {
        return Ok(PathBuf::from(path));
    }
    let exe = std::env::current_exe().context("无法定位当前程序")?;
    let portable = exe.parent().unwrap_or(Path::new(".")).join("config.json");
    if portable.exists() {
        return Ok(portable);
    }
    Ok(PathBuf::from("config/default.json"))
}

pub fn write_default_config(path: &Path) -> Result<()> {
    if path.exists() {
        bail!("目标配置已经存在：{}", path.display());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, include_str!("../config/default.json"))?;
    Ok(())
}

pub fn parse_rgb(value: &str) -> Result<u32> {
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() != 6 {
        bail!("颜色必须使用 #RRGGBB 格式：{value}");
    }
    let rgb = u32::from_str_radix(hex, 16).with_context(|| format!("无效颜色：{value}"))?;
    let r = (rgb >> 16) & 0xff;
    let g = (rgb >> 8) & 0xff;
    let b = rgb & 0xff;
    Ok(r | (g << 8) | (b << 16))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        let config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.validate().unwrap();
    }

    #[test]
    fn plugin_trust_accepts_sha256_pins_and_rejects_ambiguous_values() {
        let mut config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.trusted_plugin_ids = vec![format!("vendor.plugin@sha256:{}", "a".repeat(64))];
        config.validate().unwrap();
        config.trusted_plugin_ids = vec!["vendor.plugin@sha256:ABC".into()];
        assert!(config.validate().is_err());
    }

    #[test]
    fn rgb_is_converted_to_colorref() {
        assert_eq!(parse_rgb("#112233").unwrap(), 0x00332211);
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let raw = include_str!("../config/default.json").replace(
            "\"eventPort\": 47361",
            "\"eventPort\": 47361, \"eventPrt\": 1234",
        );
        assert!(serde_json::from_str::<EngineConfig>(&raw).is_err());
    }

    #[test]
    fn relative_paths_cannot_escape_config_directory() {
        let mut config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.plugin_directories = vec![PathBuf::from("../outside")];
        assert!(config.validate().is_err());
    }

    #[test]
    fn percentage_region_must_fit_completely() {
        let mut config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.regions[0].bounds.unit = BoundsUnit::Percent;
        config.regions[0].bounds.x = 90.0;
        config.regions[0].bounds.width = 20.0;
        assert!(config.validate().is_err());
    }

    #[test]
    fn direct_validation_requires_integer_icon_grid_values() {
        let mut config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.regions[0].bounds.x = 0.25;
        assert!(config.validate().is_err());
    }

    #[test]
    fn legacy_icon_grid_values_are_normalized_with_warning() {
        let mut config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.regions[0].bounds.x = 2.4;
        config.regions[0].bounds.y = 1.6;
        config.regions[0].bounds.width = 1.5;
        let warnings = config.normalize_legacy_icon_grid();
        assert_eq!(warnings.len(), 1);
        assert_eq!(config.regions[0].bounds.x, 2.0);
        assert_eq!(config.regions[0].bounds.y, 2.0);
        assert_eq!(config.regions[0].bounds.width, 2.0);
        config.validate().unwrap();
    }

    #[test]
    fn fixed_icon_grid_cannot_enable_region_physics() {
        let mut config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.regions[0].physics.enabled = true;
        assert!(config.validate().is_err());
        config.regions[0].bounds.unit = BoundsUnit::Pixels;
        config.validate().unwrap();
    }

    #[test]
    fn event_buffer_memory_budget_is_bounded() {
        let mut config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.reliability.event_queue_capacity = 65_536;
        config.reliability.max_event_bytes = 1024 * 1024;
        assert!(config.validate().is_err());
    }

    #[test]
    fn process_and_parent_memory_budgets_are_jointly_bounded() {
        let mut config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.resource_governance.plugin_aggregate_memory_mib = 128;
        assert!(config.validate().is_err());

        config.resource_governance.plugin_aggregate_memory_mib = 512;
        config.resource_governance.hard_private_memory_mib = 128;
        config.reliability.action_queue_memory_bytes = 64 * 1024 * 1024;
        config.reliability.event_queue_capacity = 32_768;
        config.reliability.max_event_bytes = 1024;
        assert!(config.validate().is_err());
    }

    #[test]
    fn physics_ports_and_coefficients_are_bounded() {
        let mut config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.physics.enabled = true;
        config.physics.command_port = config.event_port;
        assert!(config.validate().is_err());
        config.physics.command_port = config.event_port + 1;
        config.regions[0].physics.restitution = 1.5;
        assert!(config.validate().is_err());
    }

    #[test]
    fn custom_provider_is_schema_valid_without_core_changes() {
        let mut config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.regions[0].action.provider = "vendor.product.do-something".into();
        config.regions[0]
            .action
            .parameters
            .insert("mode".into(), Value::String("safe".into()));
        config.validate().unwrap();
    }

    #[test]
    fn builtin_provider_parameters_are_strict() {
        let mut config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.regions[0].action.provider = "windows.recycle".into();
        config.regions[0]
            .action
            .parameters
            .insert("unexpected".into(), Value::Bool(true));
        assert!(config.validate().is_err());
    }

    #[test]
    fn action_payload_and_queue_memory_are_jointly_bounded() {
        let mut config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.reliability.max_drop_path_bytes = 8 * 1024 * 1024;
        config.reliability.action_queue_memory_bytes = 4 * 1024 * 1024;
        assert!(config.validate().is_err());
    }

    #[test]
    fn invisible_regions_cannot_intercept_input() {
        let mut config: EngineConfig =
            serde_json::from_str(include_str!("../config/default.json")).unwrap();
        config.regions[0].appearance.opacity = 0;
        assert!(config.validate().is_err());
        config.regions[0].input = InputMode::PassThrough;
        config.validate().unwrap();
    }

    #[test]
    fn oversized_config_is_rejected_before_json_parsing() {
        let path = std::env::temp_dir().join(format!(
            "diy-config-limit-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::write(&path, vec![b' '; MAX_CONFIG_BYTES as usize + 1]).unwrap();
        let result = EngineConfig::load(&path);
        fs::remove_file(path).unwrap();
        assert!(result.is_err());
    }
}
