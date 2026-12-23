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
        const PIPE_BUSY: i32 = 231;
        let mut tries = 0;
        loop {
            match std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(path(name))
            {
                Ok(file) => return Ok(Box::new(file)),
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

#[cfg(unix)]
mod platform {
    use super::Stream;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};

    pub(crate) struct Listener(UnixListener, String);

    pub(crate) fn path(name: &str) -> String {
        let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".to_string());
        format!("{dir}/{name}.sock")
    }

    pub(super) fn bind(name: &str) -> std::io::Result<Listener> {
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
