#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "windows")]
pub use windows::entry;

#[cfg(target_os = "windows")]
pub(crate) use windows::{
    desktop_grid_snapshots, engine_is_running, request_engine_shutdown,
    validate_region_grid_layouts,
};
