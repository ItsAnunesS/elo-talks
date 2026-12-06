//! OS boundaries used by the shared vault controller.
#[cfg(windows)]
pub use crate::windows::platform::*;
#[cfg(target_os = "linux")]
mod linux {
    use anyhow::Result;
    use std::{
        io::{Read, Write},
        os::{
            fd::AsRawFd,
            unix::{
                fs::OpenOptionsExt,
                net::{UnixListener, UnixStream},
                process::CommandExt,
            },
        },
        path::Path,
        process::{Child, Command},
        sync::{atomic::AtomicBool, Arc},
        time::Duration,
    };
    pub trait PrivateOpenOptions {
        fn private(&mut self) -> &mut Self;
    }
    impl PrivateOpenOptions for std::fs::OpenOptions {
        fn private(&mut self) -> &mut Self {
            self.mode(0o600)
        }
    }
    pub struct Socket(UnixStream);
    impl Socket {
        pub fn connect(runtime: &Path) -> std::io::Result<Self> {
            UnixStream::connect(runtime.join("control.sock")).map(Self)
        }
        pub fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
            self.0.set_read_timeout(timeout)
        }
        pub fn set_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
            self.0.set_write_timeout(timeout)
        }
        pub fn peer_allowed(&self, pid: Option<u32>) -> Result<bool> {
            let mut peer: libc::ucred = unsafe { std::mem::zeroed() };
            let mut len = std::mem::size_of_val(&peer) as libc::socklen_t;
            let ok = unsafe {
                libc::getsockopt(
                    self.0.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_PEERCRED,
                    (&mut peer as *mut libc::ucred).cast(),
                    &mut len,
                )
            };
            Ok(ok == 0 && peer.uid == unsafe { libc::getuid() } && pid == Some(peer.pid as u32))
        }
    }
    impl Read for Socket {
        fn read(&mut self, data: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(data)
        }
    }
    impl Write for Socket {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.write(data)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.0.flush()
        }
    }
    pub struct Listener(UnixListener);
    impl Listener {
        pub fn bind(runtime: &Path) -> std::io::Result<Self> {
            let path = runtime.join("control.sock");
            if path.exists() {
                std::fs::remove_file(&path)?;
            }
            let listener = UnixListener::bind(path)?;
            listener.set_nonblocking(true)?;
            Ok(Self(listener))
        }
        pub fn accept(&self) -> std::io::Result<Socket> {
            self.0.accept().map(|(stream, _)| Socket(stream))
        }
    }
    pub fn prepare_child(command: &mut Command) {
        command.process_group(0);
        unsafe {
            command.pre_exec(|| {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    pub fn spawn(command: &mut Command) -> std::io::Result<Child> {
        command.spawn()
    }
    pub fn spawn_local(future: impl std::future::Future<Output = ()> + 'static) {
        gtk::glib::MainContext::default().spawn_local(future);
    }
    pub fn is_link(metadata: &std::fs::Metadata) -> bool {
        metadata.file_type().is_symlink()
    }
    pub fn sync_dir(path: &Path) -> std::io::Result<()> {
        std::fs::File::open(path)?.sync_all()
    }
    pub fn monitor_shutdown(shutdown: Arc<AtomicBool>) -> Result<()> {
        for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            signal_hook::flag::register(sig, shutdown.clone())?;
        }
        Ok(())
    }
}
#[cfg(target_os = "linux")]
pub use linux::*;
