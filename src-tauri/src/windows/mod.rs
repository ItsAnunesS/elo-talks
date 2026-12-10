//! Windows boundaries. Account data remains in the mounted encrypted filesystem.
pub mod platform;
pub mod security;
pub mod vault;
use anyhow::{Context, Result};
use std::path::PathBuf;
pub fn run() -> Result<()> {
    let base = PathBuf::from(
        std::env::var_os("LOCALAPPDATA").context("Windows local app data is unavailable")?,
    )
    .join(crate::app_paths::namespace(
        cfg!(debug_assertions) || tauri::is_dev(),
    ));
    crate::storage::private_dir(&base)?;
    crate::controller::run(base.join("data"), base.join("runtime"))
}
pub mod images;
pub mod ui;

pub(crate) mod prerequisites;
