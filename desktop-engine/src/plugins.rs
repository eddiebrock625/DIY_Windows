use crate::config::RegionConfig;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use std::os::windows::io::AsRawHandle;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};

pub const PLUGIN_API_VERSION: u32 = 1;
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_PLUGINS: usize = 32;
const MAX_ANIMATIONS_PER_PLUGIN: usize = 128;
const MAX_ACTIONS_PER_PLUGIN: usize = 128;
const MAX_PLUGIN_CANDIDATES: usize = 256;
const MAX_PLUGIN_WARNINGS: usize = 128;
const MAX_PLUGIN_WARNING_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api_version: u32,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub intents: Vec<String>,
    #[serde(default)]
    pub animations: Vec<AnimationDescriptor>,
    #[serde(default)]
    pub actions: Vec<ActionDescriptor>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnimationDescriptor {
    pub id: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub entry: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActionDescriptor {
    pub id: String,
    #[serde(default)]
    pub display_name: String,
    pub executable: String,
    #[serde(default)]
    pub arguments: Vec<String>,
    #[serde(default)]
    pub run_mode: ActionRunMode,
    #[serde(default = "default_action_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_action_max_paths")]
    pub max_paths: usize,
    #[serde(default)]
    pub output_format: ActionOutputFormat,
    #[serde(default = "default_action_max_output_bytes")]
    pub max_output_bytes: usize,
    #[serde(default)]
    pub parameters: Vec<ActionParameterDescriptor>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ActionRunMode {
    #[default]
    Once,
    PerPath,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum ActionOutputFormat {
    #[default]
    #[serde(rename = "none")]
    None,
    #[serde(rename = "json-v1")]
    JsonV1,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActionParameterDescriptor {
    pub name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub default: Value,
    #[serde(default)]
    pub options: Vec<String>,
}

fn default_action_timeout_ms() -> u64 {
    10_000
}

fn default_action_max_paths() -> usize {
    64
}

fn default_action_max_output_bytes() -> usize {
    64 * 1024
}

#[derive(Clone, Debug)]
pub struct LoadedAction {
    pub plugin_directory: PathBuf,
    pub descriptor: ActionDescriptor,
    pub executable: PathBuf,
    executable_identity: ExecutableIdentity,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ExecutableIdentity {
    volume_serial_number: u32,
    file_index: u64,
    file_size: u64,
    last_write_time: u64,
}

impl ExecutableIdentity {
    fn from_path(path: &Path) -> Result<Self> {
        let link_metadata = fs::symlink_metadata(path)
            .with_context(|| format!("无法读取动作程序元数据：{}", path.display()))?;
        if link_metadata.file_type().is_symlink() {
            anyhow::bail!("动作程序不能是符号链接：{}", path.display());
        }
        let file = fs::File::open(path)
            .with_context(|| format!("无法打开动作程序身份句柄：{}", path.display()))?;
        let metadata = file
            .metadata()
            .with_context(|| format!("无法读取动作程序身份：{}", path.display()))?;
        if !metadata.is_file() {
            anyhow::bail!("动作程序不是普通文件：{}", path.display());
        }
        let mut information = BY_HANDLE_FILE_INFORMATION::default();
        unsafe {
            GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut information)
                .with_context(|| format!("无法查询动作程序文件 ID：{}", path.display()))?;
        }
        Ok(Self {
            volume_serial_number: information.dwVolumeSerialNumber,
            file_index: ((information.nFileIndexHigh as u64) << 32)
                | information.nFileIndexLow as u64,
            file_size: ((information.nFileSizeHigh as u64) << 32) | information.nFileSizeLow as u64,
            last_write_time: ((information.ftLastWriteTime.dwHighDateTime as u64) << 32)
                | information.ftLastWriteTime.dwLowDateTime as u64,
        })
    }
}

impl LoadedAction {
    pub(crate) fn from_verified_parts(
        plugin_directory: PathBuf,
        descriptor: ActionDescriptor,
        executable: PathBuf,
    ) -> Result<Self> {
        let executable_identity = ExecutableIdentity::from_path(&executable)?;
        Ok(Self {
            plugin_directory,
            descriptor,
            executable,
            executable_identity,
        })
    }

    /// 在每次创建动作进程前复核发现阶段记录的文件身份，拒绝常见的发现后替换。
    pub(crate) fn verify_executable_identity(&self) -> Result<()> {
        let canonical = self
            .executable
            .canonicalize()
            .with_context(|| format!("动作程序已不可用：{}", self.executable.display()))?;
        if canonical != self.executable || !canonical.starts_with(&self.plugin_directory) {
            anyhow::bail!("动作程序路径身份已改变：{}", self.executable.display());
        }
        let current = ExecutableIdentity::from_path(&canonical)?;
        if current != self.executable_identity {
            anyhow::bail!(
                "动作程序在插件发现后已被替换：{}",
                self.executable.display()
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct LoadedPlugin {
    pub manifest: PluginManifest,
    pub actions: Vec<LoadedAction>,
    pub trust_key: String,
}

pub fn discover(
    config_directory: &Path,
    directories: &[PathBuf],
) -> (Vec<LoadedPlugin>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut warning_bytes = 0_usize;
    let mut candidate_directories = BinaryHeap::new();
    let mut candidates_truncated = false;

    for configured in directories {
        let root = if configured.is_absolute() {
            configured.clone()
        } else {
            config_directory.join(configured)
        };
        let entries = match fs::read_dir(&root) {
            Ok(entries) => entries,
            Err(error) => {
                push_warning(
                    &mut warnings,
                    &mut warning_bytes,
                    format!("插件目录不可用 {}：{error}", root.display()),
                );
                continue;
            }
        };

        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    push_warning(
                        &mut warnings,
                        &mut warning_bytes,
                        format!("无法枚举插件目录 {}：{error}", root.display()),
                    );
                    continue;
                }
            };
            let directory = entry.path();
            let Ok(file_type) = entry.file_type() else {
                push_warning(
                    &mut warnings,
                    &mut warning_bytes,
                    format!("无法读取插件目录类型：{}", directory.display()),
                );
                continue;
            };
            if !file_type.is_dir() || file_type.is_symlink() {
                continue;
            }

            if candidate_directories
                .iter()
                .any(|candidate| candidate == &directory)
            {
                continue;
            }
            if candidate_directories.len() < MAX_PLUGIN_CANDIDATES {
                candidate_directories.push(directory);
                continue;
            }

            candidates_truncated = true;
            if candidate_directories
                .peek()
                .is_some_and(|largest| directory < *largest)
            {
                candidate_directories.pop();
                candidate_directories.push(directory);
            }
        }
    }

    if candidates_truncated {
        push_warning(
            &mut warnings,
            &mut warning_bytes,
            format!("插件候选数量达到上限 {MAX_PLUGIN_CANDIDATES}，其余项目已忽略"),
        );
    }

    let mut candidates = candidate_directories.into_sorted_vec();
    candidates.sort();
    let mut discovered = Vec::with_capacity(candidates.len());
    for directory in candidates {
        match load_one(&directory) {
            Ok(plugin) => discovered.push(plugin),
            Err(error) => push_warning(
                &mut warnings,
                &mut warning_bytes,
                format!("插件 {} 无法加载：{error:#}", directory.display()),
            ),
        }
    }

    let mut plugin_id_counts = HashMap::new();
    for plugin in &discovered {
        *plugin_id_counts
            .entry(plugin.manifest.id.clone())
            .or_insert(0_usize) += 1;
    }

    let mut loaded = Vec::new();
    let mut warned_duplicate_ids = HashSet::new();
    let mut action_ids = HashSet::new();
    let mut plugins_truncated = false;
    for plugin in discovered {
        if plugin_id_counts
            .get(plugin.manifest.id.as_str())
            .is_some_and(|count| *count > 1)
        {
            if warned_duplicate_ids.insert(plugin.manifest.id.clone()) {
                push_warning(
                    &mut warnings,
                    &mut warning_bytes,
                    format!(
                        "插件 id 重复，所有同 id 插件均已隔离：{}",
                        plugin.manifest.id
                    ),
                );
            }
            continue;
        }

        let duplicate_action = plugin
            .actions
            .iter()
            .find(|action| action_ids.contains(&action.descriptor.id))
            .map(|action| action.descriptor.id.clone());
        if let Some(action_id) = duplicate_action {
            push_warning(
                &mut warnings,
                &mut warning_bytes,
                format!("动作 id 跨插件冲突，插件已忽略：{action_id}"),
            );
            continue;
        }
        if loaded.len() >= MAX_PLUGINS {
            plugins_truncated = true;
            continue;
        }
        action_ids.extend(
            plugin
                .actions
                .iter()
                .map(|action| action.descriptor.id.clone()),
        );
        loaded.push(plugin);
    }
    if plugins_truncated {
        push_warning(
            &mut warnings,
            &mut warning_bytes,
            format!("插件数量达到上限 {MAX_PLUGINS}，其余插件已忽略"),
        );
    }

    (loaded, warnings)
}

fn push_warning(warnings: &mut Vec<String>, bytes: &mut usize, warning: String) {
    if warnings.len() >= MAX_PLUGIN_WARNINGS {
        return;
    }
    let remaining = MAX_PLUGIN_WARNING_BYTES.saturating_sub(*bytes);
    if remaining == 0 {
        return;
    }
    let warning = if warning.len() <= remaining {
        warning
    } else {
        let mut end = remaining.min(warning.len());
        while !warning.is_char_boundary(end) {
            end -= 1;
        }
        warning[..end].to_owned()
    };
    *bytes = (*bytes).saturating_add(warning.len());
    warnings.push(warning);
}

fn load_one(directory: &Path) -> Result<LoadedPlugin> {
    let path = directory.join("manifest.json");
    let file = fs::File::open(&path).with_context(|| format!("无法读取 {}", path.display()))?;
    let mut encoded = Vec::with_capacity((MAX_MANIFEST_BYTES + 1) as usize);
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut encoded)
        .with_context(|| format!("无法读取 {}", path.display()))?;
    if encoded.len() as u64 > MAX_MANIFEST_BYTES {
        anyhow::bail!("manifest 超过 {} 字节", MAX_MANIFEST_BYTES);
    }
    let raw = std::str::from_utf8(&encoded)
        .with_context(|| format!("manifest 不是有效 UTF-8：{}", path.display()))?;
    let manifest: PluginManifest = serde_json::from_str(raw)
        .with_context(|| format!("manifest JSON 无效：{}", path.display()))?;
    validate_identifier("id", &manifest.id)?;
    if manifest.name.trim().is_empty() || manifest.name.chars().count() > 128 {
        anyhow::bail!("name 必须为 1..128 个字符");
    }
    if manifest.version.is_empty() || manifest.version.len() > 64 {
        anyhow::bail!("version 必须为 1..64 个字符");
    }
    if manifest.animations.len() > MAX_ANIMATIONS_PER_PLUGIN {
        anyhow::bail!("animations 最多允许 {MAX_ANIMATIONS_PER_PLUGIN} 项");
    }
    if manifest.actions.len() > MAX_ACTIONS_PER_PLUGIN {
        anyhow::bail!("actions 最多允许 {MAX_ACTIONS_PER_PLUGIN} 项");
    }
    if manifest.capabilities.len() > 64 || manifest.intents.len() > 64 {
        anyhow::bail!("capabilities/intents 各自最多允许 64 项");
    }
    if manifest.api_version != PLUGIN_API_VERSION {
        anyhow::bail!(
            "apiVersion={}，引擎协议版本={}",
            manifest.api_version,
            PLUGIN_API_VERSION
        );
    }
    let canonical_directory = directory
        .canonicalize()
        .with_context(|| format!("无法解析插件目录：{}", directory.display()))?;
    let mut animation_ids = HashSet::new();
    for animation in &manifest.animations {
        validate_identifier("animation.id", &animation.id)?;
        if animation.display_name.chars().count() > 128 || animation.entry.len() > 1024 {
            anyhow::bail!("动画 {} 的 displayName 或 entry 过长", animation.id);
        }
        if !animation_ids.insert(animation.id.as_str()) {
            anyhow::bail!("animation.id 重复：{}", animation.id);
        }
        let entry = Path::new(&animation.entry);
        if entry.as_os_str().is_empty()
            || entry.is_absolute()
            || entry.components().any(|part| {
                matches!(
                    part,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            anyhow::bail!("动画 {} 的 entry 必须位于插件目录内", animation.id);
        }
        let canonical_entry = directory
            .join(entry)
            .canonicalize()
            .with_context(|| format!("动画资源不存在：{}", entry.display()))?;
        if !canonical_entry.starts_with(&canonical_directory) || !canonical_entry.is_file() {
            anyhow::bail!("动画 {} 的 entry 逃逸插件目录或不是文件", animation.id);
        }
    }
    let mut action_ids = HashSet::new();
    let mut loaded_actions = Vec::with_capacity(manifest.actions.len());
    for action in &manifest.actions {
        validate_identifier("action.id", &action.id)?;
        if !action
            .id
            .strip_prefix(&manifest.id)
            .is_some_and(|suffix| suffix.starts_with('.') && suffix.len() > 1)
        {
            anyhow::bail!(
                "action.id 必须位于插件命名空间 {}.*：{}",
                manifest.id,
                action.id
            );
        }
        if !action_ids.insert(action.id.as_str()) {
            anyhow::bail!("action.id 重复：{}", action.id);
        }
        if action.display_name.chars().count() > 128 {
            anyhow::bail!("动作 {} 的 displayName 过长", action.id);
        }
        if !(100..=60_000).contains(&action.timeout_ms) {
            anyhow::bail!("动作 {} 的 timeoutMs 必须位于 100..60000", action.id);
        }
        if !(1..=512).contains(&action.max_paths) {
            anyhow::bail!("动作 {} 的 maxPaths 必须位于 1..512", action.id);
        }
        if !(1_024..=1024 * 1024).contains(&action.max_output_bytes) {
            anyhow::bail!(
                "动作 {} 的 maxOutputBytes 必须位于 1024..1048576",
                action.id
            );
        }
        if action.output_format == ActionOutputFormat::JsonV1
            && action.run_mode == ActionRunMode::PerPath
        {
            anyhow::bail!("动作 {} 的 json-v1 输出仅支持 once 运行模式", action.id);
        }
        if action.arguments.len() > 64
            || action
                .arguments
                .iter()
                .any(|argument| argument.len() > 2048)
        {
            anyhow::bail!("动作 {} 的参数数量或长度超限", action.id);
        }
        let executable = Path::new(&action.executable);
        if executable.as_os_str().is_empty()
            || executable.is_absolute()
            || executable.components().any(|part| {
                matches!(
                    part,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            anyhow::bail!("动作 {} 的 executable 必须位于插件目录内", action.id);
        }
        let canonical_executable = directory
            .join(executable)
            .canonicalize()
            .with_context(|| format!("动作程序不存在：{}", executable.display()))?;
        if !canonical_executable.starts_with(&canonical_directory)
            || !canonical_executable.is_file()
        {
            anyhow::bail!("动作 {} 的 executable 逃逸插件目录或不是文件", action.id);
        }
        let mut parameter_names = HashSet::new();
        if action.parameters.len() > 64 {
            anyhow::bail!("动作 {} 的 parameters 最多允许 64 项", action.id);
        }
        for parameter in &action.parameters {
            validate_identifier("action.parameters.name", &parameter.name)?;
            if !parameter_names.insert(parameter.name.as_str()) {
                anyhow::bail!("动作 {} 的参数名重复：{}", action.id, parameter.name);
            }
            if parameter.display_name.chars().count() > 128
                || parameter.options.len() > 128
                || parameter.options.iter().any(|option| option.len() > 512)
            {
                anyhow::bail!("动作 {} 的参数描述超限", action.id);
            }
            let mut options = HashSet::new();
            for option in &parameter.options {
                if !options.insert(option.as_str()) {
                    anyhow::bail!(
                        "动作 {} 的参数 {} 包含重复 options：{}",
                        action.id,
                        parameter.name,
                        option
                    );
                }
            }
            if !parameter.options.is_empty() && !parameter.default.is_null() {
                let default = parameter.default.as_str().ok_or_else(|| {
                    anyhow::anyhow!(
                        "动作 {} 的枚举参数 {} 默认值必须是字符串",
                        action.id,
                        parameter.name
                    )
                })?;
                if !options.contains(default) {
                    anyhow::bail!(
                        "动作 {} 的枚举参数 {} 默认值不在 options 中",
                        action.id,
                        parameter.name
                    );
                }
            }
        }
        for argument in &action.arguments {
            validate_argument_template(&action.id, argument, &parameter_names)?;
        }
        loaded_actions.push(LoadedAction::from_verified_parts(
            canonical_directory.clone(),
            action.clone(),
            canonical_executable,
        )?);
    }
    for capability in manifest.capabilities.iter().chain(manifest.intents.iter()) {
        validate_identifier("capability/intent", capability)?;
    }
    let trust_key = package_trust_key(&manifest.id, &encoded, &loaded_actions)?;
    Ok(LoadedPlugin {
        manifest,
        actions: loaded_actions,
        trust_key,
    })
}

fn package_trust_key(
    plugin_id: &str,
    manifest_bytes: &[u8],
    actions: &[LoadedAction],
) -> Result<String> {
    let mut digest = Sha256::new();
    digest.update(b"DIYWindows.PluginPackage.v1\0");
    digest.update((manifest_bytes.len() as u64).to_le_bytes());
    digest.update(manifest_bytes);
    for action in actions {
        digest.update((action.descriptor.id.len() as u64).to_le_bytes());
        digest.update(action.descriptor.id.as_bytes());
        let mut executable = fs::File::open(&action.executable)
            .with_context(|| format!("无法读取动作程序摘要：{}", action.executable.display()))?;
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let count = executable.read(&mut buffer).with_context(|| {
                format!("无法计算动作程序摘要：{}", action.executable.display())
            })?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
        }
    }
    Ok(format!("{plugin_id}@sha256:{:x}", digest.finalize()))
}

fn validate_argument_template(
    action_id: &str,
    argument: &str,
    parameter_names: &HashSet<&str>,
) -> Result<()> {
    if matches!(
        argument,
        "${input.path}" | "${input.pathCount}" | "${region.id}"
    ) {
        return Ok(());
    }
    if let Some(name) = argument
        .strip_prefix("${parameter.")
        .and_then(|value| value.strip_suffix('}'))
    {
        if !name.is_empty() && parameter_names.contains(name) {
            return Ok(());
        }
        anyhow::bail!("动作 {action_id} 的参数模板引用了未声明参数：{argument}");
    }
    if argument.contains("${") {
        anyhow::bail!("动作 {action_id} 包含不支持的参数模板：{argument}");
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
        anyhow::bail!("{name} 格式无效：{value}");
    }
    Ok(())
}

pub fn describe_for_event(
    plugins: &[LoadedPlugin],
    trusted_plugin_ids: &[String],
    warnings: &[String],
) -> Value {
    json!({
        "loaded": plugins.iter().map(|plugin| json!({
            "id": plugin.manifest.id,
            "name": plugin.manifest.name,
            "version": plugin.manifest.version,
            "trusted": is_plugin_trusted(plugin, trusted_plugin_ids),
            "trustKey": plugin.trust_key,
            "animations": plugin.manifest.animations,
            "actions": plugin.manifest.actions,
        })).collect::<Vec<_>>(),
        "warnings": warnings,
    })
}

pub fn binding_warnings(
    regions: &[RegionConfig],
    plugins: &[LoadedPlugin],
    trusted_plugin_ids: &[String],
) -> Vec<String> {
    let available: HashSet<&str> = plugins
        .iter()
        .flat_map(|plugin| {
            plugin
                .manifest
                .animations
                .iter()
                .map(|animation| animation.id.as_str())
        })
        .collect();
    let trusted_actions = trusted_actions(plugins, trusted_plugin_ids);
    let mut warnings: Vec<String> = regions
        .iter()
        .flat_map(|region| {
            region
                .animation_bindings
                .values()
                .filter(|animation| !available.contains(animation.as_str()))
                .map(|animation| {
                    format!(
                        "区域 {} 引用了未加载的 animationId：{}",
                        region.id, animation
                    )
                })
        })
        .collect();
    for region in regions {
        let provider = region.action.provider.as_str();
        if !is_builtin_provider(provider) && !trusted_actions.contains_key(provider) {
            warnings.push(format!(
                "区域 {} 引用了未加载或未信任的动作提供器：{}",
                region.id, provider
            ));
        }
    }
    for plugin in plugins {
        if trusted_plugin_ids
            .iter()
            .any(|entry| entry == &plugin.manifest.id)
        {
            warnings.push(format!(
                "插件 {} 使用兼容 ID 信任，建议改为摘要固定项 {}",
                plugin.manifest.id, plugin.trust_key
            ));
        }
    }
    warnings
}

pub fn trusted_actions(
    plugins: &[LoadedPlugin],
    trusted_plugin_ids: &[String],
) -> HashMap<String, LoadedAction> {
    plugins
        .iter()
        .filter(|plugin| is_plugin_trusted(plugin, trusted_plugin_ids))
        .flat_map(|plugin| plugin.actions.iter().cloned())
        .map(|action| (action.descriptor.id.clone(), action))
        .collect()
}

fn is_plugin_trusted(plugin: &LoadedPlugin, trusted_plugin_ids: &[String]) -> bool {
    trusted_plugin_ids
        .iter()
        .any(|entry| entry == &plugin.manifest.id || entry == &plugin.trust_key)
}

pub fn is_builtin_provider(provider: &str) -> bool {
    matches!(
        provider,
        "engine.emit"
            | "windows.recycle"
            | "windows.openUri"
            | "windows.openShell"
            | "windows.openPath"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_DIRECTORY_SEQUENCE: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(0);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(label: &str) -> Self {
            let sequence =
                TEST_DIRECTORY_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "diy-plugin-test-{label}-{}-{nanos}-{sequence}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn basic_manifest(id: &str) -> Value {
        json!({
            "id": id,
            "name": id,
            "version": "1.0.0",
            "apiVersion": PLUGIN_API_VERSION,
            "capabilities": [],
            "intents": [],
            "animations": [],
            "actions": []
        })
    }

    fn action_manifest(id: &str, arguments: Vec<&str>, parameters: Vec<Value>) -> Value {
        json!({
            "id": id,
            "name": id,
            "version": "1.0.0",
            "apiVersion": PLUGIN_API_VERSION,
            "capabilities": [],
            "intents": [],
            "animations": [],
            "actions": [{
                "id": format!("{id}.run"),
                "displayName": "Run",
                "executable": "Action.exe",
                "arguments": arguments,
                "runMode": "once",
                "timeoutMs": 1000,
                "maxPaths": 4,
                "parameters": parameters
            }]
        })
    }

    fn write_plugin(root: &Path, directory_name: &str, manifest: Value) -> PathBuf {
        let directory = root.join(directory_name);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("Action.exe"), b"test executable").unwrap();
        fs::write(
            directory.join("manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        directory
    }

    #[test]
    fn bundled_folder_color_registers_two_trusted_actions() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (plugins, warnings) = discover(root, &[PathBuf::from("plugins")]);
        assert!(warnings.is_empty(), "{warnings:?}");
        let actions = trusted_actions(&plugins, &["diywindows.folder-color".into()]);
        assert!(actions.contains_key("diywindows.folder-color.apply"));
        assert!(actions.contains_key("diywindows.folder-color.restore"));
    }

    #[test]
    fn untrusted_plugin_actions_are_not_executable() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (plugins, _) = discover(root, &[PathBuf::from("plugins")]);
        assert!(trusted_actions(&plugins, &[]).is_empty());
    }

    #[test]
    fn package_digest_can_pin_plugin_trust() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (plugins, warnings) = discover(root, &[PathBuf::from("plugins")]);
        assert!(warnings.is_empty(), "{warnings:?}");
        let plugin = plugins
            .iter()
            .find(|plugin| plugin.manifest.id == "diywindows.folder-color")
            .unwrap();
        assert!(plugin
            .trust_key
            .starts_with("diywindows.folder-color@sha256:"));
        assert_eq!(
            plugin.trust_key.len(),
            "diywindows.folder-color@sha256:".len() + 64
        );
        assert_eq!(
            trusted_actions(&plugins, std::slice::from_ref(&plugin.trust_key)).len(),
            2
        );
        assert!(trusted_actions(
            &plugins,
            &[format!("diywindows.folder-color@sha256:{}", "0".repeat(64))]
        )
        .is_empty());
    }

    #[test]
    fn executable_replacement_after_discovery_is_rejected() {
        let directory = TestDirectory::new("executable-identity");
        let plugin_directory = write_plugin(
            directory.path(),
            "plugin",
            action_manifest("vendor.identity", vec![], vec![]),
        );
        let plugin = load_one(&plugin_directory).unwrap();
        let action = &plugin.actions[0];
        action.verify_executable_identity().unwrap();

        fs::write(&action.executable, b"replacement executable payload").unwrap();
        let error = action.verify_executable_identity().unwrap_err();
        assert!(format!("{error:#}").contains("已被替换"));
    }

    #[test]
    fn manifest_read_is_strictly_bounded_and_requires_utf8() {
        let directory = TestDirectory::new("manifest-bounds");
        let oversized = directory.path().join("oversized");
        fs::create_dir_all(&oversized).unwrap();
        fs::write(
            oversized.join("manifest.json"),
            vec![b' '; MAX_MANIFEST_BYTES as usize + 1],
        )
        .unwrap();
        let error = load_one(&oversized).unwrap_err();
        assert!(format!("{error:#}").contains("manifest 超过"));

        let invalid_utf8 = directory.path().join("invalid-utf8");
        fs::create_dir_all(&invalid_utf8).unwrap();
        fs::write(invalid_utf8.join("manifest.json"), [0xff]).unwrap();
        let error = load_one(&invalid_utf8).unwrap_err();
        assert!(format!("{error:#}").contains("UTF-8"));
    }

    #[test]
    fn duplicate_plugin_ids_are_all_rejected() {
        let directory = TestDirectory::new("duplicate-ids");
        write_plugin(
            directory.path(),
            "z-copy",
            basic_manifest("vendor.duplicate"),
        );
        write_plugin(
            directory.path(),
            "a-copy",
            basic_manifest("vendor.duplicate"),
        );
        write_plugin(
            directory.path(),
            "middle-unique",
            basic_manifest("vendor.unique"),
        );

        let (plugins, warnings) = discover(Path::new("."), &[directory.path().to_path_buf()]);
        assert_eq!(plugins.len(), 1, "{warnings:?}");
        assert_eq!(plugins[0].manifest.id, "vendor.unique");
        assert_eq!(
            warnings
                .iter()
                .filter(|warning| warning.contains("vendor.duplicate"))
                .count(),
            1
        );
    }

    #[test]
    fn plugin_candidates_load_in_stable_path_order() {
        let directory = TestDirectory::new("stable-order");
        write_plugin(directory.path(), "z-plugin", basic_manifest("vendor.z"));
        write_plugin(directory.path(), "a-plugin", basic_manifest("vendor.a"));
        write_plugin(directory.path(), "m-plugin", basic_manifest("vendor.m"));

        let (plugins, warnings) = discover(Path::new("."), &[directory.path().to_path_buf()]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            plugins
                .iter()
                .map(|plugin| plugin.manifest.id.as_str())
                .collect::<Vec<_>>(),
            vec!["vendor.a", "vendor.m", "vendor.z"]
        );
    }

    #[test]
    fn invalid_argument_templates_are_rejected() {
        let directory = TestDirectory::new("argument-templates");
        let cases = [
            (
                "embedded",
                vec!["prefix-${input.path}"],
                vec![json!({"name":"mode"})],
            ),
            (
                "unknown-input",
                vec!["${input.paths}"],
                vec![json!({"name":"mode"})],
            ),
            (
                "undeclared-parameter",
                vec!["${parameter.missing}"],
                vec![json!({"name":"mode"})],
            ),
        ];
        for (index, (name, arguments, parameters)) in cases.into_iter().enumerate() {
            let id = format!("vendor.template{index}");
            let plugin = write_plugin(
                directory.path(),
                name,
                action_manifest(&id, arguments, parameters),
            );
            assert!(load_one(&plugin).is_err(), "模板 {name} 应被拒绝");
        }

        let valid = write_plugin(
            directory.path(),
            "valid",
            action_manifest(
                "vendor.valid-template",
                vec![
                    "literal",
                    "${input.path}",
                    "${input.pathCount}",
                    "${region.id}",
                    "${parameter.mode}",
                ],
                vec![json!({"name":"mode","default":"safe","options":["safe","fast"]})],
            ),
        );
        load_one(&valid).unwrap();
    }

    #[test]
    fn invalid_enum_options_and_defaults_are_rejected() {
        let directory = TestDirectory::new("enum-validation");
        let parameters = [
            json!({"name":"mode","default":"safe","options":["safe","safe"]}),
            json!({"name":"mode","default":"missing","options":["safe","fast"]}),
            json!({"name":"mode","default":1,"options":["safe","fast"]}),
        ];
        for (index, parameter) in parameters.into_iter().enumerate() {
            let id = format!("vendor.enum{index}");
            let plugin = write_plugin(
                directory.path(),
                &format!("case-{index}"),
                action_manifest(&id, vec!["${parameter.mode}"], vec![parameter]),
            );
            assert!(load_one(&plugin).is_err(), "枚举用例 {index} 应被拒绝");
        }
    }

    #[test]
    fn structured_output_is_opt_in_bounded_and_once_only() {
        let directory = TestDirectory::new("structured-output");
        let mut valid = action_manifest("vendor.output", vec![], vec![]);
        valid["actions"][0]["outputFormat"] = json!("json-v1");
        valid["actions"][0]["maxOutputBytes"] = json!(4096);
        let valid_directory = write_plugin(directory.path(), "valid", valid);
        let plugin = load_one(&valid_directory).unwrap();
        assert_eq!(
            plugin.actions[0].descriptor.output_format,
            ActionOutputFormat::JsonV1
        );

        let mut per_path = action_manifest("vendor.output-per-path", vec![], vec![]);
        per_path["actions"][0]["outputFormat"] = json!("json-v1");
        per_path["actions"][0]["runMode"] = json!("perPath");
        let per_path_directory = write_plugin(directory.path(), "per-path", per_path);
        assert!(load_one(&per_path_directory).is_err());

        let mut oversized = action_manifest("vendor.output-large", vec![], vec![]);
        oversized["actions"][0]["outputFormat"] = json!("json-v1");
        oversized["actions"][0]["maxOutputBytes"] = json!(1_048_577);
        let oversized_directory = write_plugin(directory.path(), "oversized", oversized);
        assert!(load_one(&oversized_directory).is_err());
    }
}
