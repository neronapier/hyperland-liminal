//! Printers, with CUPS and without drivers: any printer of the last ten years speaks IPP, by the network or by
//! USB (ipp-usb). For the older ones, there are drivers that are installed when asked for. CUPS lets the administrators of the computer make changes without asking for anything.
use crate::{
    cards,
    cli::{Args, Command, opt},
    util::*,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    net::{TcpStream, ToSocketAddrs},
    path::Path,
    process::Stdio,
    time::Duration,
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system printers",
        about: "Impresoras, su estado, su tinta y lo que está en cola, en JSON",
        run: |_| state(),
        ..Command::BASE
    },
    Command {
        name: "system printers find",
        about: "Impresoras de la red y de los puertos USB, en JSON; tarda unos segundos",
        needs: &["avahi-browse"],
        run: |_| answer(&json!(find())),
        ..Command::BASE
    },
    Command {
        name: "system printers add",
        args: "<dirección>",
        about: "Añade una impresora por la dirección que da «find», o por su IP o nombre en la red",
        options: &[
            opt(&["--name"], "<nombre>", "como se verá"),
            opt(&["--driver"], "<controlador>", "uno de los de «printers driver», para las antiguas"),
        ],
        needs: &["lpadmin"],
        run: add,
        ..Command::BASE
    },
    Command {
        name: "system printers driver",
        args: "<modelo>",
        about: "Controladores para una impresora antigua, y los paquetes que faltan para buscarlos, en JSON",
        needs: &["lpinfo"],
        run: |a| answer(&drivers(&a.rest[0])?),
        ..Command::BASE
    },
    Command {
        name: "system printers remove",
        args: "<impresora>",
        about: "Quita una impresora",
        needs: &["lpadmin"],
        run: |a| tool("lpadmin", &["-x", queue(&a.rest[0])?]).map(|()| 0),
        ..Command::BASE
    },
    Command {
        name: "system printers default",
        args: "<impresora>",
        about: "Elige la impresora predeterminada de este usuario",
        needs: &["lpoptions"],
        run: |a| tool("lpoptions", &["-d", queue(&a.rest[0])?]).map(|()| 0),
        ..Command::BASE
    },
    Command {
        name: "system printers set",
        args: "<impresora> <paper|sides> <valor>",
        about: "Papel (A4, Letter…) o caras (one-sided, two-sided-long-edge) si el programa no dice otra cosa",
        needs: &["lpadmin"],
        run: |a| {
            let option = match (a.rest[1].as_str(), a.rest[2].as_str()) {
                ("paper", v) if PAPERS.iter().any(|p| p.0 == v) => format!("media={v}"),
                ("sides", v @ ("one-sided" | "two-sided-long-edge")) => format!("sides={v}"),
                _ => return Err("ese valor no es válido".into()),
            };
            let name = queue(&a.rest[0])?;
            // lpadmin would create the one that does not exist.
            let all = ipp::ask(ipp::GET_PRINTERS, &["printer-name"])?;
            if !all.iter().any(|p| ipp::first(p, "printer-name") == name) {
                return Err("esa impresora ya no existe".into());
            }
            tool("lpadmin", &["-p", name, "-o", &option]).map(|()| 0)
        },
        ..Command::BASE
    },
    Command {
        name: "system printers test",
        args: "<impresora>",
        about: "Imprime una página de prueba",
        needs: &["lp"],
        run: |a| test_page(queue(&a.rest[0])?),
        ..Command::BASE
    },
    Command {
        name: "system printers resume",
        args: "<impresora>",
        about: "Vuelve a poner en marcha una impresora parada",
        needs: &["cupsenable"],
        run: |a| {
            let name = queue(&a.rest[0])?;
            tool("cupsenable", &[name])?;
            tool("cupsaccept", &[name]).map(|()| 0)
        },
        ..Command::BASE
    },
    Command {
        name: "system printers cancel",
        args: "<trabajo>",
        about: "Quita de la cola un trabajo, por su número",
        needs: &["cancel"],
        run: |a| {
            let id: u32 = a.rest[0].parse().map_err(|_| "ese trabajo no existe".to_owned())?;
            tool("cancel", &[&id.to_string()]).map(|()| 0)
        },
        ..Command::BASE
    },
];

/// Name for CUPS, and how it starts in the names of the sizes that printers use.
const PAPERS: [(&str, &str); 5] =
    [("A4", "iso_a4_"), ("Letter", "na_letter_"), ("Legal", "na_legal_"), ("A5", "iso_a5_"), ("A3", "iso_a3_")];

/// Names of CUPS cannot be taken as options by its programs.
fn queue(name: &str) -> Res<&str> {
    let fine = !name.is_empty() && !name.starts_with('-') && !name.contains(['/', '#', ' ']) && !name.contains(char::is_control);
    if fine { Ok(name) } else { Err("esa impresora no existe".into()) }
}

/// It can't print without a driver. A word: the interface has a page for it.
const DRIVER: &str = "driver";

fn tool(program: &str, args: &[&str]) -> Res {
    let mut c = std::process::Command::new(program);
    c.args(args).env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let done = run_for(Duration::from_secs(40), &mut c)?;
    if done.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&done.stderr).to_lowercase();
    let has = |all: &[&str]| all.iter().any(|w| why.contains(w));
    Err(match () {
        () if has(&["forbidden", "not authorized", "unauthorized", "password for"]) => {
            "solo un administrador del equipo puede cambiar las impresoras".into()
        }
        () if has(&["unable to connect", "resolution", "unreachable", "timed out", "refused", "unable to resolve"]) => {
            "la impresora no responde: comprueba que está encendida y en la misma red".into()
        }
        () if has(&["bad file descriptor", "scheduler", "cups.sock"]) => "el servicio de impresión no está en marcha".into(),
        () if has(&["not accepting jobs"]) => "la impresora está parada: reanúdala antes de imprimir".into(),
        () if has(&["does not exist", "unknown destination"]) => "esa impresora ya no existe".into(),
        () if has(&["everywhere", "ppd", "not support", "not-supported"]) => DRIVER.into(),
        () => why.lines().last().unwrap_or("algo ha fallado").trim_start_matches(&format!("{program}: ")).to_owned(),
    })
}

// ---------------------------------------------------------------- state

fn state() -> Res<i32> {
    if which("lpadmin").is_none() {
        return answer(&json!({"installed": false, "printers": [], "jobs": []}));
    }
    let wanted = [
        "printer-name",
        "printer-info",
        "printer-make-and-model",
        "printer-state",
        "printer-state-reasons",
        "printer-state-message",
        "printer-is-accepting-jobs",
        "device-uri",
        "marker-names",
        "marker-levels",
        "marker-colors",
        "media-default",
        "media-supported",
        "sides-default",
        "sides-supported",
    ];
    let printers = match ipp::ask(ipp::GET_PRINTERS, &wanted) {
        Ok(p) => p,
        Err(e) => return answer(&json!({"installed": true, "error": e, "printers": [], "jobs": []})),
    };
    let default = own_default().or_else(|| {
        let answer = ipp::ask(ipp::GET_DEFAULT, &["printer-name"]).ok()?;
        answer.first().map(|a| ipp::first(a, "printer-name").to_owned())
    });
    let mut printers: Vec<Value> = printers.iter().filter(|p| p.contains_key("printer-name")).map(printer).collect();
    for p in &mut printers {
        p["default"] = (p["id"].as_str() == default.as_deref()).into();
    }
    let jobs = ["job-id", "job-name", "job-state", "job-printer-uri", "job-originating-user-name", "time-at-creation"];
    let jobs = ipp::ask(ipp::GET_JOBS, &jobs).unwrap_or_default();
    answer(&json!({"installed": true, "printers": printers, "jobs": jobs.iter().filter_map(job).collect::<Vec<_>>()}))
}

/// The one chosen by the user in `~/.cups/lpoptions`, if there is one.
fn own_default() -> Option<String> {
    let text = std::fs::read_to_string(home().join(".cups/lpoptions")).ok()?;
    text.lines().find_map(|l| l.strip_prefix("Default ")?.split([' ', '/']).next().map(str::to_owned))
}

fn printer(p: &ipp::Attributes) -> Value {
    let get = |n| ipp::first(p, n);
    let mut reasons: Vec<&str> =
        ipp::all(p, "printer-state-reasons").iter().map(String::as_str).filter(|r| *r != "none").collect();
    // One that is turned off keeps "printing" for ever, and CUPS only tells it in the message.
    let message = get("printer-state-message");
    if ["may not exist", "is unavailable", "not responding", "unreachable"].iter().any(|m| message.contains(m)) {
        reasons.push("offline-report");
    }
    let inks: Vec<Value> = ipp::all(p, "marker-names")
        .iter()
        .zip(ipp::all(p, "marker-levels"))
        .enumerate()
        // Negative: the printer does not know it.
        .filter_map(|(i, (n, l))| Some((i, n, l.parse::<i32>().ok().filter(|l| (0..=100).contains(l))?)))
        .map(|(i, n, l)| json!({"name": n, "level": l, "color": ipp::all(p, "marker-colors").get(i)}))
        .collect();
    let papers = ipp::all(p, "media-supported");
    let paper = |text: &str| PAPERS.iter().find(|p| p.1 == text || text.starts_with(p.1)).map(|p| p.0);
    json!({
        "id": get("printer-name"),
        "name": Some(get("printer-info")).filter(|i| !i.is_empty()).unwrap_or(get("printer-name")),
        "model": get("printer-make-and-model").trim_end_matches(" - IPP Everywhere"),
        "state": match get("printer-state") { "4" => "printing", "5" => "stopped", _ => "ready" },
        "accepting": get("printer-is-accepting-jobs") != "false",
        "reasons": reasons,
        "uri": get("device-uri"),
        "inks": inks,
        "paper": paper(get("media-default")),
        "papers": PAPERS.iter().filter(|p| papers.iter().any(|m| m.starts_with(p.1))).map(|p| p.0).collect::<Vec<_>>(),
        "sides": get("sides-default"),
        "duplex": ipp::all(p, "sides-supported").iter().any(|s| s == "two-sided-long-edge"),
    })
}

fn job(j: &ipp::Attributes) -> Option<Value> {
    let get = |n| ipp::first(j, n);
    Some(json!({
        "id": get("job-id").parse::<u32>().ok()?,
        "name": get("job-name"),
        "printer": get("job-printer-uri").rsplit('/').next().unwrap_or_default(),
        "user": get("job-originating-user-name"),
        "when": get("time-at-creation").parse::<i64>().unwrap_or(0),
        "state": match get("job-state") { "4" => "held", "5" => "printing", "6" => "stopped", _ => "waiting" },
    }))
}

// ---------------------------------------------------------------- finding and adding

fn find() -> Value {
    let mut found: Vec<Value> = vec![];
    let mut seen: HashMap<String, usize> = HashMap::new();
    let browse = |kind: &str| {
        let mut c = std::process::Command::new("avahi-browse");
        c.args(["-t", "-r", "-p", "-k", kind]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let out = run_for(Duration::from_secs(12), &mut c).map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        out.unwrap_or_default()
    };
    // Encrypted when it can be: the document is seen by nobody else in the network.
    let (safe, plain) = std::thread::scope(|s| {
        let safe = s.spawn(|| browse("_ipps._tcp"));
        let plain = browse("_ipp._tcp");
        (safe.join().unwrap_or_default(), plain)
    });
    let own = output("hostname", &[]).or_else(|| std::fs::read_to_string("/etc/hostname").ok()).unwrap_or_default();
    for (text, kind) in [(safe, "_ipps._tcp"), (plain, "_ipp._tcp")] {
        for s in text.lines().filter_map(service) {
            // What this computer shares is already here.
            let mine = s.host.trim_end_matches(".local") == own.trim() && s.port == "631";
            if mine || seen.contains_key(&s.name) {
                continue;
            }
            let scheme = if kind == "_ipps._tcp" { "ipps" } else { "ipp" };
            seen.insert(s.name.clone(), found.len());
            let usb = s.host == "localhost" || s.host.starts_with("localhost.");
            found.push(json!({
                "name": s.name,
                "model": s.model,
                "place": s.note,
                "usb": usb,
                "uri": format!("{scheme}://{}.{kind}.local/", percent(&s.name)),
                "at": format!("//{}:{}/", s.host, s.port),
                "driver": false,
            }));
        }
    }
    // Old ones connected by cable, which need a driver.
    let mut c = std::process::Command::new("lpinfo");
    c.args(["-v"]).env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let cables = run_for(Duration::from_secs(15), &mut c).map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    // One of today's by USB is announced as if it were in the network, and would come out twice.
    let modern = found.iter().any(|f| f["usb"] == true);
    for uri in cables.unwrap_or_default().lines().filter_map(|l| l.strip_prefix("direct ")).filter(|u| u.starts_with("usb://")) {
        let name = uri.trim_start_matches("usb://").split('?').next().unwrap_or_default().replace('/', " ").replace("%20", " ");
        if !modern {
            found.push(json!({"name": name, "model": "", "place": "", "usb": true, "uri": uri, "driver": true}));
        }
    }
    let list = ipp::ask(ipp::GET_PRINTERS, &["device-uri"]).unwrap_or_default();
    let known: Vec<&str> = list.iter().map(|p| ipp::first(p, "device-uri")).collect();
    for f in &mut found {
        // CUPS keeps the name of the computer and not that of the service.
        let (uri, at) = (f["uri"].as_str().unwrap_or_default(), f["at"].as_str().unwrap_or("-"));
        f["added"] = known.iter().any(|k| *k == uri || k.contains(at)).into();
    }
    json!(found)
}

struct Service {
    name: String,
    host: String,
    port: String,
    model: String,
    note: String,
}

/// `=;eth0;IPv4;HP\032Laser;_ipp._tcp;local;HP.local;192.168.1.9;631;"ty=HP Laser" "note=Salón"`
fn service(line: &str) -> Option<Service> {
    let f: Vec<&str> = line.splitn(10, ';').collect();
    let ["=", _, _, name, _, _, host, _, port, text] = f[..] else { return None };
    let value = |key: &str| {
        let start = format!("{key}=");
        text.split("\" \"").map(|t| t.trim_matches('"')).find_map(|t| t.strip_prefix(&start)).unwrap_or_default().to_owned()
    };
    Some(Service { name: unescape(name), host: host.into(), port: port.into(), model: value("ty"), note: value("note") })
}

/// avahi writes what is not a plain letter as `\032`, its number in decimal, byte by byte.
pub fn unescape(text: &str) -> String {
    let (b, mut out, mut i) = (text.as_bytes(), vec![], 0);
    while i < b.len() {
        let code = b.get(i + 1..i + 4).and_then(|d| std::str::from_utf8(d).ok()?.parse::<u8>().ok());
        match (b[i], code) {
            (b'\\', Some(c)) => {
                out.push(c);
                i += 4;
            }
            (b'\\', None) if i + 1 < b.len() => {
                out.push(b[i + 1]);
                i += 2;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn add(a: Args) -> Res<i32> {
    let given = a.rest[0].trim();
    let label = a.value("--name").map(str::trim).filter(|n| !n.is_empty());
    let driver = a.value("--driver");
    if driver.is_some_and(|d| d.is_empty() || d.starts_with('-') || d.contains(char::is_control)) {
        return Err("ese controlador no existe".into());
    }
    let mut uris = if usb(given) { vec![given.to_owned()] } else { addresses(given)? };
    if usb(given) && driver.is_none() {
        return Err(DRIVER.into());
    }
    if !usb(given)
        && !given.contains("._ipp")
        && let Err(e) = reachable(&uris[0], 631)
    {
        // The oldest ones only listen here, and take whatever they are given as already prepared for them.
        let raw = format!("socket://{}", host(&uris[0]));
        reachable(&raw, 9100).map_err(|_| e)?;
        if driver.is_none() {
            return Err(DRIVER.into());
        }
        uris = vec![raw];
    }
    let printers = ipp::ask(ipp::GET_PRINTERS, &["printer-name"])?;
    let taken: Vec<&str> = printers.iter().map(|p| ipp::first(p, "printer-name")).filter(|n| !n.is_empty()).collect();
    let id = queue_name(label.unwrap_or("Impresora"), &taken);
    let label = label.map_or_else(|| tr("Printer"), str::to_owned);
    let mut last = Err(String::new());
    for uri in &uris {
        last = tool("lpadmin", &["-p", &id, "-E", "-v", uri, "-m", driver.unwrap_or("everywhere"), "-D", &label]);
        if last.is_ok() {
            break;
        }
        // It may have been left half done.
        let _ = tool("lpadmin", &["-x", &id]);
    }
    // Asking again for what has just been given would go round in circles.
    last.map_err(|e| if driver.is_some() && e == DRIVER { "ese controlador no existe".into() } else { e })?;
    if taken.is_empty() {
        tool("lpadmin", &["-d", &id])?;
    }
    println!("{id}");
    Ok(0)
}

fn usb(uri: &str) -> bool {
    uri.strip_prefix("usb://").is_some_and(|r| {
        !r.is_empty() && r.len() < 400 && r.chars().all(|c| c.is_ascii_alphanumeric() || "/%?=&.-_:,+;()".contains(c))
    })
}

/// All free: those of Gutenprint and Foomatic, which know thousands, and those that HP makes for its own.
const DRIVERS: [&str; 5] = ["gutenprint", "foomatic-db", "foomatic-db-nonfree", "foomatic-db-engine", "ghostscript"];

fn drivers(model: &str) -> Res<Value> {
    let model = model.split_whitespace().collect::<Vec<_>>().join(" ");
    if model.is_empty() || model.len() > 200 || model.starts_with('-') || model.contains(char::is_control) {
        return Err("escribe la marca y el modelo, como «HP LaserJet 1200»".into());
    }
    let hp = ["hp ", "hewlett"].iter().any(|b| model.to_lowercase().starts_with(b));
    let there = cards::installed(Path::new("/"));
    let missing: Vec<&str> = DRIVERS.into_iter().chain(hp.then_some("hplip")).filter(|p| !there.iter().any(|t| t == p)).collect();
    let mut c = std::process::Command::new("lpinfo");
    c.args(["--make-and-model", &model, "-m"]).env("LC_ALL", "C.UTF-8");
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    // The first time it reads thousands of files.
    let list = run_for(Duration::from_secs(120), &mut c)?;
    let found = fitting(&String::from_utf8_lossy(&list.stdout), &model);
    let found: Vec<Value> = found.into_iter().map(|(id, name)| json!({"id": id, "name": name})).collect();
    Ok(json!({"missing": missing, "found": found}))
}

/// Of `identifier name` lines, those of this model: CUPS also gives the ones that look like it, and a similar number is another
/// printer. First the ones that their authors recommend, then those of HP for its own and those of Gutenprint.
fn fitting(list: &str, model: &str) -> Vec<(String, String)> {
    let words = |s: &str| {
        let s = s.to_lowercase().replace("hewlett-packard", "hp");
        let all = s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && *w != "series");
        all.map(str::to_owned).collect::<Vec<_>>()
    };
    let wanted = words(model);
    let mut found: Vec<(String, String)> = vec![];
    for (id, name) in list.lines().filter_map(|l| l.split_once(' ')) {
        let has = words(name);
        // Those of HP that need its closed part are accepted and then print nothing.
        let whole = !name.contains("proprietary plugin");
        if id != "everywhere" && whole && wanted.iter().all(|w| has.contains(w)) && !found.iter().any(|f| f.1 == name) {
            found.push((id.to_owned(), name.to_owned()));
        }
    }
    found.sort_by_key(|(id, name)| match () {
        () if name.contains("recommended") => 0,
        () if id.contains("hpcups.drv") || id.contains("/HP/") => 1,
        () if id.starts_with("gutenprint") => 2,
        () => 3,
    });
    found.truncate(6);
    found
}

fn host(uri: &str) -> &str {
    let place = uri.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or_default();
    place.rsplit_once(':').filter(|(_, p)| p.parse::<u16>().is_ok()).map_or(place, |(h, _)| h)
}

/// Where the printer may be answering, best first.
fn addresses(given: &str) -> Res<Vec<String>> {
    let wrong = || Err("esa dirección no es válida: escribe algo como 192.168.1.50".to_owned());
    if given.is_empty()
        || given.len() > 500
        || given.contains(char::is_whitespace)
        || given.contains(char::is_control)
        || given.starts_with('-')
    {
        return wrong();
    }
    if let Some((scheme, rest)) = given.split_once("://") {
        return match scheme {
            "ipps" if rest.contains("._ipps._tcp") => {
                Ok(vec![given.into(), format!("ipp://{}", rest.replace("._ipps._tcp", "._ipp._tcp"))])
            }
            "ipp" | "ipps" if !rest.is_empty() => Ok(vec![given.into()]),
            "http" | "https" if !rest.is_empty() => addresses(rest.split(['/', ':']).next().unwrap_or_default()),
            _ => wrong(),
        };
    }
    if !given.chars().all(|c| c.is_alphanumeric() || ".-_:[]".contains(c)) {
        return wrong();
    }
    Ok(["ipps", "ipp"].iter().map(|s| format!("{s}://{given}/ipp/print")).collect())
}

/// lpadmin insists for a long time when nobody is there.
fn reachable(uri: &str, port: u16) -> Res {
    let place = uri.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or_default();
    let place = if place.rsplit(':').next().is_some_and(|p| p.parse::<u16>().is_ok()) && !place.ends_with(']') {
        place.to_owned()
    } else {
        format!("{place}:{port}")
    };
    let found = place.to_socket_addrs().map(|all| all.collect::<Vec<_>>()).unwrap_or_default();
    if found.iter().any(|a| TcpStream::connect_timeout(a, Duration::from_secs(4)).is_ok()) {
        return Ok(());
    }
    Err("no hay ninguna impresora en esa dirección, o está apagada".into())
}

/// CUPS only takes plain names; the full one is kept as its description.
fn queue_name(label: &str, taken: &[&str]) -> String {
    let base: String = label.chars().map(plain).map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let words: Vec<&str> = base.split('_').filter(|w| !w.is_empty()).collect();
    let base: String = if words.is_empty() { "Impresora".into() } else { words.join("_").chars().take(80).collect() };
    let free = |n: &String| !taken.iter().any(|t| t.eq_ignore_ascii_case(n));
    let numbered = (2..).map(|i| format!("{base}_{i}"));
    std::iter::once(base.clone()).chain(numbered).find(free).unwrap_or(base)
}

fn plain(c: char) -> char {
    match c {
        'á' | 'à' | 'ä' | 'â' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        c => c,
    }
}

// ---------------------------------------------------------------- test page

fn test_page(name: &str) -> Res<i32> {
    let file = runtime_file("liminal-test-page.pdf");
    write(&file, page(&tr("Test page"), &tr("If you can read this, the printer works."), name))?;
    let title = tr("Test page");
    let done = tool("lp", &["-d", name, "-t", &title, "--", &file.to_string_lossy()]);
    let _ = std::fs::remove_file(Path::new(&file));
    done.map(|()| 0)
}

/// A page with text, the frame of the margins and bars of each ink, written by hand: a PDF is text.
fn page(title: &str, body: &str, printer: &str) -> Vec<u8> {
    // The letters of a PDF without fonts of its own are those of Windows-1252, equal to Latin-1 for Spanish.
    let text = |s: &str| -> Vec<u8> {
        s.chars()
            .flat_map(|c| match c {
                '(' | ')' | '\\' => vec![b'\\', c as u8],
                c if (c as u32) < 256 => vec![c as u32 as u8],
                _ => vec![b'?'],
            })
            .collect()
    };
    let mut draw: Vec<u8> = b"0.6 w 0.5 G 36 36 523 770 re S 0 g\n".to_vec();
    for (size, y, s) in [(30, 716, title), (14, 684, body), (11, 660, printer), (11, 644, &now("%Y-%m-%d %H:%M"))] {
        draw.extend(format!("BT /F1 {size} Tf 64 {y} Td (").bytes());
        draw.extend(text(s));
        draw.extend(b") Tj ET\n");
    }
    for (i, ink) in ["1 0 0 0", "0 1 0 0", "0 0 1 0", "0 0 0 1"].iter().enumerate() {
        for step in 0..8 {
            let part: Vec<String> =
                ink.split(' ').map(|v| format!("{:.3}", v.parse::<f32>().unwrap_or(0.0) * (8 - step) as f32 / 8.0)).collect();
            draw.extend(format!("{} k {} {} 58 40 re f\n", part.join(" "), 64 + step * 58, 560 - i * 48).bytes());
        }
    }
    let objects: [Vec<u8>; 5] = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 5 0 R /Resources << /Font << /F1 4 0 R >> >> >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec(),
        [format!("<< /Length {} >>\nstream\n", draw.len()).into_bytes(), draw, b"\nendstream".to_vec()].concat(),
    ];
    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut places = vec![];
    for (i, o) in objects.iter().enumerate() {
        places.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        out.extend(o);
        out.extend(b"\nendobj\n");
    }
    let table = out.len();
    out.extend(b"xref\n0 6\n0000000000 65535 f \n");
    places.iter().for_each(|p| out.extend(format!("{p:010} 00000 n \n").bytes()));
    out.extend(format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n").bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drivers_of_that_model_only() {
        let list = "everywhere IPP Everywhere\n\
            foomatic:HP-LaserJet_1020-foo2zjs.ppd HP LaserJet 1020 Foomatic/foo2zjs-z1\n\
            foomatic:HP-LaserJet_1200-ljet4.ppd HP LaserJet 1200 Foomatic/ljet4\n\
            gutenprint.5.3://hp-lj_1200/expert Hewlett-Packard LaserJet 1200 - CUPS+Gutenprint v5.3.5\n\
            foomatic:HP-LaserJet_1200-Postscript.ppd HP LaserJet 1200 Foomatic/Postscript (recommended)\n";
        let found = fitting(list, "HP LaserJet 1200");
        assert_eq!(found.len(), 3);
        assert!(found[0].0.ends_with("Postscript.ppd"));
        assert!(found[1].0.starts_with("gutenprint"));
        let closed = "drv:///hp/hpcups.drv/hp-laserjet_1020.ppd HP LaserJet 1020, hpcups 3.26.10, requires proprietary plugin";
        assert!(fitting(closed, "HP LaserJet 1020").is_empty());
        assert_eq!(fitting(list, "Hewlett-Packard HP LaserJet 1020").len(), 1);
        assert!(fitting(list, "HP LaserJet 102").is_empty());
    }

    #[test]
    fn old_addresses() {
        assert!(usb("usb://HP/LaserJet%201020?serial=JL0"));
        assert!(!usb("usb://") && !usb("usb://a b") && !usb("file:///etc/passwd"));
        assert_eq!((host("ipps://192.168.1.5/ipp/print"), host("ipp://cola:8631/x")), ("192.168.1.5", "cola"));
    }

    #[test]
    fn printers_of_the_network() {
        let s = service(r#"=;eth0;IPv4;HP\032L\195\161ser\032\0402\041;_ipp._tcp;local;HP.local;192.168.1.9;631;"rp=ipp/print" "ty=HP Laser 200" "note=2.º piso""#).unwrap();
        assert_eq!(
            (s.name.as_str(), s.model.as_str(), s.note.as_str(), s.port.as_str()),
            ("HP Láser (2)", "HP Laser 200", "2.º piso", "631")
        );
        assert!(service("+;eth0;IPv4;HP;_ipp._tcp;local").is_none());
        assert_eq!(percent("HP Láser"), "HP%20L%C3%A1ser");
    }

    #[test]
    fn addresses_written_by_hand() {
        assert_eq!(addresses("192.168.1.50").unwrap(), ["ipps://192.168.1.50/ipp/print", "ipp://192.168.1.50/ipp/print"]);
        assert_eq!(addresses("http://192.168.1.50/index.html").unwrap()[0], "ipps://192.168.1.50/ipp/print");
        assert_eq!(addresses("ipps://A._ipps._tcp.local/").unwrap()[1], "ipp://A._ipp._tcp.local/");
        for bad in ["", "-x", "a b", "ftp://x", "usb://x", "a;b", "$(id)"] {
            assert!(addresses(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn names_that_cups_takes() {
        assert_eq!(queue_name("Impresora del salón (2)", &[]), "Impresora_del_salon_2");
        assert_eq!(queue_name("HP", &["hp", "HP_2"]), "HP_3");
        assert_eq!(queue_name("打印机", &[]), "Impresora");
        assert!(queue("-x").is_err() && queue("a b").is_err() && queue("HP_2").is_ok());
    }
}
