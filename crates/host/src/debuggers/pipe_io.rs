//! The control pipe's transport: a named pipe on Windows, a Unix socket elsewhere. Only the user who started the program
//! can open either, and only from this computer.

use std::io::{Read, Write};

pub(crate) const DEFAULT_NAME: &str = "rcdd";

pub(crate) trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

/// The names tried when none is asked for.
fn candidates(name: Option<&str>) -> Vec<String> {
    match name {
        Some(name) => vec![name.to_string()],
        None => std::iter::once(DEFAULT_NAME.to_string())
            .chain((1..=9).map(|n| format!("{DEFAULT_NAME}_{n}")))
            .collect(),
    }
}

#[cfg(windows)]
mod platform {
    use super::Stream;
    use interprocess::local_socket::traits::Listener as _;
    use interprocess::local_socket::{GenericNamespaced, ListenerOptions, ToNsName};
    use interprocess::os::windows::local_socket::ListenerOptionsExt;
    use interprocess::os::windows::security_descriptor::SecurityDescriptor;

    pub(crate) struct Listener(interprocess::local_socket::Listener);

    pub(crate) fn path(name: &str) -> String {
        format!(r"\\.\pipe\{name}")
    }

    pub(super) fn bind(name: &str) -> std::io::Result<Listener> {
        // Full access for the object's owner and nobody else; the library rejects remote clients by default.
        let only_owner =
            widestring::U16CString::from_str("D:P(A;;GA;;;OW)").map_err(std::io::Error::other)?;
        let options = ListenerOptions::new()
            .name(name.to_ns_name::<GenericNamespaced>()?)
            .security_descriptor(SecurityDescriptor::deserialize(&only_owner)?);
        options.create_sync().map(Listener)
    }

    impl Listener {
        pub(crate) fn accept(&self) -> std::io::Result<Box<dyn Stream>> {
            Ok(Box::new(self.0.accept()?))
        }
    }

    pub(crate) fn connect(name: &str) -> std::io::Result<Box<dyn Stream>> {
        use std::os::windows::fs::OpenOptionsExt;
        const PIPE_BUSY: i32 = 231;
        // the server may learn who we are, never act as us
        const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
        let mut tries = 0;
        loop {
            match std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .security_qos_flags(SECURITY_IDENTIFICATION)
                .open(path(name))
            {
                Ok(file) => {
                    // somebody else can take the name first: nothing is sent to a pipe that is not ours
                    if !super::owner::is_ours(&file)? {
                        return Err(std::io::Error::other("the pipe belongs to another user"));
                    }
                    return Ok(Box::new(file));
                }
                // another client is being served
                Err(e) if e.raw_os_error() == Some(PIPE_BUSY) && tries < 600 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                Err(e) => return Err(e),
            }
        }
    }
}

/// Whether the other end of a pipe was made by the user we are.
#[cfg(windows)]
mod owner {
    use std::io::{Error, Result};
    use std::os::windows::io::AsRawHandle;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, LocalFree};
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
    use windows_sys::Win32::Security::{
        EqualSid, GetTokenInformation, OWNER_SECURITY_INFORMATION, TOKEN_OWNER, TOKEN_QUERY,
        TokenOwner,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    pub(super) fn is_ours(pipe: &std::fs::File) -> Result<bool> {
        // SAFETY: the handles are ours and open for the calls; the buffers outlive the pointers into them, and the
        // descriptor the system allocates is freed once, after its owner was compared.
        unsafe {
            let mut owner = null_mut();
            let mut descriptor = null_mut();
            let status = GetSecurityInfo(
                pipe.as_raw_handle(),
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                null_mut(),
                null_mut(),
                &mut descriptor,
            );
            if status != ERROR_SUCCESS {
                return Err(Error::from_raw_os_error(status as i32));
            }
            // the owner new objects of this process get (the user, or Administrators when elevated)
            let mut token = null_mut();
            let mut buffer = [0u64; 32];
            let mut used = 0;
            let read = OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0
                && GetTokenInformation(
                    token,
                    TokenOwner,
                    buffer.as_mut_ptr().cast(),
                    std::mem::size_of_val(&buffer) as u32,
                    &mut used,
                ) != 0;
            let result = if read {
                let ours = &*buffer.as_ptr().cast::<TOKEN_OWNER>();
                Ok(EqualSid(owner, ours.Owner) != 0)
            } else {
                Err(Error::last_os_error())
            };
            if !token.is_null() {
                CloseHandle(token);
            }
            LocalFree(descriptor);
            result
        }
    }
}

#[cfg(unix)]
mod platform {
    use super::Stream;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};

    pub(crate) struct Listener(UnixListener, String);

    /// The user's runtime directory, else a directory of our own in `/tmp`.
    fn dir() -> String {
        std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| {
            // SAFETY: `getuid` takes nothing and cannot fail.
            format!("/tmp/rcdd-{}", unsafe { libc::getuid() })
        })
    }

    pub(crate) fn path(name: &str) -> String {
        format!("{}/{name}.sock", dir())
    }

    /// The directory holds nobody's socket but ours: a real directory, owned by us, closed to everybody else.
    fn private_dir() -> std::io::Result<()> {
        let dir = dir();
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let found = std::fs::symlink_metadata(&dir)?;
        // SAFETY: as above.
        let ours = found.uid() == unsafe { libc::getuid() };
        if !found.is_dir() || !ours || found.mode() & 0o077 != 0 {
            return Err(std::io::Error::other(format!(
                "{dir} is not a directory only you can use"
            )));
        }
        Ok(())
    }

    pub(super) fn bind(name: &str) -> std::io::Result<Listener> {
        private_dir()?;
        let path = path(name);
        // a socket file nobody answers on is left over from a program that died
        if std::fs::metadata(&path).is_ok() && UnixStream::connect(&path).is_err() {
            std::fs::remove_file(&path)?;
        }
        let listener = UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Listener(listener, path))
    }

    impl Listener {
        pub(crate) fn accept(&self) -> std::io::Result<Box<dyn Stream>> {
            Ok(Box::new(self.0.accept()?.0))
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.1);
        }
    }

    pub(crate) fn connect(name: &str) -> std::io::Result<Box<dyn Stream>> {
        private_dir()?;
        Ok(Box::new(UnixStream::connect(path(name))?))
    }
}

pub(crate) use platform::{Listener, connect, path};

/// Listens on `name`, or on the first free of `rcdd`, `rcdd_1` ... `rcdd_9`.
pub(crate) fn listen(name: Option<&str>) -> Result<(Listener, String), String> {
    let mut last = String::new();
    for name in candidates(name) {
        match platform::bind(&name) {
            Ok(listener) => return Ok((listener, name)),
            Err(e) => last = format!("{}: {e}", path(&name)),
        }
    }
    Err(format!("cannot listen on {last}"))
}
