//! Forwards files opened by a second process to the already-running editor.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const MAX_PATH_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    Activate,
    Open(PathBuf),
}

pub enum Start {
    Primary(Instance),
    Forwarded,
}

pub struct Instance {
    _lock: File,
    requests: Receiver<Request>,
    wake: Arc<Mutex<Option<eframe::egui::Context>>>,
}

impl Instance {
    pub fn start(paths: &[PathBuf]) -> io::Result<Start> {
        let lock_path = lock_path()
            .ok_or_else(|| io::Error::other("could not find an application config directory"))?;
        if let Some(parent) = lock_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut options = OpenOptions::new();
        options.create(true).read(true).write(true);
        #[cfg(unix)]
        options.mode(0o600);
        let lock = options.open(lock_path)?;
        match lock.try_lock() {
            Ok(()) => Self::primary(lock),
            Err(std::fs::TryLockError::Error(error)) => Err(error),
            Err(std::fs::TryLockError::WouldBlock) => match forward(paths) {
                Ok(()) => Ok(Start::Forwarded),
                Err(forward_error) => {
                    match lock.try_lock() {
                        Ok(()) => Self::primary(lock),
                        Err(std::fs::TryLockError::Error(error)) => Err(error),
                        Err(std::fs::TryLockError::WouldBlock) => Err(forward_error),
                    }
                }
            },
        }
    }

    fn primary(mut lock: File) -> io::Result<Start> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        lock.set_len(0)?;
        lock.write_all(port.to_string().as_bytes())?;
        lock.sync_all()?;

        let (tx, requests) = mpsc::channel();
        let wake = Arc::new(Mutex::new(None));
        let thread_wake = Arc::clone(&wake);
        thread::Builder::new()
            .name("markdown-writer-instance".into())
            .spawn(move || serve(listener, tx, thread_wake))?;

        Ok(Start::Primary(Self {
            _lock: lock,
            requests,
            wake,
        }))
    }

    pub fn set_waker(&self, ctx: &eframe::egui::Context) {
        *self.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(ctx.clone());
    }

    pub fn take_requests(&self) -> impl Iterator<Item = Request> + '_ {
        self.requests.try_iter()
    }
}

fn lock_path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("MDW_CONFIG_DIR") {
        return Some(PathBuf::from(dir).join("instance.lock"));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let dir = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Markdown Writer"))
    } else if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library/Application Support/Markdown Writer"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home.map(|h| h.join(".config")))
            .map(|c| c.join("markdown-writer"))
    }?;
    Some(dir.join("instance.lock"))
}

fn forward(paths: &[PathBuf]) -> io::Result<()> {
    let path = lock_path()
        .ok_or_else(|| io::Error::other("could not find an application config directory"))?;
    for _ in 0..40 {
        let port = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| s.parse::<u16>().ok());
        if let Some(port) = port {
            if let Ok(mut stream) = TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
                Duration::from_millis(250),
            ) {
                send_request(&mut stream, paths)?;
                return Ok(());
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "timed out forwarding the open request",
    ))
}

fn serve(
    listener: TcpListener,
    requests: mpsc::Sender<Request>,
    wake: Arc<Mutex<Option<eframe::egui::Context>>>,
) {
    for connection in listener.incoming() {
        let Ok(stream) = connection else {
            continue;
        };
        receive(stream, &requests, &wake);
    }
}

fn send_request(stream: &mut TcpStream, paths: &[PathBuf]) -> io::Result<()> {
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    if paths.is_empty() {
        stream.write_all(&0u32.to_be_bytes())?;
    } else {
        for path in paths {
            let absolute = if path.is_absolute() {
                path.clone()
            } else {
                std::env::current_dir()?.join(path)
            };
            let absolute = std::fs::canonicalize(&absolute).unwrap_or(absolute);
            let bytes = absolute.to_string_lossy();
            let bytes = bytes.as_bytes();
            if bytes.len() > MAX_PATH_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "file path is too long to forward",
                ));
            }
            stream.write_all(&(bytes.len() as u32).to_be_bytes())?;
            stream.write_all(bytes)?;
        }
    }
    stream.flush()
}

fn receive(
    mut stream: TcpStream,
    requests: &mpsc::Sender<Request>,
    wake: &Mutex<Option<eframe::egui::Context>>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    loop {
        let mut size = [0; 4];
        if let Err(error) = stream.read_exact(&mut size) {
            if error.kind() != io::ErrorKind::UnexpectedEof
                && error.kind() != io::ErrorKind::TimedOut
            {
                eprintln!("Could not receive an open request: {error}");
            }
            break;
        }
        let size = u32::from_be_bytes(size) as usize;
        let request = if size == 0 {
            Request::Activate
        } else if size <= MAX_PATH_BYTES {
            let mut bytes = vec![0; size];
            if stream.read_exact(&mut bytes).is_err() {
                break;
            }
            Request::Open(PathBuf::from(String::from_utf8_lossy(&bytes).into_owned()))
        } else {
            eprintln!("Ignored an open request with an oversized file path");
            break;
        };
        if requests.send(request).is_err() {
            return;
        }
        if let Some(ctx) = wake.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwards_paths_to_the_existing_instance() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        let wake = Mutex::new(None);
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            receive(stream, &tx, &wake);
        });

        let path = std::env::temp_dir().join("notes.md");
        let mut stream = TcpStream::connect(address).unwrap();
        send_request(&mut stream, std::slice::from_ref(&path)).unwrap();
        drop(stream);

        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            Request::Open(path)
        );
        server.join().unwrap();
    }
}
