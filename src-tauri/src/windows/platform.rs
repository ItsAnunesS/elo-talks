//! Private named pipes and owned process jobs for the shared controller.
use super::security::{self, Handle};
use anyhow::{ensure, Result};
use std::{
    collections::BTreeMap,
    fs::OpenOptions,
    io::{self, Read, Write},
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::Path,
    process::{Child, Command},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::SECURITY_ATTRIBUTES,
    Storage::FileSystem::*,
    System::{JobObjects::*, Pipes::*, Threading::*},
};
pub trait PrivateOpenOptions {
    fn private(&mut self) -> &mut Self;
}
impl PrivateOpenOptions for OpenOptions {
    fn private(&mut self) -> &mut Self {
        self
    }
}
fn io_error(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}
fn name(runtime: &Path) -> Vec<u16> {
    use sha2::{Digest, Sha256};
    let hash = hex::encode(Sha256::digest(runtime.as_os_str().as_encoded_bytes()));
    security::wide(format!(r"\\.\pipe\dev.anuness.elotalks.{hash}"))
}
pub struct Socket {
    handle: Handle,
    read_timeout: Duration,
    write_timeout: Duration,
    server: bool,
}
impl Socket {
    pub fn connect(runtime: &Path) -> io::Result<Self> {
        unsafe {
            let path = name(runtime);
            let deadline = Instant::now() + Duration::from_secs(2);
            let handle = loop {
                let handle = CreateFileW(
                    path.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                );
                if handle != INVALID_HANDLE_VALUE {
                    break Handle(handle);
                }
                let error = GetLastError();
                if !matches!(error, ERROR_PIPE_BUSY | ERROR_FILE_NOT_FOUND)
                    || Instant::now() >= deadline
                {
                    return Err(io::Error::from_raw_os_error(error as i32));
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            let mode = PIPE_READMODE_BYTE | PIPE_NOWAIT;
            if SetNamedPipeHandleState(handle.0, &mode, std::ptr::null(), std::ptr::null()) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut pid = 0;
            if GetNamedPipeServerProcessId(handle.0, &mut pid) == 0 {
                return Err(io::Error::last_os_error());
            }
            let expected: u32 =
                crate::storage::read(&runtime.join("controller.json")).map_err(io_error)?;
            if pid != expected
                || security::executable(pid)
                    .map_err(io_error)?
                    .canonicalize()?
                    != std::env::current_exe()?.canonicalize()?
            {
                return Err(io::Error::other("Untrusted controller process"));
            }
            Ok(Self {
                handle,
                read_timeout: Duration::from_secs(90),
                write_timeout: Duration::from_secs(2),
                server: false,
            })
        }
    }
    pub fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.read_timeout =
            timeout.ok_or_else(|| io::Error::other("A finite timeout is required"))?;
        Ok(())
    }
    pub fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.write_timeout =
            timeout.ok_or_else(|| io::Error::other("A finite timeout is required"))?;
        Ok(())
    }
    pub fn acknowledge_response(&mut self) -> io::Result<()> {
        self.write_all(&[0x06])
    }
    pub fn wait_for_response_receipt(&mut self) -> io::Result<()> {
        // DisconnectNamedPipe discards unread replies. A bounded receipt avoids
        // both that data loss and FlushFileBuffers' unbounded client wait.
        let mut receipt = [0];
        self.read_exact(&mut receipt)?;
        if receipt != [0x06] {
            return Err(io::Error::other("Invalid controller response receipt"));
        }
        Ok(())
    }
    pub fn peer_allowed(&self, expected: Option<u32>) -> Result<bool> {
        let mut pid = 0;
        if unsafe { GetNamedPipeClientProcessId(self.handle.0, &mut pid) } == 0 {
            return Ok(false);
        }
        Ok(expected == Some(pid)
            && security::executable(pid)?.canonicalize()?
                == std::env::current_exe()?.canonicalize()?)
    }
}
impl Drop for Socket {
    fn drop(&mut self) {
        if self.server {
            unsafe {
                DisconnectNamedPipe(self.handle.0);
            }
        }
    }
}
impl Read for Socket {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let deadline = Instant::now() + self.read_timeout;
        loop {
            let mut count = 0;
            let ok = unsafe {
                ReadFile(
                    self.handle.0,
                    data.as_mut_ptr(),
                    data.len().min(u32::MAX as usize) as u32,
                    &mut count,
                    std::ptr::null_mut(),
                )
            };
            if ok != 0 && count > 0 {
                return Ok(count as usize);
            }
            let error = unsafe { GetLastError() };
            if ok == 0 && error != ERROR_NO_DATA {
                if error == ERROR_BROKEN_PIPE {
                    return Ok(0);
                }
                return Err(io::Error::from_raw_os_error(error as i32));
            }
            if Instant::now() >= deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
impl Write for Socket {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let deadline = Instant::now() + self.write_timeout;
        loop {
            let mut count = 0;
            let ok = unsafe {
                WriteFile(
                    self.handle.0,
                    data.as_ptr(),
                    data.len().min(u32::MAX as usize) as u32,
                    &mut count,
                    std::ptr::null_mut(),
                )
            };
            if ok != 0 && count > 0 {
                return Ok(count as usize);
            }
            if ok == 0 {
                let error = unsafe { GetLastError() };
                if error != ERROR_NO_DATA {
                    return Err(io::Error::from_raw_os_error(error as i32));
                }
            }
            if Instant::now() >= deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
pub struct Listener {
    path: Vec<u16>,
    pending: Mutex<Option<Handle>>,
}
impl Listener {
    pub fn bind(runtime: &Path) -> Result<Self> {
        crate::storage::write(&runtime.join("controller.json"), &std::process::id())?;
        let listener = Self {
            path: name(runtime),
            pending: Mutex::new(None),
        };
        *listener.pending.lock().unwrap() = Some(listener.create()?);
        Ok(listener)
    }
    fn create(&self) -> Result<Handle> {
        let descriptor = security::descriptor()?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        let handle = unsafe {
            CreateNamedPipeW(
                self.path.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65540,
                65540,
                2000,
                &attributes,
            )
        };
        ensure!(
            handle != INVALID_HANDLE_VALUE,
            "Could not create private controller pipe"
        );
        Ok(Handle(handle))
    }
    pub fn accept(&self) -> io::Result<Socket> {
        let mut pending = self.pending.lock().unwrap();
        if pending.is_none() {
            *pending = Some(self.create().map_err(io_error)?);
        }
        let handle = pending.as_ref().unwrap();
        let ok = unsafe { ConnectNamedPipe(handle.0, std::ptr::null_mut()) };
        if ok == 0 && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(Socket {
            handle: pending.take().unwrap(),
            read_timeout: Duration::from_secs(2),
            write_timeout: Duration::from_secs(2),
            server: true,
        })
    }
}
static JOBS: OnceLock<Mutex<BTreeMap<u32, Handle>>> = OnceLock::new();
fn jobs() -> &'static Mutex<BTreeMap<u32, Handle>> {
    JOBS.get_or_init(Default::default)
}
#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtResumeProcess(handle: HANDLE) -> i32;
}
pub fn prepare_child(command: &mut Command) {
    command.creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
}
pub fn spawn(command: &mut Command) -> io::Result<Child> {
    prepare_child(command);
    let mut child = command.spawn()?;
    let result = (|| -> Result<Handle> {
        let job = Handle(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) });
        ensure!(!job.0.is_null(), "Could not isolate child processes");
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        ensure!(
            unsafe {
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of_val(&limits) as u32,
                )
            } != 0,
            "Could not protect child lifetime"
        );
        ensure!(
            unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle()) } != 0,
            "Could not protect child lifetime"
        );
        crate::process_security::protect_child(&child)?;
        ensure!(
            unsafe { NtResumeProcess(child.as_raw_handle()) } >= 0,
            "Could not start protected child process"
        );
        Ok(job)
    })();
    match result {
        Ok(job) => {
            jobs().lock().unwrap().insert(child.id(), job);
            Ok(child)
        }
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(io_error(error))
        }
    }
}
pub fn finish_job(pid: u32) {
    jobs().lock().unwrap().remove(&pid);
}
fn shutdown_name(pid: u32) -> Vec<u16> {
    security::wide(format!(r"Local\dev.anuness.elotalks.stop.{pid}"))
}
pub fn stop_event(pid: u32) -> Result<Handle> {
    let descriptor = security::descriptor()?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    let event = Handle(unsafe { CreateEventW(&attributes, 1, 0, shutdown_name(pid).as_ptr()) });
    ensure!(!event.0.is_null(), "Shutdown monitoring unavailable");
    Ok(event)
}
pub fn request_stop(pid: u32) -> Result<()> {
    let event = Handle(unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, shutdown_name(pid).as_ptr()) });
    ensure!(
        !event.0.is_null() && unsafe { SetEvent(event.0) } != 0,
        "Graceful shutdown unavailable"
    );
    Ok(())
}
pub fn monitor_shutdown(shutdown: Arc<AtomicBool>) -> Result<()> {
    let event = stop_event(std::process::id())?;
    std::thread::spawn(move || {
        event.wait();
        shutdown.store(true, Ordering::Relaxed);
    });
    Ok(())
}

// MoveFileExW with WRITE_THROUGH provides the persistence boundary on Windows.
pub fn sync_dir(_path: &Path) -> io::Result<()> {
    Ok(())
}

pub fn spawn_local(future: impl std::future::Future<Output = ()> + Send + 'static) {
    tauri::async_runtime::spawn(future);
}

pub fn is_link(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn framed_reply_survives_a_delayed_client_read() {
        let root = tempfile::tempdir().unwrap();
        crate::storage::private_dir(root.path()).unwrap();
        let listener = Listener::bind(root.path()).unwrap();
        let directory = root.path().to_owned();
        let client = std::thread::spawn(move || {
            let mut socket = Socket::connect(&directory).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            let reply = crate::ipc::receive_frame(&mut socket).unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&reply).unwrap()["result"],
                "synthetic reply"
            );
            socket.acknowledge_response().unwrap();
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut socket = loop {
            if let Ok(socket) = listener.accept() {
                break socket;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        };
        crate::ipc::send_response(
            &mut socket,
            &serde_json::json!({"result":"synthetic reply"}),
        )
        .unwrap();
        drop(socket);
        client.join().unwrap();
    }
    #[test]
    fn response_receipt_cannot_block_the_controller_indefinitely() {
        let root = tempfile::tempdir().unwrap();
        crate::storage::private_dir(root.path()).unwrap();
        let listener = Listener::bind(root.path()).unwrap();
        let _client = Socket::connect(root.path()).unwrap();
        let mut socket = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_millis(40)))
            .unwrap();
        assert_eq!(
            socket.wait_for_response_receipt().unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
    }
    #[test]
    fn private_pipe_binds_the_controller_pid_and_bounds_reads() {
        let root = tempfile::tempdir().unwrap();
        crate::storage::private_dir(root.path()).unwrap();
        let listener = Listener::bind(root.path()).unwrap();
        let directory = root.path().to_owned();
        let client = std::thread::spawn(move || {
            let mut socket = Socket::connect(&directory).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_millis(40)))
                .unwrap();
            let mut byte = [0];
            assert_eq!(
                socket.read(&mut byte).unwrap_err().kind(),
                io::ErrorKind::TimedOut
            );
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        let socket = loop {
            if let Ok(socket) = listener.accept() {
                break socket;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        };
        assert!(socket.peer_allowed(Some(std::process::id())).unwrap());
        assert!(!socket.peer_allowed(Some(std::process::id() + 1)).unwrap());
        client.join().unwrap();
    }
    #[test]
    fn a_mismatched_controller_record_cannot_be_used() {
        let root = tempfile::tempdir().unwrap();
        crate::storage::private_dir(root.path()).unwrap();
        let _listener = Listener::bind(root.path()).unwrap();
        crate::storage::write(
            &root.path().join("controller.json"),
            &(std::process::id() + 1),
        )
        .unwrap();
        assert!(Socket::connect(root.path()).is_err());
    }
}
