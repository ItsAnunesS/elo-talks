use crate::crypto::{self, Envelope};
use anyhow::{anyhow, ensure, Result};
#[cfg(target_os = "linux")]
use secret_service::{blocking::SecretService, EncryptionType};
use serde::{Deserialize, Serialize};
#[cfg(target_os = "linux")]
use std::{collections::HashMap, ffi::CString};
use zeroize::Zeroizing;

#[derive(Clone, Serialize, Deserialize)]
pub struct HardwareKey {
    pub id: String,
    pub name: String,
    pub credential: String,
    pub salt: String,
    pub envelope: Envelope,
}
#[cfg(target_os = "linux")]
// Cargo otherwise attaches build-script libraries only to the sibling library target.
#[link(name = "elo_fido", kind = "static")]
#[link(name = "fido2")]
extern "C" {
    fn elo_fido(
        enroll: i32,
        challenge: *const u8,
        salt: *const u8,
        user: *const u8,
        credential: *mut u8,
        len: *mut usize,
        pin: *const libc::c_char,
        secret: *mut u8,
    ) -> i32;
}
#[cfg(target_os = "linux")]
pub fn hardware_native(
    enroll: bool,
    credential: &str,
    salt: &[u8],
    pin: &str,
) -> Result<(String, Zeroizing<Vec<u8>>)> {
    ensure!(salt.len() == 32, "Invalid key");
    let mut cred = if enroll {
        vec![0; 2048]
    } else {
        hex::decode(credential)?
    };
    let mut len = cred.len();
    let challenge = crypto::random();
    let user = crypto::random();
    let pin = Zeroizing::new(CString::new(pin)?.into_bytes_with_nul());
    let mut out = Zeroizing::new(vec![0; 32]);
    let code = unsafe {
        elo_fido(
            enroll as i32,
            challenge.as_ptr(),
            salt.as_ptr(),
            user.as_ptr(),
            cred.as_mut_ptr(),
            &mut len,
            pin.as_ptr().cast(),
            out.as_mut_ptr(),
        )
    };
    ensure!(code == 0, "Could not use the security key (code {code}). Connect only one compatible FIDO2 key, enter its PIN, and touch it.");
    cred.truncate(len);
    Ok((hex::encode(cred), out))
}
#[cfg(target_os = "linux")]
pub fn keyring(vault: &str, create: bool) -> Result<Zeroizing<Vec<u8>>> {
    let service = SecretService::connect(EncryptionType::Dh)
        .map_err(|_| anyhow!("Secure keyring unavailable. Use your password."))?;
    let collection = service.get_default_collection()?;
    ensure!(
        !collection.is_locked()?,
        "Unlock the Linux keyring or use your password."
    );
    // Never use a transient session collection.
    ensure!(
        !collection.collection_path.as_str().ends_with("/session"),
        "Persistent keyring unavailable"
    );
    // Keep the keyring namespace stable across app ID changes so existing PINs work.
    let attrs = HashMap::from([("application", "com.elotalks.desktop"), ("vault", vault)]);
    let items = collection.search_items(attrs.clone())?;
    if let Some(item) = items.first() {
        let s = Zeroizing::new(item.get_secret()?);
        ensure!(s.len() == 32, "Invalid local secret");
        return Ok(s);
    }
    ensure!(
        create,
        "PIN unavailable on this computer. Use your password."
    );
    let s = crypto::random();
    collection.create_item(
        "Elo Talks — PIN for this computer",
        attrs,
        &s,
        false,
        "application/octet-stream",
    )?;
    Ok(s)
}
pub fn pin_secret(vault: &str, pin: &str, create: bool) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(
        pin.len() == 6 && pin.bytes().all(|c| c.is_ascii_digit()),
        "The PIN must contain six digits"
    );
    let mut s = keyring(vault, create)?;
    s.extend_from_slice(pin.as_bytes());
    Ok(s)
}

#[derive(Serialize, Deserialize)]
struct HardwareRequest {
    enroll: bool,
    credential: String,
    salt: Vec<u8>,
    pin: String,
}
pub fn hardware(
    enroll: bool,
    credential: &str,
    salt: &[u8],
    pin: &str,
) -> Result<(String, Zeroizing<Vec<u8>>)> {
    use std::{
        io::{Read, Write},
        process::{Command, Stdio},
        sync::atomic::Ordering,
        time::{Duration, Instant},
    };
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--fido-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut request = HardwareRequest {
        enroll,
        credential: credential.into(),
        salt: salt.into(),
        pin: pin.into(),
    };
    let bytes = Zeroizing::new(serde_json::to_vec(&request)?);
    use zeroize::Zeroize;
    request.pin.zeroize();
    child.stdin.take().unwrap().write_all(&bytes)?;
    let start = Instant::now();
    while child.try_wait()?.is_none() {
        if !crate::session_monitor::SESSION_SAFE.load(Ordering::Relaxed)
            || start.elapsed() > Duration::from_secs(65)
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(anyhow!(
                "Security key operation canceled to protect the vault"
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut output = Zeroizing::new(String::new());
    child
        .stdout
        .take()
        .unwrap()
        .take(16384)
        .read_to_string(&mut output)?;
    let result: (String,String) = serde_json::from_str(&output).map_err(|_|anyhow!("Could not use the security key. Connect one compatible key, check its PIN, and touch it."))?;
    let secret = Zeroizing::new(hex::decode(&result.1)?);
    Ok((result.0, secret))
}
pub fn hardware_worker() -> Result<()> {
    use std::io::{Read, Write};
    let mut input = Zeroizing::new(String::new());
    std::io::stdin().take(16384).read_to_string(&mut input)?;
    let mut request: HardwareRequest = serde_json::from_str(&input)?;
    let result = hardware_native(
        request.enroll,
        &request.credential,
        &request.salt,
        &request.pin,
    );
    use zeroize::Zeroize;
    request.pin.zeroize();
    let (credential, secret) = result?;
    let output = Zeroizing::new(serde_json::to_vec(&(credential, hex::encode(&*secret)))?);
    std::io::stdout().write_all(&output)?;
    Ok(())
}

#[cfg(windows)]
pub fn hardware_native(
    _enroll: bool,
    _credential: &str,
    _salt: &[u8],
    _pin: &str,
) -> Result<(String, Zeroizing<Vec<u8>>)> {
    Err(anyhow!(
        "Security-key unlock is not available in this Windows build. Use your master password."
    ))
}
#[cfg(windows)]
pub fn keyring(vault: &str, create: bool) -> Result<Zeroizing<Vec<u8>>> {
    uuid::Uuid::parse_str(vault)?;
    let base = std::path::PathBuf::from(
        std::env::var_os("LOCALAPPDATA").ok_or_else(|| anyhow!("Secure storage unavailable"))?,
    )
    .join(crate::app_paths::namespace(
        cfg!(debug_assertions) || tauri::is_dev(),
    ))
    .join("pin-secrets");
    crate::storage::private_dir(&base)?;
    let path = base.join(format!("{vault}.json"));
    let entropy = format!("dev.anuness.elotalks:pin:{vault}");
    if path.try_exists()? {
        let encrypted: Vec<u8> = crate::storage::read(&path)?;
        let secret = crate::windows::security::dpapi(&encrypted, entropy.as_bytes(), false)?;
        ensure!(secret.len() == 32, "Invalid local secret");
        return Ok(secret);
    }
    ensure!(
        create,
        "PIN unavailable on this computer. Use your master password."
    );
    let secret = crypto::random();
    let encrypted = crate::windows::security::dpapi(&secret, entropy.as_bytes(), true)?;
    crate::storage::write(&path, &*encrypted)?;
    Ok(secret)
}
