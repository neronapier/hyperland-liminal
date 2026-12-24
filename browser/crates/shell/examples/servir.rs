//! A small server of files for the tests: `servir FOLDER PORT`. Only for this computer.
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().unwrap_or_else(|| ".".into()));
    let port = args.next().and_then(|p| p.parse().ok()).unwrap_or(8000);
    println!("http://{}/", serve(folder, port));
    loop {
        std::thread::park();
    }
}

/// A WebSocket that gives back what it is told. `galletas`, `adios` and `corta` are orders.
fn socket(key: &str, protocol: &str, cookies: &str, c: &mut TcpStream) -> Option<()> {
    let accept = lb_net::ws::accept(key);
    let head = format!(
        "HTTP/1.1 101 X\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n{protocol}Sec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    c.write_all(head.as_bytes()).ok()?;
    loop {
        let mut h = [0; 2];
        c.read_exact(&mut h).ok()?;
        let mut n = usize::from(h[1] & 127);
        if n > 125 {
            let mut b = vec![0; if n == 126 { 2 } else { 8 }];
            c.read_exact(&mut b).ok()?;
            n = b.iter().fold(0, |a, b| a << 8 | usize::from(*b));
        }
        let mut b = vec![0; n + 4];
        c.read_exact(&mut b).ok()?;
        let mask: Vec<u8> = b.drain(..4).collect();
        (b.iter_mut().zip(mask.iter().cycle())).for_each(|(b, m)| *b ^= m);
        match &b[..] {
            b"galletas" => b = cookies.into(),
            b"adios" => (h[0], b) = (0x88, b"\x0f\xa0hasta luego".into()),
            b"corta" => return None,
            _ => {}
        }
        let mut out = vec![h[0], 127];
        out.extend((b.len() as u64).to_be_bytes());
        if b.len() < 126 {
            out = vec![h[0], b.len() as u8];
        }
        out.extend(b);
        c.write_all(&out).ok()?;
        if h[0] & 15 == 8 {
            return None;
        }
    }
}

/// What the endless answer has managed to send.
static SENT: AtomicUsize = AtomicUsize::new(0);

/// Answers that come little by little: `gotas`, `sinfin`, `cuanto`, `cortada` and `sucesos`.
fn flows(path: &str, query: &str, last: &str, out: &mut TcpStream) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    let kind = if name == "sucesos" && query != "mal" {
        "text/event-stream"
    } else {
        "text/plain"
    };
    let head = format!(
        "HTTP/1.1 200 X\r\nContent-Type: {kind}\r\nCache-Control: no-store\r\nConnection: close\r\n"
    );
    let mut say = |t: &str| out.write_all(t.as_bytes()).and_then(|()| out.flush());
    let nap = || std::thread::sleep(Duration::from_millis(150));
    let r = match name {
        "gotas" => (1..=4).try_fold((), |(), n| {
            if n == 1 {
                say(&format!("{head}Transfer-Encoding: chunked\r\n\r\n"))?;
            }
            say(&format!("6\r\ngota {n}\r\n"))?;
            nap();
            say(if n == 4 { "0\r\n\r\n" } else { "" })
        }),
        "sinfin" => {
            SENT.store(0, Ordering::Relaxed);
            let piece = "x".repeat(64 << 10);
            say(&format!("{head}\r\n")).and_then(|()| {
                loop {
                    say(&piece)?;
                    SENT.fetch_add(piece.len(), Ordering::Relaxed);
                }
            })
        }
        "cuanto" => say(&format!("{head}\r\n{}", SENT.load(Ordering::Relaxed))),
        "cortada" => say(&format!("{head}Content-Length: 1000\r\n\r\nempieza")).map(|()| nap()),
        "sucesos" => say(&format!("{head}\r\nretry: 1\n\n")).and_then(|()| {
            nap();
            if last.is_empty() {
                say("id: 5\ndata: uno\ndata: dos\n\nevent: aviso\ndata: ñ\n\n")
            } else {
                say(&format!("data: sigue {last}\n\n"))
            }
        }),
        _ => return false,
    };
    // Whoever listens can go at any time.
    drop(r);
    true
}

/// The web of the project uses addresses from the root: it has to be served.
pub fn serve(folder: PathBuf, port: u16) -> std::net::SocketAddr {
    let l = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let at = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for c in l.incoming().map_while(Result::ok) {
            let folder = folder.clone();
            std::thread::spawn(move || {
                let mut out = c.try_clone().unwrap();
                // Without room for more than what is asked for: what follows is for whoever speaks next.
                let mut lines = BufReader::with_capacity(1, c).lines().map_while(Result::ok);
                while let Some(first) = lines.next() {
                    let mut cookies = String::new();
                    let mut last = String::new();
                    let mut key = String::new();
                    let mut protocol = String::new();
                    while let Some(l) = lines.next().filter(|l| !l.is_empty()) {
                        if let Some(c) = l.to_ascii_lowercase().strip_prefix("cookie:") {
                            cookies = c.trim().into();
                        }
                        let lower = l.to_ascii_lowercase();
                        if lower.starts_with("sec-websocket-key:") {
                            key = l["sec-websocket-key:".len()..].trim().into();
                        }
                        if lower.starts_with("sec-websocket-protocol:") {
                            protocol = format!("{l}\r\n");
                        }
                        if let Some(id) = l.to_ascii_lowercase().strip_prefix("last-event-id:") {
                            last = id.trim().into();
                        }
                    }
                    let path = first
                        .split(' ')
                        .nth(1)
                        .unwrap_or("/")
                        .trim_start_matches('/')
                        .to_string();
                    let (path, query) = path
                        .split_once('?')
                        .map_or((path.clone(), String::new()), |(p, q)| (p.into(), q.into()));
                    let path = if path.is_empty() {
                        "index.html".into()
                    } else {
                        path
                    };
                    if !key.is_empty() {
                        socket(&key, &protocol, &cookies, &mut out);
                        break;
                    }
                    if flows(&path, &query, &last, &mut out) {
                        break;
                    }
                    // What arrived with the request, told by a script of the answer.
                    let body = match path.ends_with("eco.html") {
                        true => Ok(format!(
                            "<script>parent.postMessage('eco {cookies}', '*')</script>"
                        )
                        .into_bytes()),
                        false => std::fs::read(folder.join(&path)),
                    };
                    let kind = match path.rsplit('.').next().unwrap_or_default() {
                        "html" => "text/html; charset=utf-8",
                        "css" => "text/css",
                        "js" => "text/javascript",
                        "json" => "application/json",
                        "mjs" => "text/javascript",
                        "svg" => "image/svg+xml",
                        "woff2" => "font/woff2",
                        "webp" => "image/webp",
                        "avif" => "image/avif",
                        "png" => "image/png",
                        "jpg" => "image/jpeg",
                        _ => "application/octet-stream",
                    };
                    let (status, body) = body.map_or((404, vec![]), |b| (200, b));
                    let more = match query.as_str() {
                        "solo" => "X-Frame-Options: DENY\r\n".to_string(),
                        q => q
                            .strip_prefix("ve=")
                            .map_or(String::new(), |to| format!("Location: {to}\r\n")),
                    };
                    let status = if more.starts_with("Loc") { 302 } else { status };
                    let head = format!(
                        "HTTP/1.1 {status} X\r\n{more}Content-Type: {kind}\r\nContent-Length: {}\r\n\r\n",
                        body.len()
                    );
                    if out
                        .write_all(head.as_bytes())
                        .and_then(|()| out.write_all(&body))
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
    });
    at
}
