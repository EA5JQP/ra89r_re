//! The console of USART1 as a TCP port or a PTY, for other programs to talk
//! to.  The radio runs in real time while one of these is open.
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

pub trait Port {
    /// Bytes that have arrived; does not block.
    fn receive(&mut self, out: &mut Vec<u8>);
    fn send(&mut self, bytes: &[u8]);
}

/// One client at a time on 127.0.0.1.
pub struct Tcp {
    listener: TcpListener,
    client: Option<TcpStream>,
}

impl Tcp {
    pub fn open(port: u16) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        listener.set_nonblocking(true)?;
        eprintln!("console on tcp port {}", listener.local_addr()?.port());
        Ok(Tcp { listener, client: None })
    }
}

impl Port for Tcp {
    fn receive(&mut self, out: &mut Vec<u8>) {
        if let Ok((stream, _)) = self.listener.accept() {
            if stream.set_nonblocking(true).is_ok() {
                self.client = Some(stream);
            }
        }
        let Some(client) = &mut self.client else { return };
        let mut buffer = [0; 1024];
        match client.read(&mut buffer) {
            Ok(0) => self.client = None,
            Ok(n) => out.extend(&buffer[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_) => self.client = None,
        }
    }
    fn send(&mut self, bytes: &[u8]) {
        if let Some(client) = &mut self.client {
            // a client that has stopped reading loses output, like a cable
            let _ = client.write(bytes);
        }
    }
}

#[cfg(target_os = "linux")]
pub use pty::Pty;

#[cfg(target_os = "linux")]
mod pty {
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::fs::File;
    use std::io::{Error, ErrorKind, Read, Result, Write};
    use std::os::fd::FromRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};

    const O_RDWR: c_int = 2;
    const O_NOCTTY: c_int = 0o400;
    const O_NONBLOCK: c_int = 0o4000;

    extern "C" {
        fn posix_openpt(flags: c_int) -> c_int;
        fn grantpt(fd: c_int) -> c_int;
        fn unlockpt(fd: c_int) -> c_int;
        fn ptsname(fd: c_int) -> *const c_char;
        fn fcntl(fd: c_int, command: c_int, argument: c_int) -> c_int;
        fn tcgetattr(fd: c_int, termios: *mut c_void) -> c_int;
        fn tcsetattr(fd: c_int, when: c_int, termios: *const c_void) -> c_int;
        fn cfmakeraw(termios: *mut c_void);
    }

    pub struct Pty {
        master: File,
        _slave: File, // held open so the master survives clients coming and going
        link: PathBuf,
    }

    impl Pty {
        /// A new terminal, with a symbolic link to it at `link`.
        pub fn open(link: &str) -> Result<Self> {
            // SAFETY: plain libc calls on a descriptor this function owns;
            // the termios buffer is larger than glibc's struct.
            let (master, name) = unsafe {
                let fd = posix_openpt(O_RDWR | O_NOCTTY);
                if fd < 0 || grantpt(fd) != 0 || unlockpt(fd) != 0 || fcntl(fd, 4 /* F_SETFL */, O_RDWR | O_NONBLOCK) != 0 {
                    return Err(Error::last_os_error());
                }
                (File::from_raw_fd(fd), CStr::from_ptr(ptsname(fd)).to_string_lossy().into_owned())
            };
            let slave = std::fs::OpenOptions::new().read(true).write(true).custom_flags(O_NOCTTY).open(&name)?;
            // SAFETY: as above.
            unsafe {
                let fd = std::os::fd::AsRawFd::as_raw_fd(&slave);
                let mut termios = [0u64; 32];
                let p = termios.as_mut_ptr() as *mut c_void;
                if tcgetattr(fd, p) != 0 {
                    return Err(Error::last_os_error());
                }
                cfmakeraw(p);
                tcsetattr(fd, 0, p);
            }
            let link = Path::new(link).to_path_buf();
            if link.is_symlink() {
                std::fs::remove_file(&link)?; // left by an earlier run; never a real file
            }
            std::os::unix::fs::symlink(&name, &link)?;
            eprintln!("console on {} ({name})", link.display());
            Ok(Pty { master, _slave: slave, link })
        }
    }

    impl Drop for Pty {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.link);
        }
    }

    impl super::Port for Pty {
        fn receive(&mut self, out: &mut Vec<u8>) {
            let mut buffer = [0; 1024];
            match self.master.read(&mut buffer) {
                Ok(n) => out.extend(&buffer[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => {}
            }
        }
        fn send(&mut self, bytes: &[u8]) {
            let _ = self.master.write(bytes);
        }
    }
}
