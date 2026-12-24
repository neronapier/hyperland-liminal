//! A small server of files for the tests: `servir FOLDER PORT`. Only for this computer.
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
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

/// The web of the project uses addresses from the root: it has to be served.
pub fn serve(folder: PathBuf, port: u16) -> std::net::SocketAddr {
    let l = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let at = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for c in l.incoming().map_while(Result::ok) {
            let folder = folder.clone();
            std::thread::spawn(move || {
                let mut out = c.try_clone().unwrap();
                let mut lines = BufReader::new(c).lines().map_while(Result::ok);
                while let Some(first) = lines.next() {
                    let mut cookies = String::new();
                    while let Some(l) = lines.next().filter(|l| !l.is_empty()) {
                        if let Some(c) = l.to_ascii_lowercase().strip_prefix("cookie:") {
                            cookies = c.trim().into();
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
