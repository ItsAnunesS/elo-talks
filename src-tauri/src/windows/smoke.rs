//! Synthetic Windows acceptance. Never starts the default installed controller.
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    io::Read,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
fn contains_plaintext(directory: &Path, needle: &[u8]) -> Result<bool> {
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            if contains_plaintext(&entry.path(), needle)? {
                return Ok(true);
            }
        } else if entry.file_type()?.is_file() {
            let mut bytes = vec![];
            std::fs::File::open(entry.path())?
                .take(1024 * 1024)
                .read_to_end(&mut bytes)?;
            if bytes.windows(needle.len()).any(|part| part == needle) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
fn vault(base: &Path, runtime: &Path) -> Result<()> {
    let mut vault = crate::vault::Vault::new(base.to_owned(), runtime)?;
    vault.create("synthetic test password 4381")?;
    let needle = b"synthetic-private-session-4381";
    std::fs::write(vault.mount.join("session.txt"), needle)?;
    crate::workspaces::Catalog::load(&vault.mount)?.save(&vault.mount)?;
    crate::account_profiles::prepare(&vault.mount)?;
    let browser_temporary = crate::account_profiles::temporary(&vault.mount)?;
    let opened = std::fs::File::open(vault.mount.join("session.txt"))?;
    ensure!(
        vault.unmount().is_err(),
        "A busy vault was detached instead of retaining recovery state"
    );
    ensure!(
        vault.master.is_some() && vault.mounted()?,
        "A failed closure was reported as locked"
    );
    drop(opened);
    // Exercise the real CEF shell with its cache and temporary files inside the mount.
    let previous_temporary = std::env::var_os("TEMP").context("Synthetic TEMP missing")?;
    let previous_tmp = std::env::var_os("TMP").context("Synthetic TMP missing")?;
    std::env::set_var("TEMP", &browser_temporary);
    std::env::set_var("TMP", &browser_temporary);
    let shell_result = shell(&vault.mount, runtime);
    std::env::set_var("TEMP", previous_temporary);
    std::env::set_var("TMP", previous_tmp);
    shell_result?;
    crate::account_profiles::cleanup_process_links(&vault.mount)?;
    vault.unmount()?;
    ensure!(!vault.mounted()?, "Vault remained mounted");
    ensure!(
        !contains_plaintext(&base.join("cipher"), needle)?,
        "Plaintext escaped the encrypted filesystem"
    );
    vault.unlock("password", "synthetic test password 4381", "")?;
    ensure!(
        std::fs::read(vault.mount.join("session.txt"))? == needle,
        "Session did not survive a real remount"
    );
    vault.unmount()?;
    let destination = base
        .parent()
        .context("Synthetic root unavailable")?
        .join("snapshot.elobackup");
    let cancel = Arc::new(AtomicBool::new(false));
    crate::backup::export(
        base,
        &destination,
        "synthetic test password 4381",
        "synthetic backup password 4381",
        cancel.clone(),
    )?;
    let restored = base.with_extension("restored");
    crate::storage::private_dir(&restored)?;
    let prepared = crate::backup::prepare_restore(
        &restored,
        &destination,
        "synthetic backup password 4381",
        cancel,
    )?;
    crate::backup::install_restore(&restored, &prepared)?;
    let mut vault = crate::vault::Vault::new(restored, &runtime.with_extension("restored"))?;
    vault.unlock("password", "synthetic test password 4381", "")?;
    ensure!(
        std::fs::read(vault.mount.join("session.txt"))? == needle,
        "Encrypted backup did not restore the session"
    );
    vault.unmount()?;
    Ok(())
}
fn shell(profile: &Path, runtime: &Path) -> Result<()> {
    let listener = crate::platform::Listener::bind(runtime)?;
    let finished = Arc::new(AtomicBool::new(false));
    let stop = finished.clone();
    std::thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            if let Ok(mut socket) = listener.accept() {
                let request = crate::ipc::receive_frame(&mut socket)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<crate::ipc::Request>(&bytes).ok());
                if let Some(request) = request {
                    let value = match request.op.as_str() {
                        "status" => {
                            json!({"created":false,"unlocked":false,"accounts":[],"keys":[],"pin":false,"idleMinutes":0,"version":env!("CARGO_PKG_VERSION")})
                        }
                        "update.startup" | "update.status" => {
                            json!({"phase":"current","canCheck":false,"currentVersion":env!("CARGO_PKG_VERSION")})
                        }
                        "update.preferences" => json!({"intervalMinutes":5}),
                        "notification.preferences" => {
                            json!({"detail":"private","senderPhoto":false,"doNotDisturb":false,"mutedAccounts":[]})
                        }
                        "activity" => Value::Null,
                        _ => {
                            let _ = crate::ipc::send_response(
                                &mut socket,
                                &json!({"error":"Unexpected synthetic controller operation"}),
                            );
                            continue;
                        }
                    };
                    let _ = crate::ipc::send_response(&mut socket, &json!({"result":value}));
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    crate::ui::run_with_setup(runtime.to_owned(), profile.to_owned(), move |app| {
        use tauri::Manager;
        let view = app.get_webview("main").context("Shell webview missing")?;
        let handle = app.handle().clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<()> {
                let started = Instant::now();
                loop {
                    let (reply, result) = std::sync::mpsc::sync_channel(1);
                    view.eval_with_callback("({initialized:document.querySelector('#startup-screen')?.hidden === true && document.querySelector('#lock-screen')?.hidden === false && !document.querySelector('#unlock-error')?.textContent && !document.body.classList.contains('booting'),ready:document.readyState,origin:location.origin,desktop:!!window.__TAURI__,booting:document.body?.classList.contains('booting'),startupHidden:document.querySelector('#startup-screen')?.hidden,lockHidden:document.querySelector('#lock-screen')?.hidden,error:document.querySelector('#unlock-error')?.textContent?.slice(0,256)})", move |value| { let _ = reply.try_send(value); })?;
                    let value = result.recv_timeout(Duration::from_secs(3))?;
                    // CEF can reject evaluation before its first document is ready.
                    // Keep the same bounded readiness requirement for that state.
                    let state: Value = if value.is_empty() {
                        json!({"evaluation":"not ready"})
                    } else {
                        serde_json::from_str(&value)?
                    };
                    if state["initialized"] == true {
                        break;
                    }
                    ensure!(
                        started.elapsed() < Duration::from_secs(30),
                        "Synthetic shell did not initialize: {state}"
                    );
                    std::thread::sleep(Duration::from_millis(100));
                }
                ensure!(
                    sandboxed_child_present()?,
                    "CEF did not start a child with a restricted integrity token"
                );
                Ok(())
            })();
            let _ = sender.send(result);
            let exit = handle.clone();
            let _ = handle.run_on_main_thread(move || {
                for view in exit.webviews().values() {
                    let _ = view.close();
                }
                exit.exit(0);
            });
        });
        Ok(())
    })?;
    finished.store(true, Ordering::Relaxed);
    receiver.recv_timeout(Duration::from_secs(35))??;
    Ok(())
}
pub fn run() -> Result<()> {
    ensure!(
        std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true"),
        "Windows acceptance must run on a disposable CI runner"
    );
    let directory = tempfile::Builder::new()
        .prefix("elo-windows-synthetic-")
        .tempdir()?;
    let root = directory.path();
    for name in ["appdata", "local", "cache", "runtime", "data"] {
        crate::storage::private_dir(&root.join(name))?;
    }
    std::env::set_var("LOCALAPPDATA", root.join("local"));
    std::env::set_var("APPDATA", root.join("appdata"));
    std::env::set_var("TEMP", root.join("cache"));
    std::env::set_var("TMP", root.join("cache"));
    match std::env::args().nth(1).as_deref() {
        Some("vault") => vault(&root.join("data"), &root.join("runtime")),
        Some("shell") => {
            let profile = root.join("profile");
            crate::storage::private_dir(&profile)?;
            shell(&profile, &root.join("runtime"))
        }
        _ => anyhow::bail!("Unknown synthetic Windows scenario"),
    }
}

fn sandboxed_child_present() -> Result<bool> {
    use crate::windows::security::Handle;
    use windows_sys::Win32::{
        Foundation::*,
        Security::*,
        System::{Diagnostics::ToolHelp::*, Threading::*},
    };
    unsafe {
        let snapshot = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
        ensure!(
            snapshot.0 != INVALID_HANDLE_VALUE,
            "Could not inspect synthetic child processes"
        );
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot.0, &mut entry);
        while more != 0 {
            if entry.th32ParentProcessID == std::process::id()
                && crate::windows::security::executable(entry.th32ProcessID)
                    .ok()
                    .and_then(|path| path.canonicalize().ok())
                    == std::env::current_exe()
                        .ok()
                        .and_then(|path| path.canonicalize().ok())
            {
                let process = Handle(OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION,
                    0,
                    entry.th32ProcessID,
                ));
                let mut token = std::ptr::null_mut();
                if !process.0.is_null() && OpenProcessToken(process.0, TOKEN_QUERY, &mut token) != 0
                {
                    let token = Handle(token);
                    let mut length = 0;
                    GetTokenInformation(
                        token.0,
                        TokenIntegrityLevel,
                        std::ptr::null_mut(),
                        0,
                        &mut length,
                    );
                    ensure!(
                        length > 0 && length < 65536,
                        "Invalid synthetic child token"
                    );
                    let mut data =
                        vec![0usize; (length as usize).div_ceil(std::mem::size_of::<usize>())];
                    if GetTokenInformation(
                        token.0,
                        TokenIntegrityLevel,
                        data.as_mut_ptr().cast(),
                        length,
                        &mut length,
                    ) != 0
                    {
                        let label = &*data.as_ptr().cast::<TOKEN_MANDATORY_LABEL>();
                        let count = *GetSidSubAuthorityCount(label.Label.Sid);
                        if count > 0
                            && *GetSidSubAuthority(label.Label.Sid, (count - 1) as u32) < 0x2000
                        {
                            return Ok(true);
                        }
                    }
                }
            }
            more = Process32NextW(snapshot.0, &mut entry);
        }
        Ok(false)
    }
}
