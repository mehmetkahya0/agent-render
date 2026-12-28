//! Named pipe reachable only by the current user on this machine.
use std::io::{self, Error, ErrorKind};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::*;
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::Threading::*;

/// Largest accepted message; face lists can be long.
pub const MAX_MESSAGE: usize = 256 << 20;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(Error::last_os_error()) } else { Ok(()) }
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned.
        unsafe { CloseHandle(self.0) };
    }
}

fn user_sid(process: HANDLE) -> io::Result<String> {
    // SAFETY: buffers are sized by the API and the string is copied before being freed.
    unsafe {
        let mut token = null_mut();
        check(OpenProcessToken(process, TOKEN_QUERY, &mut token))?;
        let token = Handle(token);
        let mut buffer = [0u64; 32];
        let mut len = 0;
        let size = size_of_val(&buffer) as u32;
        check(GetTokenInformation(token.0, TokenUser, buffer.as_mut_ptr().cast(), size, &mut len))?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = null_mut();
        check(ConvertSidToStringSidW(user.User.Sid, &mut text))?;
        let n = (0..).take_while(|i| *text.add(*i) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
        LocalFree(text.cast());
        Ok(sid)
    }
}

fn my_sid() -> io::Result<String> {
    // SAFETY: GetCurrentProcess returns a valid pseudo-handle.
    user_sid(unsafe { GetCurrentProcess() })
}

/// Separate data folders get separate daemons.
pub fn name(data_dir: &std::path::Path) -> io::Result<String> {
    let mut hash = 0xcbf29ce484222325u64;
    for b in data_dir.canonicalize()?.to_string_lossy().to_lowercase().bytes() {
        hash = (hash ^ b as u64).wrapping_mul(0x100000001b3);
    }
    Ok(format!(r"\\.\pipe\agent-render-{}-{hash:016x}", my_sid()?))
}

/// The server's ACL restricts clients. Also check the server before sending it a command.
pub struct ServerProcess(Handle);
impl ServerProcess {
    fn check_owner(pipe: HANDLE) -> io::Result<Self> {
        // SAFETY: the pipe is connected, pid is writable, and the returned process handle is owned.
        unsafe {
            let mut pid = 0;
            check(GetNamedPipeServerProcessId(pipe, &mut pid))?;
            let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
            let process = OpenProcess(access, 0, pid);
            if process.is_null() {
                return Err(Error::last_os_error());
            }
            let process = Handle(process);
            if user_sid(process.0)? != my_sid()? {
                return Err(Error::new(
                    ErrorKind::PermissionDenied,
                    "daemon belongs to another user",
                ));
            }
            Ok(Self(process))
        }
    }

    pub fn wait(self, timeout: Duration) -> io::Result<()> {
        let ms = timeout.as_millis().min(u32::MAX as u128 - 1) as u32;
        // SAFETY: the process handle remains valid until the wait completes.
        match unsafe { WaitForSingleObject(self.0.0, ms) } {
            WAIT_OBJECT_0 => Ok(()),
            WAIT_TIMEOUT => Err(ErrorKind::TimedOut.into()),
            _ => Err(Error::last_os_error()),
        }
    }
}

/// One pipe end using overlapped I/O, so that every wait can time out.
pub struct Pipe {
    handle: Handle,
    event: Handle,
}

impl Pipe {
    fn new(handle: HANDLE) -> io::Result<Self> {
        let handle = Handle(handle);
        // SAFETY: plain event creation.
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if event.is_null() {
            return Err(Error::last_os_error());
        }
        Ok(Self { handle, event: Handle(event) })
    }

    /// Fails with AlreadyExists/PermissionDenied when another daemon owns the name.
    pub fn listen(name: &str) -> io::Result<Self> {
        let sddl = wide(&format!("D:P(A;;GA;;;{})", my_sid()?));
        // SAFETY: the descriptor lives until CreateNamedPipeW has copied it.
        unsafe {
            let mut descriptor = null_mut();
            check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            ))?;
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let handle = CreateNamedPipeW(
                wide(name).as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                1 << 16,
                1 << 16,
                0,
                &attributes,
            );
            let error = Error::last_os_error();
            LocalFree(descriptor);
            if handle == INVALID_HANDLE_VALUE { Err(error) } else { Self::new(handle) }
        }
    }

    /// Returns None when no daemon is running. Waits up to `busy` for a busy one.
    pub fn connect(name: &str, busy: Duration) -> io::Result<Option<(Self, ServerProcess)>> {
        let start = Instant::now();
        let path = wide(name);
        loop {
            // SAFETY: `path` is NUL-terminated. The server may identify us, not act as us.
            let handle = unsafe {
                CreateFileW(
                    path.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE {
                let pipe = Self::new(handle)?;
                let server = ServerProcess::check_owner(pipe.handle.0)?;
                return Ok(Some((pipe, server)));
            }
            let error = Error::last_os_error();
            match error.raw_os_error().map(|e| e as u32) {
                Some(ERROR_FILE_NOT_FOUND) => return Ok(None),
                Some(ERROR_PIPE_BUSY) => {
                    let Some(left) = busy.checked_sub(start.elapsed()) else {
                        return Err(Error::new(ErrorKind::TimedOut, "daemon busy"));
                    };
                    std::thread::sleep(left.min(Duration::from_millis(20)));
                }
                _ => return Err(error),
            }
        }
    }

    /// Runs one overlapped operation and waits for it. Zero bytes means end of stream.
    fn wait(
        &self,
        timeout: Duration,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32,
    ) -> io::Result<usize> {
        // SAFETY: `o` stays alive until the operation has completed or been cancelled.
        unsafe {
            let mut o: OVERLAPPED = std::mem::zeroed();
            o.hEvent = self.event.0;
            ResetEvent(self.event.0);
            if start(self.handle.0, &mut o) == 0 {
                match GetLastError() {
                    ERROR_IO_PENDING => {}
                    ERROR_PIPE_CONNECTED | ERROR_BROKEN_PIPE => return Ok(0),
                    _ => return Err(Error::last_os_error()),
                }
                let ms = timeout.as_millis().min(u32::MAX as u128 - 1) as u32;
                if WaitForSingleObject(self.event.0, ms) != WAIT_OBJECT_0 {
                    CancelIoEx(self.handle.0, &o);
                    let mut n = 0;
                    // The operation may have finished just before it was cancelled.
                    if GetOverlappedResult(self.handle.0, &o, &mut n, 1) == 0 {
                        return Err(ErrorKind::TimedOut.into());
                    }
                    return Ok(n as usize);
                }
            }
            let mut n = 0;
            if GetOverlappedResult(self.handle.0, &o, &mut n, 1) == 0 {
                return match GetLastError() {
                    ERROR_BROKEN_PIPE => Ok(0),
                    _ => Err(Error::last_os_error()),
                };
            }
            Ok(n as usize)
        }
    }

    /// Waits for a client; TimedOut when nobody came.
    pub fn accept(&self, timeout: Duration) -> io::Result<()> {
        // SAFETY: valid pipe handle and OVERLAPPED from `wait`.
        self.wait(timeout, |h, o| unsafe { ConnectNamedPipe(h, o) }).map(|_| ())
    }

    pub fn disconnect(&self) {
        // SAFETY: valid pipe handle.
        unsafe { DisconnectNamedPipe(self.handle.0) };
    }

    fn read_exact(&self, mut buffer: &mut [u8], timeout: Duration) -> io::Result<()> {
        while !buffer.is_empty() {
            let len = buffer.len().min(1 << 20) as u32;
            let at = buffer.as_mut_ptr();
            // SAFETY: `at..at+len` is inside `buffer`, which outlives the wait.
            let n = self.wait(timeout, |h, o| unsafe { ReadFile(h, at, len, null_mut(), o) })?;
            if n == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            buffer = &mut buffer[n..];
        }
        Ok(())
    }

    /// Messages are a little-endian u32 length followed by UTF-8 JSON.
    pub fn receive(&self, timeout: Duration) -> io::Result<Vec<u8>> {
        let mut len = [0; 4];
        self.read_exact(&mut len, timeout)?;
        let len = u32::from_le_bytes(len) as usize;
        if len > MAX_MESSAGE {
            return Err(Error::new(ErrorKind::InvalidData, "message is too large"));
        }
        let mut data = vec![0; len];
        self.read_exact(&mut data, timeout.min(Duration::from_secs(30)))?;
        Ok(data)
    }

    pub fn send(&self, data: &[u8]) -> io::Result<()> {
        if data.len() > MAX_MESSAGE {
            return Err(Error::new(ErrorKind::InvalidData, "message is too large"));
        }
        let mut message = (data.len() as u32).to_le_bytes().to_vec();
        message.extend_from_slice(data);
        let mut rest = message.as_slice();
        while !rest.is_empty() {
            let (at, len) = (rest.as_ptr(), rest.len().min(1 << 20) as u32);
            // SAFETY: `at..at+len` is inside `message`, which outlives the wait.
            let n = self.wait(Duration::from_secs(30), |h, o| unsafe {
                WriteFile(h, at, len, null_mut(), o)
            })?;
            if n == 0 {
                return Err(ErrorKind::BrokenPipe.into());
            }
            rest = &rest[n..];
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_single_owner_and_timeouts() {
        let name = format!(r"\\.\pipe\agent-render-test-{}", std::process::id());
        assert!(Pipe::connect(&name, Duration::ZERO).unwrap().is_none());
        let server = Pipe::listen(&name).unwrap();
        assert!(Pipe::listen(&name).is_err(), "a second daemon must not start");
        let timeout = server.accept(Duration::from_millis(30)).unwrap_err();
        assert_eq!(timeout.kind(), ErrorKind::TimedOut);

        for size in [0, 10, 3_000_000] {
            let client_name = name.clone();
            let client = std::thread::spawn(move || {
                let (c, _) = Pipe::connect(&client_name, Duration::from_secs(5)).unwrap().unwrap();
                c.send(&vec![7; size]).unwrap();
                c.receive(Duration::from_secs(5)).unwrap()
            });
            server.accept(Duration::from_secs(5)).unwrap();
            let busy = Pipe::connect(&name, Duration::from_millis(5));
            assert!(matches!(busy, Err(error) if error.kind() == ErrorKind::TimedOut));
            let data = server.receive(Duration::from_secs(5)).unwrap();
            assert_eq!(data.len(), size);
            server.send(b"done").unwrap();
            assert_eq!(client.join().unwrap(), b"done");
            server.disconnect();
        }
    }
}
