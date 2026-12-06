//! Close only the child and descendants owned by this controller.
use anyhow::Result;
use std::{
    process::Child,
    time::{Duration, Instant},
};
pub fn stop(child: &mut Child, grace: Duration) -> Result<bool> {
    let pid = child.id();
    if child.try_wait()?.is_none() {
        if let Err(error) = crate::windows::platform::request_stop(pid) {
            // Retain the job and process for recovery; do not report the vault locked.
            if child.try_wait()?.is_none() {
                return Err(error);
            }
        }
    }
    let deadline = Instant::now() + grace;
    while child.try_wait()?.is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let graceful = child.try_wait()?.is_some();
    crate::windows::platform::finish_job(pid);
    if !graceful {
        let _ = child.kill();
    }
    child.wait()?;
    Ok(graceful)
}
