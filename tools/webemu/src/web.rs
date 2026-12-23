//! `serve`: the page on 127.0.0.1, and a relay that lets other programs send
//! commands to the radio running in it.  The page asks for the next command
//! with GET /next and answers with POST /reply; a program POSTs one line to
//! /cmd and gets the text it printed.
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Default, Clone)]
pub struct Images {
    pub app: Option<Vec<u8>>,
    pub eeprom: Option<Vec<u8>>,
    pub bootloader: Option<Vec<u8>>,
}

#[derive(Default)]
struct Relay {
    waiting: VecDeque<(u64, String)>,
    replies: Vec<(u64, bool, Vec<u8>)>,
    next_id: u64,
}

struct Server {
    port: u16,
    images: Images,
    web: PathBuf,
    wasm: PathBuf,
    relay: Mutex<Relay>,
    changed: Condvar,
}

pub fn serve(port: u16, images: &Images, seconds: f64) -> std::io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let wasm = root.join("target/wasm32-unknown-unknown/release/ra89remu.wasm");
    if !wasm.exists() {
        return Err(std::io::Error::other("build the page's code first: cargo build --release --target wasm32-unknown-unknown --lib"));
    }
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let port = listener.local_addr()?.port();
    eprintln!("radio at http://127.0.0.1:{port}/");
    let server = Arc::new(Server {
        port, images: images.clone(), web: root.join("web"), wasm, relay: Default::default(), changed: Condvar::new(),
    });
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let server = server.clone();
            std::thread::spawn(move || {
                let _ = server.handle(stream);
            });
        }
    });
    let started = Instant::now();
    while started.elapsed().as_secs_f64() < seconds {
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

impl Server {
    fn handle(&self, stream: TcpStream) -> std::io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let mut words = line.split_whitespace();
        let (method, path) = (words.next().unwrap_or("").to_string(), words.next().unwrap_or("").to_string());
        let (mut length, mut host, mut origin) = (0usize, String::new(), None);
        let (mut id, mut failed) = (0u64, false);
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
                break;
            }
            if let Some((name, value)) = header.split_once(':') {
                let value = value.trim();
                match name.to_ascii_lowercase().as_str() {
                    "content-length" => length = value.parse().unwrap_or(0),
                    "host" => host = value.to_string(),
                    "origin" => origin = Some(value.to_string()),
                    "x-command" => id = value.parse().unwrap_or(0),
                    "x-failed" => failed = value == "1",
                    _ => {}
                }
            }
        }
        let mut stream = stream;
        // Only this page and local programs: another web site open in the
        // same browser must not reach the radio, by name (DNS rebinding) or
        // by a cross-origin request.
        let ours = [format!("127.0.0.1:{}", self.port), format!("localhost:{}", self.port)];
        if !ours.contains(&host) || origin.is_some_and(|o| !ours.iter().any(|h| o == format!("http://{h}"))) {
            return reply(&mut stream, "403 Forbidden", "text/plain", b"", &[]);
        }
        let mut body = vec![0; length.min(1 << 20)];
        reader.read_exact(&mut body)?;
        match (method.as_str(), path.split('?').next().unwrap_or("")) {
            ("POST", "/cmd") => self.command(&mut stream, String::from_utf8_lossy(&body).trim()),
            ("GET", "/next") => self.next(&mut stream),
            ("POST", "/reply") => {
                self.relay.lock().unwrap().replies.push((id, failed, body));
                self.changed.notify_all();
                reply(&mut stream, "204 No Content", "text/plain", b"", &[])
            }
            ("GET", path) => self.file(&mut stream, path),
            _ => reply(&mut stream, "405 Method Not Allowed", "text/plain", b"", &[]),
        }
    }

    fn command(&self, stream: &mut TcpStream, line: &str) -> std::io::Result<()> {
        let mut relay = self.relay.lock().unwrap();
        relay.next_id += 1;
        let id = relay.next_id;
        relay.waiting.push_back((id, line.to_string()));
        self.changed.notify_all();
        let (mut relay, _) = self
            .changed
            .wait_timeout_while(relay, Duration::from_secs(60), |r| !r.replies.iter().any(|x| x.0 == id))
            .unwrap();
        match relay.replies.iter().position(|x| x.0 == id) {
            Some(k) => {
                let (_, failed, text) = relay.replies.remove(k);
                let status = if failed { "400 Bad Request" } else { "200 OK" };
                reply(stream, status, "text/plain; charset=utf-8", &text, &[])
            }
            None => {
                relay.waiting.retain(|x| x.0 != id);
                reply(stream, "504 Gateway Timeout", "text/plain", b"no page answered; is the radio open in a browser?\n", &[])
            }
        }
    }

    fn next(&self, stream: &mut TcpStream) -> std::io::Result<()> {
        let relay = self.relay.lock().unwrap();
        let (mut relay, _) = self.changed.wait_timeout_while(relay, Duration::from_secs(20), |r| r.waiting.is_empty()).unwrap();
        match relay.waiting.pop_front() {
            Some((id, line)) => reply(stream, "200 OK", "text/plain", line.as_bytes(), &[("X-Command", id.to_string())]),
            None => reply(stream, "204 No Content", "text/plain", b"", &[]),
        }
    }

    fn file(&self, stream: &mut TcpStream, path: &str) -> std::io::Result<()> {
        let image = |i: &Option<Vec<u8>>| i.clone().ok_or(std::io::ErrorKind::NotFound.into());
        let (kind, data): (&str, std::io::Result<Vec<u8>>) = match path {
            "/" | "/index.html" => ("text/html; charset=utf-8", std::fs::read(self.web.join("index.html"))),
            "/main.js" | "/worker.js" | "/face.js" => ("text/javascript", std::fs::read(self.web.join(&path[1..]))),
            "/style.css" => ("text/css", std::fs::read(self.web.join("style.css"))),
            "/ra89remu.wasm" => ("application/wasm", std::fs::read(&self.wasm)),
            "/app.bin" => ("application/octet-stream", image(&self.images.app)),
            "/eeprom.bin" => ("application/octet-stream", image(&self.images.eeprom)),
            "/bootloader.bin" => ("application/octet-stream", image(&self.images.bootloader)),
            // tells the page that commands may come
            "/bridge" => ("text/plain", Ok(b"ra89r-emu".to_vec())),
            _ => ("text/plain", Err(std::io::ErrorKind::NotFound.into())),
        };
        match data {
            Ok(data) => reply(stream, "200 OK", kind, &data, &[]),
            Err(_) => reply(stream, "404 Not Found", "text/plain", b"", &[]),
        }
    }
}

fn reply(stream: &mut TcpStream, status: &str, kind: &str, body: &[u8], extra: &[(&str, String)]) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n", body.len());
    for (name, value) in extra {
        head += &format!("{name}: {value}\r\n");
    }
    head += "\r\n";
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)
}
