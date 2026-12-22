//! Desktop utilities started from key binds, the bar and the lock screen.
use crate::util::*;
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

pub fn run(mut args: Vec<String>) -> Res<i32> {
    let cmd = args.remove(0);
    match (cmd.as_str(), args.first().map(String::as_str)) {
        ("music", Some("recognize")) => music(args.split_off(1)),
        ("record", _) => record(&args),
        ("emoji", mode) => emoji(mode.unwrap_or("type")),
        ("launch", _) => launch(&args),
        ("snip-search", _) => snip_search(),
        ("geoclue-agent", _) => geoclue_agent(),
        ("lock", Some("status")) => {
            println!("{}", battery(Path::new("/sys/class/power_supply")));
            Ok(0)
        }
        ("lock", Some("capslock")) => {
            let devices = output_json("hyprctl", &["devices", "-j"]).unwrap_or_default();
            let on = list(&devices["keyboards"]).any(|k| k["main"] == true && k["capsLock"] == true);
            println!("{}", if on { "Caps Lock active" } else { "" });
            Ok(0)
        }
        _ => Err("uso: liminal music recognize | lock status|capslock".into()),
    }
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn music(args: Vec<String>) -> Res<i32> {
    let mut a = Args(args);
    let interval = a.value(&["-i"])?.unwrap_or("2".into());
    let seconds: f64 = a.number(&["-t"], 30.0)?;
    let source = a.value(&["-s"])?.unwrap_or("monitor".into());
    if !a.0.is_empty() || which("songrec").is_none() {
        return Ok(1);
    }
    let device = match source.as_str() {
        "monitor" => output("pactl", &["get-default-sink"]).filter(|s| !s.is_empty()).map(|s| s + ".monitor"),
        "input" => output("pactl", &["get-default-source"]).filter(|s| !s.is_empty()),
        _ => {
            println!("Invalid source type");
            return Ok(1);
        }
    };
    let sources = output("pactl", &["list", "short", "sources"]).unwrap_or_default();
    let Some(device) = device.filter(|d| sources.contains(d.as_str())) else { return Ok(1) };

    let mut cmd = Command::new("songrec");
    cmd.args(["listen", "--audio-device", &device, "--request-interval", &interval, "--json", "--disable-mpris"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    // The shell stops us with a signal: songrec must not keep listening after that.
    // SAFETY: prctl is async-signal-safe and touches no memory of ours.
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        })
    };
    let mut child = cmd.spawn().map_err(|e| format!("songrec: {e}"))?;
    let pid = child.id() as i32;
    let wait = Duration::try_from_secs_f64(seconds).map_err(|e| e.to_string())?;
    // Killing songrec closes the pipe, which ends the loop below.
    std::thread::spawn(move || {
        std::thread::sleep(wait);
        signal(pid, libc::SIGTERM);
    });
    let found = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok)
        .find(|l| l.contains("\"matches\": [") || l.contains("\"matches\":["));
    signal(pid, libc::SIGTERM);
    let _ = child.wait();
    if let Some(l) = found {
        println!("{l}");
    }
    Ok(0)
}

fn record(args: &[String]) -> Res<i32> {
    let has = |f: &str| args.iter().any(|a| a == f);
    let known = ["--region", "--fullscreen", "--sound"];
    if let Some(bad) = args.iter().enumerate().find(|(i, a)| {
        !known.contains(&a.as_str()) && (*i == 0 || args[i - 1] != "--region")
    }) {
        return Err(format!("opción desconocida: {}\nuso: liminal record [--region \"X,Y WxH\"|--fullscreen] [--sound]", bad.1));
    }
    let mut region = None;
    if let Some(i) = args.iter().rposition(|a| a == "--region") {
        region = args.get(i + 1).cloned();
        if region.is_none() {
            notify("Recorder", "Recording cancelled", "No region specified for --region");
            return Ok(1);
        }
    }
    let running = pids_of("wf-recorder");
    if !running.is_empty() {
        notify("Recorder", "Recording Stopped", "Stopped");
        running.into_iter().for_each(|p| signal(p, libc::SIGTERM));
        return Ok(0);
    }
    let dir = match setting_str("screenRecord.savePath") {
        s if s.is_empty() => home().join("Videos"),
        s => expand(&s),
    };
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;

    let mut target = Vec::new();
    if has("--fullscreen") {
        let monitors = output_json("hyprctl", &["monitors", "-j"]).unwrap_or_default();
        let name = list(&monitors).find(|m| m["focused"] == true).and_then(|m| m["name"].as_str());
        target.extend(["-o".to_owned(), name.ok_or("no hay ningún monitor activo")?.to_owned()]);
    } else {
        region = region.filter(|r| !r.is_empty()).or_else(|| output("slurp", &[]));
        let Some(r) = region else {
            notify("Recorder", "Recording cancelled", "Selection was cancelled");
            return Ok(1);
        };
        target.extend(["--geometry".to_owned(), r]);
    }
    if has("--sound") {
        let sink = output("pactl", &["get-default-sink"]).filter(|s| !s.is_empty()).ok_or("no hay salida de audio")?;
        target.push(format!("--audio={sink}.monitor"));
    }
    let file = format!("recording_{}.mp4", now("%Y-%m-%d_%H.%M.%S"));
    notify("Recorder", "Starting recording", &file);
    let error = Command::new("wf-recorder")
        .args(["--pixel-format", "yuv420p", "-f", &format!("./{file}"), "-t"])
        .args(target)
        .current_dir(dir)
        .exec();
    Err(format!("wf-recorder: {error}"))
}

fn emoji(mode: &str) -> Res<i32> {
    if !["type", "copy", "both"].contains(&mode) {
        println!("Usage: liminal emoji [type|copy|both]");
        return Ok(1);
    }
    let file = shell_dir().join("assets/emojis.txt");
    let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let data = text.split_once("### DATA ###\n").map_or(text.as_str(), |t| t.1);
    let mut child = Command::new("fuzzel")
        .args(["--match-mode", "fzf", "--dmenu"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("fuzzel: {e}"))?;
    child.stdin.take().unwrap().write_all(data.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Ok(out.status.code().unwrap_or(1));
    }
    let line = String::from_utf8_lossy(&out.stdout);
    let emoji = line.trim_end_matches('\n').split(' ').next().unwrap_or("");
    let typed = mode != "copy" && quiet("wtype", &[emoji]);
    let ok = if typed && mode == "type" { true } else { quiet("wl-copy", &[emoji]) };
    Ok(if ok { 0 } else { 1 })
}

/// Starts the first command that is installed. Each one is a command line such as
/// `kitty -1 nvim` or `command -v nvim && kitty -1 nvim`. They are written by the user, so
/// whatever needs a shell (pipes, `;`, builtins…) goes to one.
fn launch(commands: &[String]) -> Res<i32> {
    for line in commands.iter().filter(|c| !c.trim().is_empty()) {
        let installed = |c: &String| if c.contains('/') { is_exec(Path::new(c)) } else { which(c).is_some() };
        let steps = parse(line).unwrap_or_default();
        if let Some((last, checks)) = steps.split_last()
            && checks.iter().all(|s| s.len() == 3 && s[0] == "command" && s[1] == "-v")
        {
            if checks.iter().all(|s| installed(&s[2])) && installed(&last[0]) {
                let args: Vec<&str> = last[1..].iter().map(String::as_str).collect();
                detach(&last[0], &args);
                return Ok(0);
            }
            if !checks.is_empty() {
                continue;
            }
        }
        let first = line.split_whitespace().next().unwrap_or_default();
        if quiet("sh", &["-c", &format!("command -v {first}")]) {
            detach("sh", &["-c", line]);
            return Ok(0);
        }
    }
    eprintln!("liminal launch: ningún programa disponible");
    Ok(0)
}

/// Splits a command line joined with `&&` into words, with quotes, `~`, `$VAR` and `${VAR}`.
/// None if it uses anything else from the shell language.
fn parse(line: &str) -> Option<Vec<Vec<String>>> {
    let mut steps = vec![vec![]];
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\'' | '"' if quote.is_none() => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            _ if quote == Some(c) => quote = None,
            '$' if quote != Some('\'') => {
                let braces = it.next_if_eq(&'{').is_some();
                let mut name = String::new();
                while let Some(n) = it.next_if(|n| n.is_ascii_alphanumeric() || *n == '_') {
                    name.push(n);
                }
                if name.is_empty() || braces && it.next() != Some('}') {
                    return None;
                }
                word.get_or_insert_default().push_str(&std::env::var(name).unwrap_or_default());
            }
            '\\' if quote != Some('\'') => word.get_or_insert_default().push(it.next()?),
            _ if quote.is_some() => word.get_or_insert_default().push(c),
            '~' if word.is_none() && it.peek().is_none_or(|n| *n == '/' || n.is_whitespace()) => {
                word = Some(home().to_string_lossy().into_owned());
            }
            _ if c.is_whitespace() => steps.last_mut()?.extend(word.take()),
            '&' if it.next_if_eq(&'&').is_some() => {
                steps.last_mut()?.extend(word.take());
                steps.push(vec![]);
            }
            '&' | '|' | ';' | '<' | '>' | '(' | ')' | '`' | '*' | '?' | '#' => return None,
            _ => word.get_or_insert_default().push(c),
        }
    }
    steps.last_mut()?.extend(word);
    (quote.is_none() && steps.iter().all(|s| !s.is_empty())).then_some(steps)
}

fn snip_search() -> Res<i32> {
    let Some(region) = output("slurp", &[]) else { return Ok(1) };
    let shot = Command::new("grim").args(["-g", &region, "-"]).output().map_err(|e| format!("grim: {e}"))?;
    if !shot.status.success() {
        return Err("grim no pudo capturar la pantalla".into());
    }
    let link = upload("https://uguu.se/upload", &shot.stdout)?;
    detach("xdg-open", &[&format!("https://lens.google.com/uploadbyurl?url={link}")]);
    Ok(0)
}

fn upload(url: &str, png: &[u8]) -> Res<String> {
    let edge = format!("liminal{:016x}", random(usize::MAX));
    let head = format!("--{edge}\r\nContent-Disposition: form-data; name=\"files[]\"; filename=\"image.png\"\r\nContent-Type: image/png\r\n\r\n");
    let body = [head.as_bytes(), png, format!("\r\n--{edge}--\r\n").as_bytes()].concat();
    let mut res = http(60).post(url).header("Content-Type", format!("multipart/form-data; boundary={edge}")).send(&body[..]).map_err(net)?;
    let v: Value = res.body_mut().read_json().map_err(net)?;
    v["files"][0]["url"].as_str().map(str::to_owned).ok_or_else(|| "uguu.se no devolvió el enlace".into())
}

fn geoclue_agent() -> Res<i32> {
    const AGENT: &str = "geoclue-2.0/demos/agent";
    if processes().iter().any(|p| p.2.join(" ").contains(AGENT)) {
        println!("GeoClue agent is already running.");
        return Ok(0);
    }
    for path in ["/usr/libexec", "/usr/lib"].map(|d| format!("{d}/{AGENT}")) {
        if is_exec(Path::new(&path)) {
            println!("Starting GeoClue agent from: {path}");
            detach(&path, &[]);
            return Ok(0);
        }
    }
    println!("GeoClue agent not found in known paths.\nPlease install GeoClue.");
    Ok(1)
}

/// Text for the lock screen; empty without a battery.
fn battery(supplies: &Path) -> String {
    let mut all: Vec<_> = fs::read_dir(supplies).into_iter().flatten().flatten().map(|e| e.path()).collect();
    all.sort();
    let Some(bat) = all.iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().contains("BAT")) && p.join("uevent").is_file())
    else {
        return String::new();
    };
    let read = |f: &str| fs::read_to_string(bat.join(f)).unwrap_or_default().trim().to_owned();
    let level = read("capacity");
    if read("status") == "Charging" { format!("(+) {level}%") } else { format!("{level}% remaining") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Read, net::TcpListener};

    #[test]
    fn command_lines() {
        // SAFETY: no other test reads this variable.
        unsafe { std::env::set_var("LIMINAL_PRUEBA", "a b") };
        let words = |l: &str| parse(l).map(|s| s.iter().map(|w| w.join("|")).collect::<Vec<_>>());
        assert_eq!(words("kitty -1 nvim").unwrap(), ["kitty|-1|nvim"]);
        assert_eq!(words("command -v nvim && kitty -1 'a  b'").unwrap(), ["command|-v|nvim", "kitty|-1|a  b"]);
        assert_eq!(words(r#"x $LIMINAL_PRUEBA/${LIMINAL_PRUEBA} '$X' "" a\ b"#).unwrap(), ["x|a b/a b|$X||a b"]);
        assert_eq!(words("qs -p ~/x a~").unwrap(), [format!("qs|-p|{}/x|a~", home().display())]);
        for bad in ["a | b", "a; b", "a &", "$(x)", "`x`", "a 'b", "&& a", "a > b"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn battery_text() {
        let dir = std::env::temp_dir().join(format!("liminal-bat-{}", std::process::id()));
        assert_eq!(battery(&dir), "");
        for (d, status, level) in [("AC", "", ""), ("BAT0", "Charging", "80"), ("hidpp_0", "Discharging", "5")] {
            fs::create_dir_all(dir.join(d)).unwrap();
            for (f, v) in [("uevent", ""), ("status", status), ("capacity", level)] {
                fs::write(dir.join(d).join(f), format!("{v}\n")).unwrap();
            }
        }
        assert_eq!(battery(&dir), "(+) 80%");
        fs::write(dir.join("BAT0/status"), "Discharging\n").unwrap();
        assert_eq!(battery(&dir), "80% remaining");
        fs::remove_dir_all(&dir).unwrap();
    }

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
            write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            String::from_utf8_lossy(&got).into_owned()
        });
        assert_eq!(upload(&url, b"PNGDATA").unwrap(), "https://ejemplo.test/a.png");
        let seen = seen.join().unwrap();
        assert!(seen.contains("name=\"files[]\"; filename=\"image.png\"\r\nContent-Type: image/png\r\n\r\nPNGDATA\r\n--liminal"));
    }
}
