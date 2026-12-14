use anyhow::{anyhow, Context, Result};
use serde_json::json;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const FILE_ATTRIBUTE_REPARSE_POINT_VALUE: u32 = 0x0000_0400;
const MAX_EVENT_GENERATIONS: usize = 20;
const MAX_CRASH_GENERATIONS: usize = 3;

pub(crate) fn run(args: &[String], engine_running: bool) -> Result<()> {
    match args.get(1).map(String::as_str) {
        Some("export") => {
            let output = named_argument(args, "--output")
                .ok_or_else(|| anyhow!("diagnostics export 需要 --output <新目录>"))?;
            let exported = export_from(&log_directory(), Path::new(output), engine_running)?;
            println!("诊断已导出：{}", exported.display());
            Ok(())
        }
        Some("delete") => {
            if engine_running {
                anyhow::bail!("删除诊断前必须先停止桌面引擎");
            }
            let deleted = delete_from(&log_directory())?;
            println!("已删除 {deleted} 个诊断文件");
            Ok(())
        }
        _ => Err(anyhow!(
            "用法：diagnostics export --output <新目录> | diagnostics delete"
        )),
    }
}

fn named_argument<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().enumerate().skip(2).find_map(|(index, value)| {
        (value == name)
            .then(|| args.get(index + 1).map(String::as_str))
            .flatten()
            .or_else(|| value.strip_prefix(&format!("{name}=")))
    })
}

fn log_directory() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("DIYWindows")
        .join("DesktopEngine")
        .join("logs")
}

fn diagnostic_names() -> Vec<String> {
    let mut names = vec!["events.jsonl".to_owned(), "crash.log".to_owned()];
    names.extend((1..=MAX_EVENT_GENERATIONS).map(|index| format!("events.jsonl.{index}")));
    names.extend((1..=MAX_CRASH_GENERATIONS).map(|index| format!("crash.log.{index}")));
    names
}

fn reject_reparse(path: &Path) -> Result<()> {
    let metadata =
        fs::symlink_metadata(path).with_context(|| format!("无法检查路径：{}", path.display()))?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT_VALUE != 0 {
        anyhow::bail!("诊断操作拒绝重解析点：{}", path.display());
    }
    Ok(())
}

fn existing_diagnostics(directory: &Path) -> Result<Vec<(String, PathBuf, u64)>> {
    if !directory.exists() {
        return Ok(Vec::new());
    }
    reject_reparse(directory)?;
    let mut files = Vec::new();
    for name in diagnostic_names() {
        let path = directory.join(&name);
        match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT_VALUE != 0
                    || !metadata.is_file()
                {
                    anyhow::bail!("诊断文件不是普通文件：{}", path.display());
                }
                files.push((name, path, metadata.len()));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("无法检查 {}", path.display()))
            }
        }
    }
    Ok(files)
}

fn export_from(directory: &Path, requested_output: &Path, engine_running: bool) -> Result<PathBuf> {
    let output = if requested_output.is_absolute() {
        requested_output.to_path_buf()
    } else {
        std::env::current_dir()?.join(requested_output)
    };
    if output.exists() {
        anyhow::bail!("导出目标必须是尚不存在的新目录：{}", output.display());
    }
    let parent = output
        .parent()
        .ok_or_else(|| anyhow!("导出目标缺少父目录"))?;
    let canonical_parent = parent
        .canonicalize()
        .with_context(|| format!("导出父目录不可用：{}", parent.display()))?;
    reject_reparse(&canonical_parent)?;
    let file_name = output
        .file_name()
        .ok_or_else(|| anyhow!("导出目标名称无效"))?;
    let output = canonical_parent.join(file_name);
    if let Ok(canonical_logs) = directory.canonicalize() {
        if output.starts_with(canonical_logs) {
            anyhow::bail!("导出目标不能位于诊断日志目录内");
        }
    }

    let files = existing_diagnostics(directory)?;
    fs::create_dir(&output).with_context(|| format!("无法创建导出目录：{}", output.display()))?;
    let result = (|| -> Result<()> {
        for (name, source, _) in &files {
            fs::copy(source, output.join(name))
                .with_context(|| format!("无法导出诊断文件：{name}"))?;
        }
        let generated_at_unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let manifest = serde_json::to_vec_pretty(&json!({
            "schemaVersion": 1,
            "generatedAtUnixMs": generated_at_unix_ms,
            "engineRunningDuringExport": engine_running,
            "files": files.iter().map(|(name, _, size)| json!({"name":name,"bytes":size})).collect::<Vec<_>>(),
            "privacy": "本包只包含本机事件日志与最小崩溃标记；不会自动上传。"
        }))?;
        fs::write(output.join("manifest.json"), manifest).context("无法写入诊断清单")?;
        Ok(())
    })();
    if let Err(error) = result {
        // Only remove the exact new directory created by this call; never recurse into user paths.
        for name in diagnostic_names()
            .into_iter()
            .chain(std::iter::once("manifest.json".to_owned()))
        {
            let _ = fs::remove_file(output.join(name));
        }
        let _ = fs::remove_dir(&output);
        return Err(error);
    }
    Ok(output)
}

fn delete_from(directory: &Path) -> Result<usize> {
    let files = existing_diagnostics(directory)?;
    let mut deleted = 0;
    for (_, path, _) in files {
        fs::remove_file(&path).with_context(|| format!("无法删除诊断文件：{}", path.display()))?;
        deleted += 1;
    }
    if directory.exists() {
        let _ = fs::remove_dir(directory);
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_directory(label: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "diy-diagnostics-{label}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn export_and_delete_touch_only_allowlisted_files() {
        let root = test_directory("lifecycle");
        let logs = root.join("logs");
        fs::create_dir(&logs).unwrap();
        fs::write(logs.join("events.jsonl"), b"event\n").unwrap();
        fs::write(logs.join("crash.log.1"), b"crash\n").unwrap();
        fs::write(logs.join("keep.txt"), b"keep").unwrap();
        let output = root.join("export");
        export_from(&logs, &output, false).unwrap();
        assert_eq!(fs::read(output.join("events.jsonl")).unwrap(), b"event\n");
        assert!(output.join("manifest.json").is_file());
        assert_eq!(delete_from(&logs).unwrap(), 2);
        assert!(logs.join("keep.txt").is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn export_refuses_existing_target() {
        let root = test_directory("existing-target");
        let logs = root.join("logs");
        let output = root.join("output");
        fs::create_dir(&logs).unwrap();
        fs::create_dir(&output).unwrap();
        assert!(export_from(&logs, &output, false).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
