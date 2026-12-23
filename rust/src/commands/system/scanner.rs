//! Scanners, with SANE: those of the network and of USB without drivers through eSCL and WSD (sane-airscan), and
//! the old ones with the drivers that SANE brings.
use crate::{
    cli::{Args, Command, opt},
    util::*,
};
use serde_json::{Value, json};
use std::{fs, io::Read, os::unix::process::CommandExt, path::PathBuf, process::Stdio, time::Duration};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system scanner",
        about: "Escáneres conectados o en la red, en JSON; tarda unos segundos",
        run: |_| find(),
        ..Command::BASE
    },
    Command {
        name: "system scanner options",
        args: "<escáner>",
        about: "Lo que admite un escáner: color, resolución, origen y tamaño, en JSON",
        needs: &["scanimage"],
        run: |a| options(&a.rest[0]),
        ..Command::BASE
    },
    Command {
        name: "system scanner scan",
        args: "<escáner>",
        about: "Escanea una página; escribe el progreso y al final el archivo, en JSON, una línea cada vez",
        options: &[
            opt(&["--mode"], "<modo>", "uno de los de «options»"),
            opt(&["--source"], "<origen>", "uno de los de «options»"),
            opt(&["--resolution"], "<ppp>", ""),
            opt(&["--size"], "<ancho>x<alto>", "en milímetros"),
        ],
        needs: &["scanimage"],
        run: scan,
        ..Command::BASE
    },
    Command {
        name: "system scanner save",
        args: "<pdf|jpg|png> <ppp[,ppp...]> <página...>",
        about: "Guarda las páginas en Documentos, juntas en un PDF o cada una en su imagen, y escribe la primera. La resolución, una para todas o una por página",
        needs: &["magick"],
        run: |a| save(&a.rest[0], &a.rest[1], &a.rest[2..]),
        ..Command::BASE
    },
    Command {
        name: "system scanner forget",
        about: "Borra las páginas que no se han guardado",
        run: |_| {
            let _ = fs::remove_dir_all(pages());
            Ok(0)
        },
        ..Command::BASE
    },
];

fn pages() -> PathBuf {
    cache().join("liminal/scanner")
}

fn tool(args: &[&str]) -> std::process::Command {
    let mut c = std::process::Command::new("scanimage");
    c.args(args).env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}

fn find() -> Res<i32> {
    if which("scanimage").is_none() {
        return answer(&json!({"installed": false, "scanners": []}));
    }
    let out = run_for(Duration::from_secs(45), &mut tool(&["-f", "%d\t%v\t%m\t%t%n"]))?;
    let all: Vec<Value> = String::from_utf8_lossy(&out.stdout).lines().filter_map(scanner).collect();
    // The same one may answer in several ways: the one without drivers is left.
    let mut one: Vec<Value> = vec![];
    for s in all {
        let same = |o: &Value| o["name"] == s["name"] && o["id"].as_str().is_some_and(|i| i.starts_with("airscan:"));
        if !one.iter().any(same) {
            one.push(s);
        }
    }
    answer(&json!({"installed": true, "scanners": one}))
}

fn scanner(line: &str) -> Option<Value> {
    let f: Vec<&str> = line.split('\t').collect();
    let [id, maker, model, _] = f[..] else { return None };
    // Cameras are not scanners.
    if id.is_empty() || id.starts_with("v4l:") {
        return None;
    }
    let maker = if ["eSCL", "WSD", "Noname"].contains(&maker) { "" } else { maker };
    let model = model.replace('_', " ");
    let name = if model.to_lowercase().starts_with(&maker.to_lowercase()) { model } else { format!("{maker} {model}") };
    Some(
        json!({"id": id, "name": name.trim(), "network": id.starts_with("airscan:") || id.contains(":net") || id.contains("ip=")}),
    )
}

fn options(device: &str) -> Res<i32> {
    let out = run_for(Duration::from_secs(40), &mut tool(&["-A", "-d", device]))?;
    let text = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() && !text.contains("--") {
        return Err(why(&String::from_utf8_lossy(&out.stderr)));
    }
    answer(&read_options(&text))
}

/// Lines such as `    --resolution 75|150|300dpi [150]`. What is `inactive` cannot be used.
fn read_options(text: &str) -> Value {
    let line = |name: &str| {
        let l = text.lines().map(str::trim).find(|l| l.split(' ').next() == Some(name))?;
        let (values, default) = l[name.len()..].trim().rsplit_once(" [")?;
        let default = default.trim_end_matches(']').to_owned();
        (!["inactive", "read-only"].iter().any(|w| default.contains(w))).then(|| (values.trim().to_owned(), default))
    };
    let list = |name: &str| {
        line(name).map(|(v, d)| json!({"values": v.split('|').collect::<Vec<_>>(), "default": d})).unwrap_or(Value::Null)
    };
    let number = |t: &str| t.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<f64>().ok();
    let most = |name: &str| line(name).and_then(|(v, _)| number(v.split(" (").next()?.split("..").nth(1)?));
    let resolutions: Vec<u32> = line("--resolution")
        .map(|(v, _)| {
            let v = v.split(" (").next().unwrap_or_default().to_owned();
            let all: Vec<u32> = match v.split_once("..") {
                Some((a, b)) => {
                    let (a, b) = (number(a).unwrap_or(0.0) as u32, number(b).unwrap_or(0.0) as u32);
                    [75, 100, 150, 200, 300, 600, 1200].into_iter().filter(|r| (a..=b).contains(r)).collect()
                }
                None => v.split('|').filter_map(|n| number(n).map(|n| n as u32)).collect(),
            };
            all.into_iter().filter(|r| (75..=1200).contains(r)).collect()
        })
        .unwrap_or_default();
    json!({
        "mode": list("--mode"),
        "source": list("--source"),
        "resolutions": resolutions,
        "width": most("-x"),
        "height": most("-y"),
    })
}

fn scan(a: Args) -> Res<i32> {
    let device = &a.rest[0];
    let dir = pages();
    fs::create_dir_all(&dir).map_err(|e| fail(&dir, e))?;
    let file = crate::commands::files::free_name(&dir.join(format!("{}.png", now("%Y%m%d-%H%M%S"))));
    let (dots, mut args) = (a.number("--resolution", 0u32)?, vec![]);
    let mut add = |name: &str, value: &str| args.extend([name.to_owned(), value.to_owned()]);
    for name in ["--mode", "--source"] {
        if let Some(v) = a.value(name).filter(|v| !v.is_empty()) {
            add(name, v);
        }
    }
    if dots > 0 {
        add("--resolution", &dots.to_string());
    }
    if let Some((w, h)) = a.value("--size").and_then(|s| s.split_once('x')) {
        let fine = |t: &str| t.parse::<f64>().is_ok_and(|v| v.is_finite() && v > 0.0);
        if !fine(w) || !fine(h) {
            return Err("ese tamaño no es válido".into());
        }
        add("-x", w);
        add("-y", h);
    }
    let mut c = tool(&["-d", device, "--format=png", "-p"]);
    // Always the same: if it is cancelled, the next one writes over what was left halfway.
    let half = dir.join("half");
    c.arg(format!("--output-file={}", half.display())).args(&args).stdout(Stdio::null());
    // If the window closes, the scanner stops too.
    // SAFETY: prctl only changes the child itself and can be called after a fork.
    unsafe {
        c.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    let mut child = c.spawn().map_err(|e| format!("scanimage: {e}"))?;
    let mut said = String::new();
    if let Some(mut out) = child.stderr.take() {
        let (mut part, mut line, mut shown) = ([0; 256], vec![], -1);
        while let Ok(n @ 1..) = out.read(&mut part) {
            for b in &part[..n] {
                if !matches!(b, b'\r' | b'\n') {
                    line.push(*b);
                    continue;
                }
                let text = String::from_utf8_lossy(&line).into_owned();
                line.clear();
                let done = text.strip_prefix("Progress: ").and_then(|t| t.trim_end_matches('%').trim().parse::<f64>().ok());
                match done {
                    Some(p) if p as i32 != shown => {
                        shown = p as i32;
                        println!("{}", json!({"progress": shown.clamp(0, 100)}));
                    }
                    Some(_) => {}
                    None => said = format!("{said}{text}\n"),
                }
            }
        }
        said += &String::from_utf8_lossy(&line);
    }
    let done = child.wait().map_err(|e| format!("scanimage: {e}"))?;
    if !done.success() || fs::rename(&half, &file).is_err() {
        let _ = fs::remove_file(&half);
        return Err(why(&said));
    }
    println!("{}", json!({"file": file}));
    Ok(0)
}

fn why(said: &str) -> String {
    let t = said.to_lowercase();
    match () {
        () if t.contains("out of documents") => "no hay papel en el alimentador".into(),
        () if t.contains("jammed") => "el papel se ha atascado".into(),
        () if t.contains("cover is open") => "la tapa del escáner está abierta".into(),
        () if t.contains("busy") => "el escáner está ocupado: espera un momento".into(),
        () if t.contains("no space") => "no queda espacio en el disco".into(),
        () if t.contains("access") || t.contains("permission") => "no hay permiso para usar el escáner".into(),
        () => "el escáner no responde: comprueba que está encendido y conectado".into(),
    }
}

fn save(format: &str, dots: &str, given: &[String]) -> Res<i32> {
    let ending = ["pdf", "jpg", "png"].into_iter().find(|f| *f == format).ok_or("ese formato no existe")?;
    let from = pages();
    let files: Vec<PathBuf> = given.iter().map(PathBuf::from).collect();
    if files.is_empty() || files.iter().any(|f| f.parent() != Some(&from) || !f.is_file()) {
        return Err("esas páginas ya no existen".into());
    }
    let dots = each_dots(dots, files.len()).ok_or("esa resolución no es válida")?;
    let dir = crate::commands::files::user_dir("documents").unwrap_or_else(home).join(tr("Scans"));
    fs::create_dir_all(&dir).map_err(|e| fail(&dir, e))?;
    let name = format!("{} {}", tr("Scanned page"), now("%Y-%m-%d %H.%M.%S"));
    let one = |inputs: &[(&PathBuf, &u32)], number: usize| -> Res<PathBuf> {
        let to = dir.join(if number == 0 { format!("{name}.{ending}") } else { format!("{name} ({number}).{ending}") });
        let to = crate::commands::files::free_name(&to);
        let mut c = std::process::Command::new("magick");
        for (file, dots) in inputs {
            // Each one keeps its own, and with it its size on paper: `-density` would be the same for all.
            c.arg("(").arg(file).args(["-set", "units", "PixelsPerInch", "-set", "density", &dots.to_string(), ")"]);
        }
        if ending != "png" {
            c.args(["-compress", "jpeg", "-quality", "88"]);
        }
        c.arg(&to).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let done = run_for(Duration::from_secs(300), &mut c)?;
        if done.status.success() {
            return Ok(to);
        }
        let _ = fs::remove_file(&to);
        let full = String::from_utf8_lossy(&done.stderr).to_lowercase().contains("no space");
        Err(if full { "no queda espacio en el disco" } else { "no se han podido guardar las páginas" }.into())
    };
    let inputs: Vec<(&PathBuf, &u32)> = files.iter().zip(&dots).collect();
    let first = if ending == "pdf" || inputs.len() == 1 {
        one(&inputs, 0)?
    } else {
        let all: Res<Vec<PathBuf>> = inputs.iter().enumerate().map(|(i, f)| one(&[*f], i + 1)).collect();
        all?.remove(0)
    };
    println!("{}", first.display());
    Ok(0)
}

/// `300` for all the pages, or `300,600`, one for each.
fn each_dots(text: &str, pages: usize) -> Option<Vec<u32>> {
    let all: Option<Vec<u32>> = text.split(',').map(|d| d.parse().ok().filter(|d| (1..=9600).contains(d))).collect();
    match all? {
        one if one.len() == 1 => Some(vec![one[0]; pages]),
        each => (each.len() == pages).then_some(each),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_of_each_page() {
        assert_eq!(each_dots("300", 2), Some(vec![300, 300]));
        assert_eq!(each_dots("300,600", 2), Some(vec![300, 600]));
        for bad in ["", "0", "300,", "300,600", "x"] {
            assert_eq!(each_dots(bad, 3), None, "{bad}");
        }
    }

    #[test]
    fn options_of_a_scanner() {
        let v = read_options(
            "Options specific to device `test:0':\n  Scan Mode:\n    --mode Gray|Color [Gray]\n    --source Flatbed|Automatic Document Feeder [Flatbed]\n    --resolution 1..1200dpi (in steps of 1) [50]\n  Geometry:\n    -l 0..200mm (in steps of 1) [0]\n    -x 0..215.9mm [80]\n    -y 0..200mm (in steps of 1) [100]\n",
        );
        assert_eq!((&v["mode"]["values"][1], &v["source"]["values"][1]), (&json!("Color"), &json!("Automatic Document Feeder")));
        assert_eq!((v["resolutions"].to_string(), v["width"].as_f64()), ("[75,100,150,200,300,600,1200]".into(), Some(215.9)));
        let v = read_options("    --resolution 75|150|300dpi [150]\n    --source Flatbed [inactive]\n");
        assert!(v["resolutions"] == json!([75, 150, 300]) && v["source"].is_null() && v["mode"].is_null());
    }

    #[test]
    fn names_of_scanners() {
        assert_eq!(scanner("airscan:e0:HP Laser\teSCL\tHP Laser\tip=192.168.1.9").unwrap()["name"], "HP Laser");
        assert_eq!(scanner("epson2:libusb:1:2\tEpson\tPerfection_V39\tflatbed scanner").unwrap()["name"], "Epson Perfection V39");
        assert!(scanner("v4l:/dev/video0\tNoname\tCam\tvirtual device").is_none() && scanner("").is_none());
    }
}
