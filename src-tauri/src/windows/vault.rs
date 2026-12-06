//! The gocryptfs-compatible Windows helper has a dedicated Elo IPC/registry namespace.
use anyhow::{ensure, Context, Result};
use std::{
    ffi::OsString,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;
#[derive(serde::Serialize, serde::Deserialize)]
struct Host {
    pid: u32,
    mounted: bool,
}
fn record(mount: &Path) -> PathBuf {
    mount.with_extension("host.json")
}
fn helper(name: &str) -> Result<PathBuf> {
    let path = std::env::current_exe()?
        .parent()
        .context("Application directory unavailable")?
        .join(name);
    ensure!(
        path.is_file(),
        "The encrypted filesystem helper is missing. Reinstall Elo Talks."
    );
    Ok(path)
}
fn read_output(
    mut output: impl Read + Send + 'static,
) -> std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>> {
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut bytes = vec![];
        let result = output
            .by_ref()
            .take(65537)
            .read_to_end(&mut bytes)
            .map(|_| bytes);
        let _ = sender.send(result);
    });
    receiver
}
fn failure_reason(bytes: &[u8]) -> &'static str {
    let units = Zeroizing::new(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect::<Vec<_>>(),
    );
    let mut text = Zeroizing::new(String::from_utf16_lossy(&units));
    text.make_ascii_lowercase();
    // Return only fixed classifications. Helper errors may contain private paths.
    for (needle, reason) in [
        ("unable to open pipe", "host connection unavailable"),
        ("unable to validate", "host identity validation failed"),
        ("still in use", "filesystem still has open handles"),
        ("mal-formed", "invalid host response"),
        ("malformed", "invalid host response"),
        ("password", "filesystem key rejected"),
        ("unable to lock", "secure memory unavailable"),
        ("not mounted", "mount not found"),
        ("not found", "filesystem path unavailable"),
    ] {
        if text.contains(needle) {
            return reason;
        }
    }
    "operation rejected"
}
fn control(mount: &Path, args: &[OsString], password: Option<&[u8]>) -> Result<Vec<u8>> {
    let mut command = Command::new(helper("elo-vault-control.exe")?);
    command.env("ELO_VAULT_NAMESPACE", namespace(mount));
    let marker = record(mount);
    if marker.is_file() {
        let host: Host = crate::storage::read(&marker)?;
        command.env("ELO_VAULT_HOST_PID", host.pid.to_string());
    }

    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = super::platform::spawn(&mut command)?;
    if let Some(password) = password {
        child
            .stdin
            .take()
            .context("Secure password input unavailable")?
            .write_all(password)?;
    } else {
        child.stdin.take();
    }
    let output = child
        .stdout
        .take()
        .context("Vault control output unavailable")?;
    let receiver = read_output(output);
    let errors = read_output(
        child
            .stderr
            .take()
            .context("Vault control error output unavailable")?,
    );
    let started = Instant::now();
    while child.try_wait()?.is_none() {
        if started.elapsed() > Duration::from_secs(5) {
            let _ = child.kill();
            let _ = child.wait();
            super::platform::finish_job(child.id());
            anyhow::bail!(
                "Encrypted filesystem control timed out; the vault was not reported locked"
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let status = child.wait()?;
    super::platform::finish_job(child.id());
    let bytes = receiver.recv_timeout(Duration::from_secs(1))??;
    let error = Zeroizing::new(errors.recv_timeout(Duration::from_secs(1))??);
    ensure!(
        bytes.len() <= 65536 && error.len() <= 65536,
        "Invalid vault control response"
    );
    let operation = match args.first().and_then(|arg| arg.to_str()) {
        Some("--list") => "list",
        Some("--unmount") => "unmount",
        Some("--mount") => "mount",
        Some("--init") => "init",
        Some("--exit") => "exit",
        _ => "unknown",
    };
    ensure!(
        status.success(),
        "Encrypted filesystem control failed ({operation}, exit {:?}): {}. The vault was not reported locked.", status.code(), failure_reason(&error)
    );
    Ok(bytes)
}
fn listed(mount: &Path) -> Result<bool> {
    let bytes = control(mount, &["--list".into()], None)?;
    ensure!(bytes.len() % 2 == 0, "Invalid vault control response");
    let text = String::from_utf16(
        &bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect::<Vec<_>>(),
    )?;
    let expected = mount
        .to_string_lossy()
        .trim_end_matches('\\')
        .to_lowercase();
    Ok(text.lines().any(|line| {
        line.to_lowercase()
            .strip_prefix(&expected)
            .is_some_and(|suffix| suffix.starts_with(' '))
    }))
}
fn is_mount_point(mount: &Path) -> Result<bool> {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    Ok(std::fs::symlink_metadata(mount)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
}
pub fn mounted(mount: &Path) -> Result<bool> {
    let marker = record(mount);
    if !marker.try_exists()? {
        ensure!(
            !is_mount_point(mount)?,
            "A residual encrypted mount requires recovery"
        );
        return Ok(false);
    }
    let host: Host = crate::storage::read(&marker)?;
    match super::security::executable(host.pid) {
        Ok(executable) => ensure!(
            executable.canonicalize()? == helper("elo-vault-host.exe")?.canonicalize()?,
            "Untrusted encrypted filesystem host"
        ),
        Err(_) => {
            ensure!(
                !is_mount_point(mount)?,
                "The encrypted filesystem host was lost; closure recovery is required"
            );
            std::fs::remove_file(marker)?;
            return Ok(false);
        }
    }
    if !host.mounted {
        return Ok(false);
    }
    // The worker closes the host as soon as the mount disappears. Do not query
    // that disappearing IPC endpoint after the kernel already confirms closure.
    if !is_mount_point(mount)? {
        return Ok(false);
    }
    listed(mount)
}
pub fn unmount(mount: &Path) -> Result<bool> {
    if !mounted(mount)? {
        return Ok(true);
    }
    control(mount, &["--unmount".into(), mount.as_os_str().into()], None)?;
    Ok(!is_mount_point(mount)?)
}
pub fn command(cipher: &Path, mount: &Path, master: &[u8], init: bool) -> Result<Child> {
    ensure!(master.len() == 32, "Invalid vault key");
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("--vault-worker")
        .arg(if init { "init" } else { "mount" })
        .arg(cipher)
        .arg(mount)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = super::platform::spawn(&mut command)?;
    let password = Zeroizing::new(format!("{}\n", hex::encode(master)));
    if let Err(error) = child
        .stdin
        .take()
        .context("Secure password input unavailable")?
        .write_all(password.as_bytes())
    {
        let _ = child.kill();
        let _ = child.wait();
        super::platform::finish_job(child.id());
        return Err(error.into());
    }
    Ok(child)
}
pub fn worker(args: &[OsString]) -> Result<()> {
    ensure!(args.len() == 3, "Invalid vault worker arguments");
    let cipher = PathBuf::from(&args[1]);
    let mount = PathBuf::from(&args[2]);
    ensure!(
        cipher.is_absolute() && mount.is_absolute(),
        "Vault paths must be absolute"
    );
    let mut password = Zeroizing::new(vec![]);
    std::io::stdin().take(66).read_to_end(&mut password)?;
    ensure!(
        password.len() == 65
            && password[64] == b'\n'
            && password[..64].iter().all(u8::is_ascii_hexdigit),
        "Invalid vault input"
    );
    if args[0] == "init" {
        control(
            &mount,
            &[
                "--init".into(),
                cipher.into_os_string(),
                "--streams=0".into(),
            ],
            Some(&password),
        )?;
        return Ok(());
    }
    ensure!(args[0] == "mount", "Invalid vault operation");
    // The helper is built with an Elo-specific registry and named-pipe namespace.
    let mut host_command = Command::new(helper("elo-vault-host.exe")?);
    host_command.env("ELO_VAULT_NAMESPACE", namespace(&mount));
    host_command
        .arg("--tray")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut host = super::platform::spawn(&mut host_command)?;
    let marker = record(&mount);
    crate::storage::write(
        &marker,
        &Host {
            pid: host.id(),
            mounted: false,
        },
    )?;
    let started = Instant::now();
    while control(&mount, &["--list".into()], None).is_err() {
        ensure!(
            host.try_wait()?.is_none() && started.elapsed() < Duration::from_secs(10),
            "Encrypted filesystem host did not start"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    control(
        &mount,
        &[
            "--mount".into(),
            cipher.into_os_string(),
            "--drive".into(),
            mount.as_os_str().into(),
            "--deny-other-sessions=1".into(),
            "--deny-services=1".into(),
        ],
        Some(&password),
    )?;
    drop(password);
    crate::storage::write(
        &marker,
        &Host {
            pid: host.id(),
            mounted: true,
        },
    )?;
    while listed(&mount)? {
        ensure!(
            host.try_wait()?.is_none(),
            "Encrypted filesystem host exited unexpectedly"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    control(&mount, &["--exit".into()], None)?;
    let closing = Instant::now();
    while host.try_wait()?.is_none() {
        ensure!(
            closing.elapsed() < Duration::from_secs(5),
            "Encrypted filesystem host did not close normally"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let status = host.wait()?;
    super::platform::finish_job(host.id());
    ensure!(
        status.success(),
        "Encrypted filesystem host did not close normally"
    );
    std::fs::remove_file(marker)?;
    Ok(())
}

fn namespace(mount: &Path) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(mount.as_os_str().as_encoded_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helper_error_diagnostics_never_echo_private_paths_or_payloads() {
        let encode = |text: &str| {
            text.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            failure_reason(&encode(
                r"Unable to open pipe. C:\private\synthetic-session"
            )),
            "host connection unavailable"
        );
        assert_eq!(
            failure_reason(&encode("unknown synthetic-private-session payload")),
            "operation rejected"
        );
    }
}
