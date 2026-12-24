//! Pages in their own process, closed.
use lb_net::Url;
use lb_page::protocol::{ToPage, ToShell, View};
use lb_shell::{
    child,
    process::{FromPage, Process},
    service::{Service, own_page},
};
use std::{
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, mpsc::Receiver, mpsc::channel},
    time::Duration,
};

const PROGRAM: &str = env!("CARGO_BIN_EXE_liminal-browser");

fn start() -> (Process, Receiver<FromPage>) {
    let service: Arc<Service> = Service::new(lb_net::Config::default()).unwrap();
    let (tx, rx) = channel();
    let p = Process::start(Path::new(PROGRAM), service, move |m| {
        let _ = tx.send(m);
    });
    (p.unwrap(), rx)
}

/// A file that whoever launched the browser left open does not get to any closed process. The other end of a pipe says when
/// nobody has it any more, while the process goes on.
#[test]
fn closed_processes_are_born_with_nothing_open() {
    use std::io::Read;
    for option in [child::OPTION, lb_shell::unpack::OPTION] {
        let (mut reader, writer) = std::io::pipe().unwrap();
        rustix::io::fcntl_setfd(&writer, rustix::io::FdFlags::empty()).unwrap();
        let mut c = Command::new(PROGRAM)
            .arg(option)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        drop(writer);
        let (tx, rx) = channel();
        std::thread::spawn(move || tx.send(reader.read(&mut [0; 1]).unwrap()));
        let end = rx.recv_timeout(Duration::from_secs(5));
        let alive = c.try_wait().unwrap().is_none();
        let _ = c.kill();
        let _ = c.wait();
        assert_eq!(end, Ok(0), "{option}: lo tiene");
        assert!(alive, "{option}");
    }
}

fn until<T>(rx: &Receiver<FromPage>, mut f: impl FnMut(ToShell) -> Option<T>) -> T {
    loop {
        match rx
            .recv_timeout(Duration::from_secs(20))
            .expect("la página no contesta")
        {
            FromPage::Message(m) => {
                if let Some(t) = f(m) {
                    return t;
                }
            }
            FromPage::Guest(..) | FromPage::Gone => panic!("la página se cerró"),
        }
    }
}

fn view(width: f32, height: f32) -> View {
    View {
        width,
        height,
        scale: 1.0,
        zoom: 1.0,
        dark: false,
        reduced_motion: true,
        visible: true,
        focused: true,
    }
}

#[test]
fn a_page_process_cannot_reach_anything() {
    let out = Command::new(PROGRAM)
        .arg(child::CHECK)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    println!("{said}");
    assert!(out.status.success(), "{said}");
    let open: Vec<&str> = said
        .lines()
        .filter(|l| !l.starts_with("espacios") && !l.ends_with(": no"))
        .filter(|l| *l != "abrir una foto en otro hilo: sí")
        .collect();
    assert_eq!(said.lines().count(), 9);
    assert!(said.contains("abrir una foto en otro hilo: sí"), "{said}");
    assert!(open.is_empty(), "{open:?}");
}

#[test]
fn draws_from_its_process() {
    let (mut p, rx) = start();
    p.send(ToPage::View {
        view: view(320.0, 200.0),
    });
    let url: Url = "liminal:prueba".parse().unwrap();
    p.desk.open(
        1,
        own_page(url, "<!doctype html><title>Hola</title><p>Hola".into()),
        None,
        (0.0, 0.0),
        false,
    );
    let mut title = String::new();
    let (size, damage) = until(&rx, |m| match m {
        ToShell::Title { title: t } => {
            title = t;
            None
        }
        ToShell::Frame {
            width,
            height,
            damage,
        } => Some(((width, height), damage)),
        _ => None,
    });
    assert_eq!((title.as_str(), size), ("Hola", (320, 200)));
    let mut pixels = lb_gfx::Pixmap::default();
    p.read_frame(size, &damage, &mut pixels).unwrap();
    assert_eq!(pixels.pixels[320 * 199], 0xffff_ffff);
    // What a page that has been taken over could say.
    for bad in [(0, 10), (100_000, 100_000), (4000, 4000)] {
        assert!(p.read_frame(bad, &damage, &mut pixels).is_err(), "{bad:?}");
    }
    p.read_frame(size, &[], &mut pixels).unwrap();
    for bad in [
        (-1, (0, (5, 5))),
        (0, (0, (321, 1))),
        (i32::MAX, (0, (i32::MAX, 1))),
    ] {
        assert!(p.read_frame(size, &[bad], &mut pixels).is_err(), "{bad:?}");
    }
}

/// Its process cannot read `/etc/localtime`, and it still has to know what time it is here and in other places.
#[test]
fn knows_the_time_here_and_elsewhere() {
    let (mut p, rx) = start();
    p.send(ToPage::View {
        view: view(320.0, 200.0),
    });
    let code = "const h = z => new Date(Date.UTC(2026, 0, 1, 12)).toLocaleTimeString('en-GB', {timeZone: z});\
        const all = () => [h(), h('America/Lima'), h('Europe/Madrid'), new Date(1767268800000).getTimezoneOffset(),\
        Intl.DateTimeFormat().resolvedOptions().timeZone].join(' ');";
    let html = format!(
        "<!doctype html><script>{code} addEventListener('message', e => document.title = all() + '|' + e.data)</script>\
        <iframe srcdoc=\"<script>{code} parent.postMessage(all(), '*')</script>\"></iframe>"
    );
    let mut page = own_page("https://ejemplo.test/".parse().unwrap(), html);
    page.head.headers = lb_net::Headers::default();
    page.head
        .headers
        .set("content-type", "text/html; charset=utf-8");
    p.desk.open(1, page, None, (0.0, 0.0), true);
    let title = until(&rx, |m| match m {
        ToShell::Title { title } => title.contains('|').then_some(title),
        ToShell::Console { text, .. } => panic!("{text}"),
        _ => None,
    });
    println!("{title}");
    let (outer, inner) = title.split_once('|').unwrap();
    assert_eq!(outer, inner);
    let parts: Vec<&str> = outer.split(' ').collect();
    assert_eq!(parts[1..3], ["07:00:00", "13:00:00"]);
    let zone = std::fs::canonicalize("/etc/localtime").ok();
    let zone = zone
        .as_ref()
        .and_then(|z| z.strip_prefix("/usr/share/zoneinfo").ok());
    if let Some(z) = zone.filter(|_| std::env::var_os("TZ").is_none()) {
        assert_eq!(parts[4], z.to_str().unwrap());
        let out = Command::new("date")
            .args(["-d", "@1767268800", "+%H:%M:%S"])
            .output()
            .unwrap();
        assert_eq!(parts[0], String::from_utf8_lossy(&out.stdout).trim());
    }
}

#[test]
fn one_that_dies_is_noticed_and_does_not_affect_others() {
    let (p, rx) = start();
    let (mut other, other_rx) = start();
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(p.id() as i32).unwrap(),
        rustix::process::Signal::KILL,
    )
    .unwrap();
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(10)),
        Ok(FromPage::Gone)
    ));
    other.send(ToPage::View {
        view: view(100.0, 100.0),
    });
    other.desk.open(
        1,
        own_page(
            "liminal:otra".parse().unwrap(),
            "<title>Sigue</title><p>.".into(),
        ),
        None,
        (0.0, 0.0),
        false,
    );
    until(&other_rx, |m| {
        (m == ToShell::Title {
            title: "Sigue".into(),
        })
        .then_some(())
    });
}

/// The allocator keeps what is freed between things in use, until the process, closed as it is, gives it back.
#[test]
fn what_a_page_frees_goes_back_to_the_system() {
    let (mut p, rx) = start();
    p.send(ToPage::View {
        view: view(320.0, 200.0),
    });
    let resident = |p: &Process| -> usize {
        let s = std::fs::read_to_string(format!("/proc/{}/statm", p.id())).unwrap();
        s.split(' ').nth(1).unwrap().parse::<usize>().unwrap() / 256
    };
    // One of each hundred texts stays, and with it the memory around. What comes after makes the collector run.
    let html = "<!doctype html><script>
        let a = Array.from({ length: 3e5 }, (_, i) => String(i).padEnd(120, 'x'));
        a = a.filter((_, i) => i % 100 == 0);
        setTimeout(() => {
            for (let i = 0, t; i < 8e5; i++) t = { i };
            document.title = 'suelta';
            setTimeout(() => document.title = 'sigue ' + a.length, 13000);
        }, 100);
    </script>";
    let mut page = own_page("https://ejemplo.test/".parse().unwrap(), html.into());
    page.head.headers = lb_net::Headers::default();
    page.head
        .headers
        .set("content-type", "text/html; charset=utf-8");
    p.desk.open(1, page, None, (0.0, 0.0), true);
    let title = |p: &mut Process, what: &str| {
        until(&rx, |m| match m {
            ToShell::Frame { .. } => {
                p.send(ToPage::Shown);
                None
            }
            ToShell::Title { title } => title.starts_with(what).then_some(title),
            ToShell::Console { text, .. } => panic!("{text}"),
            _ => None,
        })
    };
    title(&mut p, "suelta");
    let before = resident(&p);
    assert_eq!(title(&mut p, "sigue"), "sigue 3000");
    let after = resident(&p);
    println!("{before} MB, {after} MB");
    assert!(after + 30 < before, "{before} MB, {after} MB");
}

/// What scripts cannot count, such as the nodes themselves, is counted by the system: at worst, that page dies.
#[test]
fn a_page_that_grows_without_end_is_stopped() {
    let (mut p, rx) = start();
    let (mut other, other_rx) = start();
    p.send(ToPage::View {
        view: view(320.0, 200.0),
    });
    let code = "<p>a<script>for (;;) document.body.append(document.body.cloneNode(true))</script>";
    let mut page = own_page("http://ejemplo.test/".parse().unwrap(), code.into());
    page.head.headers.remove("content-security-policy");
    p.desk.open(1, page, None, (0.0, 0.0), true);
    let mut most = 0;
    let start = std::time::Instant::now();
    let end = loop {
        if let Ok(s) = std::fs::read_to_string(format!("/proc/{}/status", p.id())) {
            let k = s.lines().find_map(|l| {
                l.strip_prefix("VmRSS:")?
                    .trim()
                    .strip_suffix(" kB")?
                    .parse::<u64>()
                    .ok()
            });
            most = most.max(k.unwrap_or(0) >> 10);
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "ni termina ni muere"
        );
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(FromPage::Gone) => break "murió".to_string(),
            Ok(FromPage::Message(ToShell::Console { text, .. })) if text.contains("etuvi") => {
                break text;
            }
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(e) => panic!("{e}"),
        }
    };
    println!("{end}; llegó a {most} MB");
    assert!(most < 1200, "{most} MB");
    other.send(ToPage::View {
        view: view(100.0, 100.0),
    });
    other.desk.open(
        1,
        own_page(
            "liminal:otra".parse().unwrap(),
            "<title>Sigue</title><p>.".into(),
        ),
        None,
        (0.0, 0.0),
        false,
    );
    until(&other_rx, |m| {
        (m == ToShell::Title {
            title: "Sigue".into(),
        })
        .then_some(())
    });
}

/// Packed bodies are opened in a closed process for each site, and that one can only spoil its own.
#[test]
fn bodies_are_unpacked_apart() {
    use lb_net::{Cancel, Error, Request, Response, fetch::Fetcher};
    use lb_shell::unpack::Unpackers;
    use std::{
        collections::HashMap,
        io::{Read, Write},
        net::TcpListener,
        time::Instant,
    };
    let text: Vec<u8> = (0..4_000_000u32)
        .map(|n| (n.wrapping_mul(2_654_435_761) >> 27) as u8)
        .collect();
    let mut e = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
    e.write_all(&text).unwrap();
    let packed = Arc::new(e.finish().unwrap());
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut c in l.incoming().flatten() {
            let packed = packed.clone();
            std::thread::spawn(move || {
                let mut buf = [0; 4096];
                while c.read(&mut buf).is_ok_and(|n| n > 0) {
                    let head = format!(
                        "HTTP/1.1 200 X\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n",
                        packed.len()
                    );
                    let _ = c.write_all(&[head.as_bytes(), &packed].concat());
                }
            });
        }
    });
    let names: HashMap<_, _> = ["uno.example", "dos.example"]
        .map(|n| (n.to_string(), at))
        .into();
    let unpackers = Unpackers::new(PROGRAM.into());
    let apart = Fetcher::new(lb_net::Config {
        names: names.clone(),
        unpack: Some(unpackers.clone()),
        ..Default::default()
    })
    .unwrap();
    let here = Fetcher::new(lb_net::Config {
        names,
        ..Default::default()
    })
    .unwrap();
    let get = |f: &Arc<Fetcher>, host: &str| -> Result<Response, Error> {
        let url = format!("http://{host}:{}/", at.port()).parse().unwrap();
        f.fetch(Request::get(url), &Cancel::default())
    };
    assert!(*get(&apart, "uno.example").unwrap().body == text);
    assert!(*get(&apart, "dos.example").unwrap().body == text);
    let mut all = unpackers.processes();
    all.sort();
    let sites: Vec<_> = all.iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(sites.len(), 2, "{all:?}");
    assert_ne!(sites[0], sites[1]);
    for (_, id) in &all {
        let status = std::fs::read_to_string(format!("/proc/{id}/status")).unwrap();
        let field = |n: &str| {
            status
                .lines()
                .find_map(|l| l.strip_prefix(n))
                .unwrap_or("")
                .trim()
                .to_string()
        };
        // Closed by its own hand before the first byte.
        assert_eq!((&*field("Seccomp:"), &*field("NoNewPrivs:")), ("2", "1"));
        println!("memoria {}", field("VmRSS:"));
    }
    for (name, f) in [("aquí", &here), ("aparte", &apart)] {
        let start = Instant::now();
        for _ in 0..10 {
            get(f, "uno.example").unwrap();
        }
        println!("{name}: {:?} por 4 MB", start.elapsed() / 10);
    }
    // One that dies does not take the browser with it, and the next body has another.
    let many: Vec<_> = (0..40)
        .map(|_| {
            let (f, url) = (
                apart.clone(),
                format!("http://uno.example:{}/", at.port())
                    .parse()
                    .unwrap(),
            );
            std::thread::spawn(move || f.fetch(Request::get(url), &Cancel::default()))
        })
        .collect();
    std::thread::sleep(Duration::from_millis(30));
    for (_, id) in unpackers.processes() {
        let id = rustix::process::Pid::from_raw(id as i32).unwrap();
        let _ = rustix::process::kill_process(id, rustix::process::Signal::KILL);
    }
    for t in many {
        match t.join().unwrap() {
            Ok(r) => assert!(*r.body == text),
            Err(e) => assert!(matches!(e, Error::Unpack), "{e:?}"),
        }
    }
    let start = Instant::now();
    assert!(*get(&apart, "uno.example").unwrap().body == text);
    println!("con proceso nuevo: {:?}", start.elapsed());
    // Without anything to do, they go away.
    let end = Instant::now() + Duration::from_secs(20);
    while !unpackers.processes().is_empty() {
        assert!(Instant::now() < end, "siguen abiertos");
        std::thread::sleep(Duration::from_millis(200));
    }
}
