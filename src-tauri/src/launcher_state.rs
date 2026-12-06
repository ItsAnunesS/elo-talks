//! Shared startup update and closure state; native widgets are platform-specific.
use serde_json::Value;
pub(crate) struct Display {
    pub(crate) title: &'static str,
    pub(crate) text: String,
    pub(crate) attention: bool,
    pub(crate) installing: bool,
    pub(crate) recovery: bool,
    pub(crate) retry: bool,
    pub(crate) fraction: Option<f64>,
}
pub(crate) fn display(status: &Value) -> Display {
    let phase = status["phase"].as_str().unwrap_or("error");
    let text = match phase {
        "checking" => "Checking for updates…",
        "downloading"
            if status["progress"]["step"] == "verifying-download"
                || status["progress"]["step"] == "verifying-release" =>
        {
            "Verifying the update signature…"
        }
        "downloading" => "Downloading the update…",
        "ready" => "Update verified. Preparing installation…",
        "installing" => "Installing the verified update. Please wait…",
        "installed" => "Starting the updated Elo Talks…",
        "error" => status["error"]
            .as_str()
            .unwrap_or("Could not check for updates. Check your connection and try again."),
        "unsupported" => "Open the installed Elo Talks AppImage to check for required updates.",
        _ => "Preparing Elo Talks…",
    };
    let downloaded = status["progress"]["downloaded"].as_f64();
    let total = status["progress"]["total"]
        .as_f64()
        .filter(|total| *total > 0.0);
    let title = match phase {
        "checking" => "Getting things ready",
        "downloading" => "An update is on its way",
        "ready" => "Ready to install",
        "installing" => "Installing your update",
        "installed" => "You’re ready to go",
        "error" => "Update required",
        "unsupported" => "AppImage required",
        _ => "Welcome back",
    };
    let text = if phase == "error" && status["canCheck"] == false {
        match status["retryInSeconds"].as_u64().filter(|wait| *wait > 0) {
            Some(wait) => format!(
                "{text}\n\nYou can try again in {}m {:02}s.",
                wait / 60,
                wait % 60
            ),
            None => text.into(),
        }
    } else {
        text.into()
    };
    Display {
        title,
        text,
        attention: matches!(phase, "error" | "unsupported"),
        installing: matches!(phase, "installing" | "installed"),
        recovery: false,
        retry: phase == "error" && status["canCheck"] != false,
        fraction: downloaded
            .zip(total)
            .map(|(done, total)| (done / total).clamp(0.0, 1.0)),
    }
}
pub(crate) fn can_continue(phase: &str) -> bool {
    phase == "current"
}

use crate::ipc::{rpc, Request};
use anyhow::Result;
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};
fn request(runtime: &Path, operation: &str) -> Result<Value> {
    rpc(
        runtime,
        Request {
            op: operation.into(),
            data: json!({}),
        },
    )
}
#[derive(Clone, Copy)]
pub(crate) enum Action {
    Recover,
    Retry,
    Quit,
}

pub(crate) fn worker(
    runtime: PathBuf,
    input: mpsc::Receiver<Action>,
    output: mpsc::Sender<Display>,
) {
    std::thread::spawn(move || {
        let mut attempted = false;
        let mut operation_failed = false;
        loop {
            let result = (|| -> Result<bool> {
                if let Ok(action) = input.try_recv() {
                    match action {
                        Action::Recover => {
                            request(&runtime, "launcher.recover")?;
                            return Ok(true);
                        }
                        Action::Quit => {
                            request(&runtime, "quit")?;
                            return Ok(true);
                        }
                        Action::Retry => {
                            operation_failed = false;
                            request(&runtime, "update.check")?;
                            attempted = true;
                        }
                    }
                }
                let vault = request(&runtime, "status")?;
                if vault["error"].is_string() {
                    let _ = output.send(Display { title: "Finish locking your vault", attention: true, text: "The vault needs closure recovery. Close any process still using the vault, then retry closure. Updates remain required before opening Elo Talks.".into(), installing: false, recovery: true, retry: false, fraction: None });
                    return Ok(false);
                }
                let status = request(&runtime, "update.status")?;
                let phase = status["phase"].as_str().unwrap_or("error");
                if operation_failed {
                    let _ = output.send(display(&json!({
                        "phase": "error", "canCheck": status["canCheck"]
                    })));
                    return Ok(false);
                }
                let _ = output.send(display(&status));
                if !attempted && phase == "idle" {
                    attempted = true;
                    request(&runtime, "update.check")?;
                } else if can_continue(phase) {
                    request(&runtime, "launcher.continue")?;
                    return Ok(true);
                } else if phase == "available" {
                    request(&runtime, "update.prepare")?;
                } else if phase == "ready" {
                    request(&runtime, "update.install")?;
                    return Ok(true); // Controller replaces this launcher after vault closure.
                }
                Ok(false)
            })();
            match result {
                Ok(true) => break,
                Err(_) => {
                    operation_failed = true;
                    let _ = output.send(display(&json!({"phase":"error", "canCheck": false})));
                }
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}
