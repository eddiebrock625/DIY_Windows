mod actions;
mod config;
mod diagnostics;
mod events;
mod physics;
mod platform;
mod plugins;
mod resources;
mod studio;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, TryLockError};

const CRASH_LOG_NAME: &str = "crash.log";
const CRASH_LOG_MAX_BYTES: u64 = 1024 * 1024;
const CRASH_LOG_GENERATIONS: usize = 3;
static CRASH_LOG_LOCK: Mutex<()> = Mutex::new(());

fn main() {
    install_panic_hook();
    match std::panic::catch_unwind(platform::entry) {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            eprintln!("DIY Desktop Engine 启动失败：{error:#}");
            std::process::exit(1);
        }
        Err(_) => {
            eprintln!("DIY Desktop Engine 遇到内部错误，已写入崩溃标记。");
            std::process::exit(70);
        }
    }
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(move |information| {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let (line, column) = information
            .location()
            .map(|location| (location.line(), location.column()))
            .unwrap_or((0, 0));
        let marker = format_crash_marker(timestamp, env!("CARGO_PKG_VERSION"), line, column);
        write_crash_marker(&crash_log_directory(), marker.as_bytes());
        eprintln!("DIY Desktop Engine 遇到内部错误；诊断标记不包含错误内容或用户路径。");
    }));
}

fn crash_log_directory() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("DIYWindows")
        .join("DesktopEngine")
        .join("logs")
}

fn format_crash_marker(timestamp_unix_ms: u128, version: &str, line: u32, column: u32) -> String {
    format!(
        "timestampUnixMs={timestamp_unix_ms} version={version} sourceLine={line} sourceColumn={column}\n"
    )
}

fn crash_log_path(directory: &Path, generation: usize) -> PathBuf {
    if generation == 0 {
        directory.join(CRASH_LOG_NAME)
    } else {
        directory.join(format!("{CRASH_LOG_NAME}.{generation}"))
    }
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn rotate_crash_logs(directory: &Path, generations: usize, max_bytes: u64) -> io::Result<()> {
    if generations == 0 {
        return remove_if_present(&crash_log_path(directory, 0));
    }
    remove_if_present(&crash_log_path(directory, generations))?;
    for generation in (0..generations).rev() {
        let source = crash_log_path(directory, generation);
        let destination = crash_log_path(directory, generation + 1);
        match std::fs::metadata(&source) {
            Ok(metadata) if metadata.is_file() && metadata.len() <= max_bytes => {
                std::fs::rename(source, destination)?;
            }
            Ok(_) => remove_if_present(&source)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn append_bounded_crash_marker(
    directory: &Path,
    marker: &[u8],
    max_bytes: u64,
    generations: usize,
) -> io::Result<()> {
    if marker.len() as u64 > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "crash marker exceeds generation limit",
        ));
    }
    std::fs::create_dir_all(directory)?;
    let current = crash_log_path(directory, 0);
    let current_bytes = match std::fs::metadata(&current) {
        Ok(metadata) if metadata.is_file() => metadata.len(),
        Ok(_) => max_bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error),
    };
    if current_bytes
        .checked_add(marker.len() as u64)
        .is_none_or(|next| next > max_bytes)
        && rotate_crash_logs(directory, generations, max_bytes).is_err()
    {
        // Rotation can fail when antivirus or another process temporarily holds a file.
        // Truncating only the current generation keeps storage bounded without panicking.
        let mut fallback = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&current)?;
        fallback.write_all(marker)?;
        return fallback.flush();
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(current)?;
    file.write_all(marker)?;
    file.flush()
}

fn write_crash_marker(directory: &Path, marker: &[u8]) {
    let _guard = match CRASH_LOG_LOCK.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return,
    };
    let _ = append_bounded_crash_marker(
        directory,
        marker,
        CRASH_LOG_MAX_BYTES,
        CRASH_LOG_GENERATIONS,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(name: &str) -> Self {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "diy-desktop-engine-{name}-{}-{unique}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn crash_log_marker_excludes_payload_and_paths_by_construction() {
        let marker = format_crash_marker(123, "0.7.0", 42, 7);
        assert_eq!(
            marker,
            "timestampUnixMs=123 version=0.7.0 sourceLine=42 sourceColumn=7\n"
        );
        for forbidden in ["panic", "payload", "C:\\Users", "src/main.rs"] {
            assert!(!marker.contains(forbidden));
        }
    }

    #[test]
    fn crash_log_rotates_current_and_three_generations() {
        let directory = TestDirectory::new("crash-rotation");
        let max_bytes = 12;
        for marker in [
            b"first-line\n",
            b"secondline\n",
            b"third-line\n",
            b"fourthline\n",
        ] {
            append_bounded_crash_marker(&directory.0, marker, max_bytes, 3).unwrap();
        }
        assert_eq!(
            std::fs::read(crash_log_path(&directory.0, 0)).unwrap(),
            b"fourthline\n"
        );
        assert_eq!(
            std::fs::read(crash_log_path(&directory.0, 1)).unwrap(),
            b"third-line\n"
        );
        assert_eq!(
            std::fs::read(crash_log_path(&directory.0, 2)).unwrap(),
            b"secondline\n"
        );
        assert_eq!(
            std::fs::read(crash_log_path(&directory.0, 3)).unwrap(),
            b"first-line\n"
        );
        assert!(!crash_log_path(&directory.0, 4).exists());
    }

    #[test]
    fn crash_log_discards_oversized_existing_generation_during_rotation() {
        let directory = TestDirectory::new("oversized-crash-log");
        std::fs::write(crash_log_path(&directory.0, 0), vec![b'x'; 20]).unwrap();
        append_bounded_crash_marker(&directory.0, b"safe\n", 8, 3).unwrap();
        assert_eq!(
            std::fs::read(crash_log_path(&directory.0, 0)).unwrap(),
            b"safe\n"
        );
        assert!(!crash_log_path(&directory.0, 1).exists());
    }

    #[test]
    fn crash_log_rejects_marker_larger_than_generation_without_writing() {
        let directory = TestDirectory::new("invalid-crash-marker");
        let error = append_bounded_crash_marker(&directory.0, b"too long", 4, 3).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(!crash_log_path(&directory.0, 0).exists());
    }
}
