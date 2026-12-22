//! `snip-search`: searches a region of the screen in Google Lens.
use crate::{cli::Command, util::*};
use serde_json::Value;
use std::{process::Stdio, time::Duration};

pub const COMMANDS: &[Command] = &[Command {
    name: "snip-search",
    about: "Busca una zona de la pantalla en Google Lens; la sube a uguu.se, que es público",
    needs: &["slurp", "grim", "xdg-open"],
    notify: true,
    run: |_| snip_search(),
    ..Command::BASE
}];

fn snip_search() -> Res<i32> {
    let Some(region) = chosen("slurp", &[]) else { return Ok(1) };
    let shot = {
        let mut grim = std::process::Command::new("grim");
        run_for(Duration::from_secs(15), grim.args(["-g", &region, "-"]).stdout(Stdio::piped()))?
    };
    if !shot.status.success() {
        return Err("grim no pudo capturar la pantalla".into());
    }
    let link = upload("https://uguu.se/upload", &shot.stdout)?;
    detach("xdg-open", &[&format!("https://lens.google.com/uploadbyurl?url={link}")]);
    Ok(0)
}

fn upload(url: &str, png: &[u8]) -> Res<String> {
    let edge = format!("liminal{:016x}", random(usize::MAX));
    let head = format!(
        "--{edge}\r\nContent-Disposition: form-data; name=\"files[]\"; filename=\"image.png\"\r\nContent-Type: image/png\r\n\r\n"
    );
    let body = [head.as_bytes(), png, format!("\r\n--{edge}--\r\n").as_bytes()].concat();
    let mut res = http(60)
        .post(url)
        .header("Content-Type", format!("multipart/form-data; boundary={edge}"))
        .send(&body[..])
        .map_err(net(url))?;
    let v: Value = read_answer(url, res.body_mut())?;
    v["files"][0]["url"].as_str().map(str::to_owned).ok_or_else(|| "uguu.se no devolvió el enlace".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    #[test]
    fn uploads_as_a_form() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/upload", server.local_addr().unwrap());
        let seen = std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            let (mut got, mut buf) = (Vec::new(), [0; 4096]);
            while !got.ends_with(b"--\r\n") {
                let n = s.read(&mut buf).unwrap();
                got.extend(&buf[..n]);
            }
            let body = r#"{"files":[{"url":"https://ejemplo.test/a.png"}]}"#;
            write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len())
                .unwrap();
            String::from_utf8_lossy(&got).into_owned()
        });
        assert_eq!(upload(&url, b"PNGDATA").unwrap(), "https://ejemplo.test/a.png");
        let seen = seen.join().unwrap();
        assert!(seen.contains("name=\"files[]\"; filename=\"image.png\"\r\nContent-Type: image/png\r\n\r\nPNGDATA\r\n--liminal"));
    }
}
