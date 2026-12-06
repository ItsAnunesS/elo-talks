//! Bounded files with current-user ACLs, reparse-point rejection and atomic replacement.
use anyhow::{ensure, Result};
use serde::{de::DeserializeOwned, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::*;
const MAX_STATE_BYTES: u64 = 1024 * 1024;
pub fn private_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_dir() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "Application directory must not be a reparse point"
    );
    crate::windows::security::protect(path)
}
pub fn regular(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "State must be a regular file"
    );
    Ok(file)
}
pub fn read<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let file = regular(path)?;
    let mut bytes = zeroize::Zeroizing::new(Vec::new());
    file.take(MAX_STATE_BYTES).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() < MAX_STATE_BYTES as usize,
        "File exceeds the size limit"
    );
    Ok(serde_json::from_slice(&bytes)?)
}
pub fn replace(from: &Path, to: &Path, overwrite: bool) -> Result<()> {
    let from = crate::windows::security::file_path(from)?;
    let to = crate::windows::security::file_path(to)?;
    let flags = MOVEFILE_WRITE_THROUGH
        | if overwrite {
            MOVEFILE_REPLACE_EXISTING
        } else {
            0
        };
    ensure!(
        unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) } != 0,
        "Could not atomically publish local state"
    );
    Ok(())
}
pub fn write<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes = zeroize::Zeroizing::new(serde_json::to_vec(value)?);
    ensure!(
        bytes.len() < MAX_STATE_BYTES as usize,
        "File exceeds the size limit"
    );
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        crate::windows::security::protect(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        replace(&temporary, path, true)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_state_and_atomic_replacement_support_long_backup_paths() {
        let root = tempfile::tempdir().unwrap();
        let directory = root
            .path()
            .join("synthetic-profile-directory".repeat(5))
            .join("synthetic-backup-staging".repeat(5));
        assert!(directory.as_os_str().len() > 260);
        private_dir(&directory).unwrap();
        let state = directory.join("state.json");
        write(&state, &"first synthetic value").unwrap();
        write(&state, &"replacement synthetic value").unwrap();
        assert_eq!(
            read::<String>(&state).unwrap(),
            "replacement synthetic value"
        );
    }
    #[test]
    fn replacement_is_atomic_and_oversized_writes_preserve_state() {
        let root = tempfile::tempdir().unwrap();
        private_dir(root.path()).unwrap();
        let path = root.path().join("state.json");
        write(&path, &"first").unwrap();
        write(&path, &"second").unwrap();
        assert_eq!(read::<String>(&path).unwrap(), "second");
        assert!(write(&path, &"x".repeat(MAX_STATE_BYTES as usize)).is_err());
        assert_eq!(read::<String>(&path).unwrap(), "second");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }
    #[test]
    fn rejects_directories_and_oversized_files() {
        let root = tempfile::tempdir().unwrap();
        assert!(read::<String>(root.path()).is_err());
        let path = root.path().join("huge");
        File::create(&path)
            .unwrap()
            .set_len(MAX_STATE_BYTES * 4)
            .unwrap();
        assert!(read::<String>(&path).is_err());
    }
}
