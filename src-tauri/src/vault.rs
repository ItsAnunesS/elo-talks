use crate::{
    auth,
    crypto::{self, Envelope},
    storage,
};
use anyhow::{anyhow, ensure, Context, Result};
use serde::{Deserialize, Serialize};
#[cfg(target_os = "linux")]
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};
use std::{
    path::{Path, PathBuf},
    process::Child,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

#[derive(Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    pub id: String,
    pub password: Envelope,
    pub pin: Option<Envelope>,
    pub keys: Vec<auth::HardwareKey>,
    pub idle_minutes: u32,
}
pub struct Vault {
    pub base: PathBuf,
    pub mount: PathBuf,
    pub manifest: Option<Manifest>,
    pub master: Option<Zeroizing<Vec<u8>>>,
    pub fuse: Option<Child>,
    #[cfg(target_os = "linux")]
    pub helper: PathBuf,
}
impl Vault {
    pub fn new(base: PathBuf, runtime: &Path) -> Result<Self> {
        storage::private_dir(&base)?;
        // Imported snapshots are published as a whole directory, never as a pair
        // of independently committed manifest/profile paths.
        let base = if base.join("restored-vault").exists() {
            ensure!(
                !base.join("vault.json").exists() && !base.join("cipher").exists(),
                "Conflicting vault directories require recovery"
            );
            let restored = base.join("restored-vault");
            storage::private_dir(&restored)?;
            ensure!(
                restored.join("vault.json").is_file(),
                "Imported vault is incomplete"
            );
            restored
        } else {
            base
        };
        let mount = runtime.join("vault");
        storage::private_dir(&mount)?;
        let manifest = if base.join("vault.json").exists() {
            Some(storage::read::<Manifest>(&base.join("vault.json"))?)
        } else {
            None
        };
        if let Some(m) = &manifest {
            ensure!(m.schema == 1, "Unsupported vault version");
            uuid::Uuid::parse_str(&m.id)?;
        }
        #[cfg(target_os = "linux")]
        let exe = std::env::current_exe()?;
        #[cfg(target_os = "linux")]
        let helper = if cfg!(debug_assertions) {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("helpers/gocryptfs")
        } else {
            exe.parent().unwrap().join("gocryptfs")
        };
        Ok(Self {
            base,
            mount,
            manifest,
            master: None,
            fuse: None,
            #[cfg(target_os = "linux")]
            helper,
        })
    }
    #[cfg(target_os = "linux")]
    pub fn mounted(&self) -> Result<bool> {
        Ok(fs::read_to_string("/proc/self/mountinfo")?
            .lines()
            .any(|line| {
                line.split_whitespace()
                    .nth(4)
                    .map(|s| {
                        s.replace("\\040", " ").replace("\\134", "\\")
                            == self.mount.to_string_lossy()
                    })
                    .unwrap_or(false)
            }))
    }
    #[cfg(windows)]
    pub fn mounted(&self) -> Result<bool> {
        crate::windows::vault::mounted(&self.mount)
    }
    pub fn save(&self) -> Result<()> {
        storage::write(
            &self.base.join("vault.json"),
            self.manifest
                .as_ref()
                .context("Vault has not been created")?,
        )
    }
    #[cfg(target_os = "linux")]
    fn command(&self, master: &[u8], init: bool) -> Result<Child> {
        use std::os::unix::process::CommandExt;
        ensure!(
            self.helper.is_file(),
            "Vault helper missing from the bundle"
        );
        ensure!(
            Path::new("/dev/fuse").exists(),
            "FUSE is unavailable on this system"
        );
        let mut c = Command::new(&self.helper);
        c.args(["-q", "-passfile", "/dev/stdin"]);
        if init {
            c.arg("-init");
        } else {
            c.args(["-fg", "-nosyslog"]);
        }
        c.arg(self.base.join("cipher"));
        if !init {
            c.arg(&self.mount);
        }
        c.stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        unsafe {
            c.pre_exec(|| {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = c.spawn().context("Could not start the vault")?;
        let pass = Zeroizing::new(format!("{}\n", hex::encode(master)));
        if let Err(e) = child.stdin.take().unwrap().write_all(pass.as_bytes()) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e.into());
        }
        Ok(child)
    }
    #[cfg(windows)]
    fn command(&self, master: &[u8], init: bool) -> Result<Child> {
        crate::windows::vault::command(&self.base.join("cipher"), &self.mount, master, init)
    }
    pub fn create(&mut self, password: &str) -> Result<()> {
        ensure!(self.manifest.is_none(), "The vault already exists");
        validate_password(password)?;
        ensure!(
            !self.base.join("cipher").exists(),
            "Previous initialization is incomplete. Preserve the cipher directory before retrying."
        );
        storage::private_dir(&self.base.join("cipher"))?;
        let master = crypto::random();
        let id = uuid::Uuid::new_v4().to_string();
        let m = Manifest {
            schema: 1,
            password: crypto::wrap(&master, password.as_bytes(), &format!("{id}:password"))?,
            id,
            pin: None,
            keys: vec![],
            idle_minutes: 0,
        };
        // Save the wrapped key first: failure during initialization never loses the only key.
        self.manifest = Some(m);
        self.save()?;
        ensure!(
            self.command(&master, true)?.wait()?.success(),
            "Failed to initialize the vault. No profile was created."
        );
        self.mount_key(master)
    }
    pub fn unlock(&mut self, method: &str, secret: &str, key_id: &str) -> Result<()> {
        ensure!(self.master.is_none(), "Vault already open");
        let m = self.manifest.as_ref().context("Create the vault first")?;
        let (envelope, material, context) = match method {
            "password" => (
                &m.password,
                Zeroizing::new(secret.as_bytes().to_vec()),
                format!("{}:password", m.id),
            ),
            "pin" => (
                m.pin.as_ref().context("PIN not configured")?,
                auth::pin_secret(&m.id, secret, false)?,
                format!("{}:pin", m.id),
            ),
            "key" => {
                let k = m
                    .keys
                    .iter()
                    .find(|k| k.id == key_id)
                    .context("Security key not registered")?;
                (
                    &k.envelope,
                    auth::hardware(false, &k.credential, &hex::decode(&k.salt)?, secret)?.1,
                    format!("{}:key:{}", m.id, k.id),
                )
            }
            _ => return Err(anyhow!("Invalid method")),
        };
        self.mount_key(crypto::unwrap(envelope, &material, &context)?)
    }
    fn mount_key(&mut self, master: Zeroizing<Vec<u8>>) -> Result<()> {
        ensure!(
            !self.mounted()?,
            "Residual mount detected; close the previous instance before opening the vault"
        );
        let mut child = self.command(&master, false)?;
        let start = Instant::now();
        while !self.mounted()? {
            if child.try_wait()?.is_some() {
                return Err(anyhow!("Could not mount the vault on this system"));
            }
            if start.elapsed() > Duration::from_secs(15) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(anyhow!("Vault mount timed out"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        self.fuse = Some(child);
        self.master = Some(master);
        Ok(())
    }
    pub fn unmount(&mut self) -> Result<()> {
        // WebKit descendants can release descriptors shortly after the UI exits.
        // Retry normal unmounts only; never detach a still-accessible mount lazily.
        retry_unmount(
            || {
                if !self.mounted()? {
                    return Ok(true);
                }
                #[cfg(windows)]
                {
                    crate::windows::vault::unmount(&self.mount)
                }
                #[cfg(target_os = "linux")]
                {
                    let mut child = Command::new("/usr/bin/fusermount3")
                        .arg("-u")
                        .arg(&self.mount)
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                        .context("Could not unmount the vault")?;
                    let started = Instant::now();
                    while child.try_wait()?.is_none() {
                        if started.elapsed() >= Duration::from_millis(400) {
                            let _ = child.kill();
                            let _ = child.wait();
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Ok(!self.mounted()?)
                }
            },
            Duration::from_millis(100),
        )?;
        if let Some(mut child) = self.fuse.take() {
            let _ = child.wait();
        }
        self.master = None;
        Ok(())
    }
    pub fn password(&mut self, old: &str, new: &str) -> Result<()> {
        validate_password(new)?;
        self.verify_password(old)?;
        let m = self.manifest.as_mut().unwrap();
        m.password = crypto::wrap(
            self.master.as_ref().context("Vault locked")?,
            new.as_bytes(),
            &format!("{}:password", m.id),
        )?;
        self.save()
    }
    pub fn verify_password(&self, password: &str) -> Result<()> {
        let m = self
            .manifest
            .as_ref()
            .context("Vault has not been created")?;
        crypto::unwrap(
            &m.password,
            password.as_bytes(),
            &format!("{}:password", m.id),
        )?;
        Ok(())
    }
    pub fn set_pin(&mut self, password: &str, pin: &str) -> Result<()> {
        self.verify_password(password)?;
        let master = self.master.as_ref().context("Vault locked")?;
        let m = self.manifest.as_mut().unwrap();
        m.pin = if pin.is_empty() {
            None
        } else {
            Some(crypto::wrap(
                master,
                &auth::pin_secret(&m.id, pin, true)?,
                &format!("{}:pin", m.id),
            )?)
        };
        self.save()
    }
    pub fn add_key(&mut self, password: &str, pin: &str, name: &str) -> Result<()> {
        self.verify_password(password)?;
        ensure!(!name.trim().is_empty() && name.len() <= 80, "Invalid name");
        let master = self.master.as_ref().context("Vault locked")?;
        let m = self.manifest.as_mut().unwrap();
        ensure!(
            m.keys.len() < 8,
            "A maximum of eight security keys is supported"
        );
        let id = uuid::Uuid::new_v4().to_string();
        let salt = crypto::random();
        let (credential, material) = auth::hardware(true, "", &salt, pin)?;
        let envelope = crypto::wrap(master, &material, &format!("{}:key:{id}", m.id))?;
        m.keys.push(auth::HardwareKey {
            id,
            name: name.into(),
            credential,
            salt: hex::encode(&*salt),
            envelope,
        });
        self.save()
    }
}
fn validate_password(p: &str) -> Result<()> {
    ensure!(
        p.chars().count() >= 12 && p.len() <= 1024,
        "Use a password with at least 12 characters"
    );
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    #[test]
    fn password_rotation_preserves_master_and_rejects_old_password() {
        let d = tempfile::tempdir().unwrap();
        let runtime = tempfile::tempdir().unwrap();
        let mut v = Vault::new(d.path().to_owned(), runtime.path()).unwrap();
        let master = crypto::random();
        v.manifest = Some(Manifest {
            schema: 1,
            id: "test".into(),
            password: crypto::wrap(&master, b"original password", "test:password").unwrap(),
            pin: None,
            keys: vec![],
            idle_minutes: 0,
        });
        v.master = Some(master.clone());
        assert!(v
            .password("wrong password", "replacement password")
            .is_err());
        v.password("original password", "replacement password")
            .unwrap();
        assert!(v.verify_password("original password").is_err());
        v.verify_password("replacement password").unwrap();
        assert_eq!(*v.master.unwrap(), *master);
    }
    #[test]
    fn malformed_envelope_cannot_panic_or_unlock() {
        let e = Envelope {
            salt: "00".into(),
            nonce: "00".into(),
            ciphertext: "00".into(),
        };
        assert!(crypto::unwrap(&e, b"password", "context").is_err());
    }
    #[test]
    #[ignore = "requires host FUSE and ELO_TEST_HELPER pointing to the pinned helper"]
    fn fuse_persistence_and_ciphertext() {
        let d = tempfile::tempdir().unwrap();
        let runtime = tempfile::tempdir().unwrap();
        let mut v = Vault::new(d.path().to_owned(), runtime.path()).unwrap();
        v.helper = PathBuf::from(std::env::var("ELO_TEST_HELPER").unwrap());
        v.create("correct horse battery staple").unwrap();
        fs::write(
            v.mount.join("sensitive.txt"),
            b"elo-confidential-marker-934857",
        )
        .unwrap();
        v.unmount().unwrap();
        for entry in fs::read_dir(v.base.join("cipher")).unwrap() {
            let p = entry.unwrap().path();
            if p.is_file() {
                assert!(!fs::read(p)
                    .unwrap()
                    .windows(28)
                    .any(|w| w == b"elo-confidential-marker-934857"));
            }
        }
        assert!(v.unlock("password", "incorrect password", "").is_err());
        assert!(!v.mounted().unwrap());
        v.unlock("password", "correct horse battery staple", "")
            .unwrap();
        assert_eq!(
            fs::read(v.mount.join("sensitive.txt")).unwrap(),
            b"elo-confidential-marker-934857"
        );
        v.unmount().unwrap();
        assert!(!v.mounted().unwrap());
    }
}

fn retry_unmount(mut attempt: impl FnMut() -> Result<bool>, delay: Duration) -> Result<()> {
    for index in 0..4 {
        if attempt()? {
            return Ok(());
        }
        if index < 3 {
            std::thread::sleep(delay);
        }
    }
    Err(anyhow!(
        "Vault closure could not be confirmed. Access remains blocked; retry closing the vault."
    ))
}

#[cfg(all(test, target_os = "linux"))]
mod closure_tests {
    use super::*;
    #[test]
    fn retries_transient_busy_mounts_and_stops_after_success() {
        let mut calls = 0;
        retry_unmount(
            || {
                calls += 1;
                Ok(calls == 3)
            },
            Duration::ZERO,
        )
        .unwrap();
        assert_eq!(calls, 3);
    }
    #[test]
    fn persistent_busy_mount_is_never_reported_as_closed() {
        let mut calls = 0;
        assert!(retry_unmount(
            || {
                calls += 1;
                Ok(false)
            },
            Duration::ZERO
        )
        .is_err());
        assert_eq!(calls, 4);
    }
}
