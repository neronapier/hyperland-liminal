//! The frames of other sites, each one in its process: a page has to notice nothing of it, whatever they do.
#[allow(dead_code)]
mod comun;
#[path = "../examples/servir.rs"]
#[allow(dead_code)]
mod servir;
use comun::{NONE, Window};
use lb_page::protocol::{Hole, Input, ToFrame, ToShell};
use std::{net::SocketAddr, path::Path, time::Duration};

fn window(name: &str, apart: bool) -> Window {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    Window::with(folder, false, (1000.0, 700.0), apart)
}

/// Serves some pages. In them, `OTRO` is the same server with the name of another site.
fn serve(name: &str, pages: &[(&str, &str)]) -> SocketAddr {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-web"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let at = servir::serve(folder.clone(), 0);
    let other = format!("http://localhost:{}", at.port());
    let same = format!("http://{at}");
    for (file, text) in pages {
        let text = text.replace("OTRO", &other).replace("ESTE", &same);
        std::fs::write(folder.join(file), format!("<!doctype html>{text}")).unwrap();
    }
    at
}

fn open(w: &mut Window, at: SocketAddr, page: &str) {
    let url = format!("http://{at}/{page}").parse().unwrap();
    w.app.new_tab(Some(url), true);
    w.loaded();
}

fn hear(w: &mut Window, what: &str) {
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while !w.said.iter().any(|t| t.contains(what)) {
        assert!(std::time::Instant::now() < end, "«{what}»: {:?}", w.said);
        w.pump(Duration::from_millis(20));
    }
}

fn quiet(w: &mut Window) {
    for _ in 0..12 {
        w.pump(Duration::from_millis(20));
    }
}

fn color(w: &mut Window, x: f32, y: f32) -> u32 {
    w.app.draw();
    let p = w.app.pixels();
    p.pixels[y as usize * p.width as usize + x as usize] & 0xff_ffff
}

fn paint(w: &mut Window, (x, y): (f32, f32), right: u32) {
    w.until(&format!("el color {right:06x}"), |a| {
        a.draw();
        let p = a.pixels();
        p.pixels[y as usize * p.width as usize + x as usize] & 0xff_ffff == right
    });
}

#[test]
fn a_page_does_not_notice() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
    let at = servir::serve(folder.canonicalize().unwrap(), 0);
    for apart in [false, true] {
        let mut w = window(&format!("marcos-{apart}"), apart);
        let url = format!("http://{at}/paginas/api/marcos.html").parse();
        w.app.new_tab(Some(url.unwrap()), true);
        let mut most = 0;
        w.until("el final", |a| {
            most = most.max(a.tab().unwrap().guest_processes().len());
            a.tab().unwrap().progress == 1.0
        });
        let end = std::time::Instant::now() + Duration::from_secs(60);
        while !w.said.iter().any(|t| t.starts_with("FIN")) {
            assert!(std::time::Instant::now() < end, "{:#?}", w.said);
            w.pump(Duration::from_millis(20));
            most = most.max(w.app.tab().unwrap().guest_processes().len());
        }
        assert!(
            w.said.last().unwrap().ends_with(" 0 mal"),
            "{apart}: {:#?}",
            w.said
        );
        assert_eq!(most > 0, apart);
    }
}

const HOST: &str = "<body style='margin:0;background:#0000ff;height:3000px'>
    <iframe id=m name=m src='OTRO/dentro.html' style='position:absolute;left:100px;top:100px;width:300px;height:200px;border:0'></iframe>
    <div style='position:absolute;left:300px;top:200px;width:300px;height:300px;background:#00ff00'></div>
    <script>addEventListener('scroll', () => console.log('fuera ' + scrollY)); addEventListener('message', e => console.log('dice ' + e.data + ' ' + (e.source === m.contentWindow) + ' ' + e.origin));</script>";
const GUEST: &str = "<body style='margin:0;background:#ff0000;height:260px'>
    <input id=c style='position:absolute;left:10px;top:10px;width:100px'>
    <script>
    addEventListener('mousedown', e => { console.log('toca ' + e.clientX + ' ' + e.clientY); });
    addEventListener('click', e => { if (e.clientY > 100) { document.body.style.background = '#ffff00'; parent.postMessage('hola', '*'); } });
    c.oninput = () => console.log('escribe ' + c.value);
    addEventListener('scroll', () => console.log('dentro ' + scrollY));
    </script>";

/// Drawing, mouse, keyboard, focus, wheel, size and what happens when it falls.
#[test]
fn it_is_used_as_if_it_were_there() {
    let at = serve("uso", &[("index.html", HOST), ("dentro.html", GUEST)]);
    for apart in [false, true] {
        let mut w = window(&format!("uso-{apart}"), apart);
        open(&mut w, at, "index.html");
        let r = w.app.page_rect();
        let on = |x: f32, y: f32| (r.x + x, r.y + y);
        // What is over it in the page is still over it.
        paint(&mut w, on(150.0, 180.0), 0xff_0000);
        paint(&mut w, on(350.0, 250.0), 0x00_ff00);
        paint(&mut w, on(50.0, 50.0), 0x00_00ff);
        let (x, y) = on(150.0, 250.0);
        w.press(x, y, 0);
        hear(&mut w, "toca 50 150");
        let said = format!("dice hola true http://localhost:{}", at.port());
        hear(&mut w, &said);
        paint(&mut w, on(150.0, 180.0), 0xff_ff00);
        let (x, y) = on(130.0, 120.0);
        w.press(x, y, 0);
        w.write("ñu");
        hear(&mut w, "escribe ñu");
        // First what is inside; when it ends, what is outside.
        w.app.wheel(0.0, 60.0, false, NONE);
        hear(&mut w, "dentro 60");
        assert!(!w.said.iter().any(|t| t.starts_with("fuera")));
        w.app.wheel(0.0, 40.0, false, NONE);
        hear(&mut w, "fuera 40");
        let (x, y) = on(700.0, 50.0);
        w.press(x, y, 0);
        w.photo(&format!("marcos-{apart}"));
        assert_eq!(
            w.app.tab().unwrap().guest_processes().len(),
            usize::from(apart)
        );
    }
}

#[test]
fn if_it_falls_the_page_goes_on() {
    let at = serve("caida", &[("index.html", HOST), ("dentro.html", GUEST)]);
    let mut w = window("caida", true);
    open(&mut w, at, "index.html");
    let r = w.app.page_rect();
    paint(&mut w, (r.x + 150.0, r.y + 180.0), 0xff_0000);
    // One that lies about what it draws goes away too.
    let lie = ToShell::Picture {
        width: 10,
        height: 10,
        damage: vec![(0, (0, (10, 10)))],
        pixels: lb_page::wire::Blob(vec![0; 3].into()),
    };
    w.app.pretend_frame(0, 0, lie);
    assert!(w.app.tab().unwrap().guest_processes().is_empty());
    quiet(&mut w);
    assert!(!w.app.tab().unwrap().crashed);
    assert_ne!(color(&mut w, r.x + 150.0, r.y + 180.0), 0xff_0000);
    w.photo("marcos-caido");
    w.app.pointer_move(r.x + 700.0, r.y + 300.0, NONE);
    w.app.wheel(0.0, 40.0, false, NONE);
    hear(&mut w, "fuera");
}

/// What leaves the frame, and only if the person has touched it.
#[test]
fn what_it_takes_to_other_places() {
    let going = "<title>dentro</title><body style='margin:0;height:200px;background:#ff0000'><script>
        const how = location.search.slice(1); const go = () => {
            if (how == 'top') top.location = 'ESTE/fin.html';
            if (how == 'enlace') { const a = document.createElement('a'); a.target = '_top'; a.href = 'ESTE/fin.html'; a.click(); }
            if (how == 'ventana') { const v = open('ESTE/ventana.html'); console.log('abre ' + !!v); addEventListener('message', e => console.log('responde ' + e.data + ' ' + (e.source === v))); }
        };
        console.log('listo'); go(); console.log('sola'); addEventListener('click', go);</script>";
    let at = serve(
        "salidas",
        &[
            ("sale.html", going),
            ("fin.html", "<title>fin</title>x"),
            (
                "ventana.html",
                "<title>ventana</title><script>opener.postMessage('aquí', '*')</script>x",
            ),
            (
                "caja.html",
                "<title>caja</title><iframe sandbox='allow-scripts' src='OTRO/sale.html?top' style='position:absolute;left:0;top:0;width:300px;height:200px;border:0'></iframe>",
            ),
            (
                "top.html",
                "<title>una</title><iframe src='OTRO/sale.html?top' style='position:absolute;left:0;top:0;width:300px;height:200px;border:0'></iframe>",
            ),
            (
                "enlace.html",
                "<title>una</title><iframe src='OTRO/sale.html?enlace' style='position:absolute;left:0;top:0;width:300px;height:200px;border:0'></iframe>",
            ),
            (
                "ventanas.html",
                "<title>una</title><iframe src='OTRO/sale.html?ventana' style='position:absolute;left:0;top:0;width:300px;height:200px;border:0'></iframe>",
            ),
        ],
    );
    for (page, right) in [
        ("top.html", "fin"),
        ("enlace.html", "fin"),
        ("caja.html", "caja"),
        ("ventanas.html", "ventana"),
    ] {
        let mut w = window(&format!("salidas-{page}"), true);
        open(&mut w, at, page);
        hear(&mut w, "sola");
        quiet(&mut w);
        let before = w.app.tab().unwrap().title.clone();
        assert_ne!(before, "fin", "{page}: sin tocarla");
        assert_eq!(w.app.tabs.len(), 1, "{page}");
        let r = w.app.page_rect();
        w.press(r.x + 100.0, r.y + 100.0, 0);
        quiet(&mut w);
        w.until(page, |a| a.tab().unwrap().title == right);
        if right == "ventana" {
            hear(&mut w, "abre true");
            hear(&mut w, "responde aquí true");
        }
    }
}

/// Each site has one, and no page has as many as it wants.
/// Whatever is on its way when another tab is looked at, the page and its frame are there when coming back.
#[test]
fn a_tab_with_frames_can_be_left_at_any_moment() {
    let at = serve(
        "dejar",
        &[
            ("dentro.html", "<body style='background:#00f'>"),
            (
                "fuera.html",
                "<body style='margin:0;background:lime'><iframe src='OTRO/dentro.html' style='border:0;width:300px;\
                 height:200px'></iframe>",
            ),
        ],
    );
    let mut w = window("dejar", true);
    open(&mut w, at, "dentro.html");
    for wait in [false, true] {
        let mut left = 0;
        loop {
            let url = format!("http://{at}/fuera.html").parse().unwrap();
            w.app.new_tab(Some(url), true);
            let mut n = 0;
            let late = w.hold(|_| {
                n += 1;
                n > left
            });
            let Some(late) = late else { break };
            println!("tras {left} mensajes, sin prisa por volver: {wait}");
            w.app.show_tab(0);
            w.app.event(late);
            if wait {
                quiet(&mut w);
            }
            w.app.show_tab(1);
            paint(&mut w, (900.0, 600.0), 0x00ff00);
            paint(&mut w, (150.0, 200.0), 0x0000ff);
            w.loaded();
            w.app.close_tab(1);
            left += 1;
        }
        assert!(left > 5, "{left}");
    }
}

#[test]
fn there_is_an_end_to_the_processes() {
    let many: String = (1..=20)
        .map(|n| format!("<iframe src='http://127.0.0.{n}:PUERTO/dentro.html'></iframe>").repeat(2))
        .collect();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("muchos-web");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let l = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let many = many.replace("PUERTO", &port.to_string());
            std::thread::spawn(move || {
                use std::io::{BufRead, Write};
                let mut r = std::io::BufReader::new(c.try_clone().unwrap());
                let mut first = String::new();
                let _ = r.read_line(&mut first);
                let mut line = String::new();
                while line != "\r\n" {
                    line.clear();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                }
                let body = match first.contains("dentro") {
                    true => "<script>console.log('estoy ' + location.host)</script>x",
                    false => &many,
                };
                let head = "HTTP/1.1 200 X\r\nContent-Type: text/html\r\nConnection: close\r\n";
                let _ = write!(&c, "{head}Content-Length: {}\r\n\r\n{body}", body.len());
            });
        }
    });
    let mut w = window("muchos", true);
    open(
        &mut w,
        SocketAddr::from(([127, 0, 0, 1], port)),
        "index.html",
    );
    let count = |w: &Window| w.said.iter().filter(|t| t.starts_with("estoy")).count();
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while count(&w) < 40 {
        assert!(std::time::Instant::now() < end, "{}", count(&w));
        w.pump(Duration::from_millis(20));
    }
    assert_eq!(w.app.tab().unwrap().guest_processes().len(), 12);
    let url = format!("http://127.0.0.1:{port}/dentro.html");
    w.app.open(url.parse().unwrap());
    w.until("quedarse solo", |a| {
        a.tab().unwrap().guest_processes().is_empty()
    });
}

/// A page, or a frame, whose process has been taken.
#[test]
fn neither_believes_the_other() {
    let at = serve("ajenos", &[("index.html", HOST), ("dentro.html", GUEST)]);
    let mut w = window("ajenos", true);
    open(&mut w, at, "index.html");
    let r = w.app.page_rect();
    paint(&mut w, (r.x + 150.0, r.y + 180.0), 0xff_0000);
    let host = w
        .app
        .tab()
        .unwrap()
        .process()
        .unwrap()
        .desk
        .document()
        .unwrap();
    let frame = (1u64 << 40..(1 << 40) + 200).collect::<Vec<_>>();
    // A click that nobody has done does not count: the frame opens nothing.
    for f in &frame {
        let input = Input::Down {
            x: 50.0,
            y: 150.0,
            button: 0,
            clicks: 1,
            mods: NONE,
        };
        let order = ToFrame::Input { input };
        w.app.pretend(0, ToShell::Order { frame: *f, order });
    }
    hear(&mut w, "toca 50 150");
    let url: lb_net::Url = format!("http://localhost:{}/dentro.html", at.port())
        .parse()
        .unwrap();
    let out = |document, new_tab| ToShell::Navigate {
        document,
        url: url.clone(),
        method: "GET".into(),
        body: Default::default(),
        kind: String::new(),
        replace: false,
        new_tab,
        user: true,
    };
    let before = w.url();
    for document in (0..50).chain([host]).chain(1 << 41..(1 << 41) + 200) {
        w.app.pretend_frame(0, 0, out(document, true));
        for peer in [u64::MAX, u64::MAX - 1] {
            let url = Some(url.clone());
            w.app.pretend_frame(
                0,
                0,
                ToShell::Steer {
                    document,
                    peer,
                    url,
                },
            );
        }
        w.app.pretend_frame(
            0,
            0,
            ToShell::Shut {
                document,
                peer: None,
            },
        );
    }
    // Nor does it give orders to the page around, nor to the window.
    for m in [
        ToShell::Title {
            title: "falso".into(),
        },
        ToShell::Go { steps: -1 },
        ToShell::Clipboard {
            text: "falso".into(),
            html: String::new(),
        },
        ToShell::Paste,
        ToShell::Entry {
            url: url.clone(),
            state: None,
            replace: true,
        },
        ToShell::Frame {
            width: 9,
            height: 9,
            damage: vec![],
        },
        ToShell::Order {
            frame: frame[0],
            order: ToFrame::Leave,
        },
        ToShell::Settle {
            frame: frame[0],
            document: host,
            scripts: true,
            sandbox: None,
            hole: Hole::default(),
        },
    ] {
        w.app.pretend_frame(0, 0, m);
    }
    quiet(&mut w);
    let tab = w.app.tab().unwrap();
    assert_eq!(
        (w.app.tabs.len(), tab.title.as_str(), tab.crashed),
        (1, "", false)
    );
    assert_eq!(w.url(), before);
    assert!(!w.effects.iter().any(|e| matches!(
        e,
        lb_shell::app::Effect::Clipboard(_) | lb_shell::app::Effect::Paste
    )));
    assert_eq!(w.app.tab().unwrap().guest_processes().len(), 1);
    // Pictures without end do not fill the page around: they count one by one.
    for _ in 0..200 {
        let whole = ToShell::Picture {
            width: 1000,
            height: 1000,
            damage: vec![(0, (0, (1000, 1000)))],
            pixels: lb_page::wire::Blob(vec![9; 4_000_000].into()),
        };
        w.app.pretend_frame(0, 0, whole);
    }
    quiet(&mut w);
    assert!(!w.app.tab().unwrap().crashed);
}

/// A photo of one color, and the same one spoiled after its head.
fn photos(name: &str, side: u32) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-web"));
    let all = image::RgbaImage::from_pixel(side, side, image::Rgba([0, 255, 0, 255]));
    let good = folder.join("foto.png");
    all.save(&good).unwrap();
    let mut bytes = std::fs::read(good).unwrap();
    bytes[45..].fill(0x55);
    std::fs::write(folder.join("rota.png"), bytes).unwrap();
}

/// What its process has come to need, in MB.
fn most(w: &Window, guest: bool) -> usize {
    let t = w.app.tab().unwrap();
    let id = if guest {
        t.guest_processes()[0]
    } else {
        t.process().unwrap().id()
    };
    let s = std::fs::read_to_string(format!("/proc/{id}/status")).unwrap();
    let l = s.lines().find(|l| l.starts_with("VmHWM")).unwrap();
    let kb = l.split_whitespace().nth(1).unwrap();
    kb.parse::<usize>().unwrap() / 1024
}
fn resident(w: &Window) -> usize {
    let id = w.app.tab().unwrap().guest_processes()[0];
    let s = std::fs::read_to_string(format!("/proc/{id}/statm")).unwrap();
    s.split(' ').nth(1).unwrap().parse::<usize>().unwrap() / 256
}

/// Those of a frame are of its process: they are opened when they are near, not before, and are let go.
#[test]
fn photos_in_a_frame_are_opened_late() {
    // Open, it takes 100 MB.
    let host = "<body style='margin:0;background:#0000ff'>
        <iframe src='OTRO/dentro.html' style='width:300px;height:200px;border:0'></iframe>";
    let guest = "<body style='margin:0;background:#ff0000'><div style='height:3000px'></div>
        <img src=foto.png style='display:block;width:300px;height:200px' onload='console.log(`llega ${this.naturalWidth}`)'>
        <script>addEventListener('scroll', () => console.log('dentro ' + scrollY));</script>";
    let at = serve("fotos", &[("index.html", host), ("dentro.html", guest)]);
    photos("fotos", 5000);
    let mut w = window("fotos", true);
    open(&mut w, at, "index.html");
    hear(&mut w, "llega 5000");
    let r = w.app.page_rect();
    paint(&mut w, (r.x + 150.0, r.y + 100.0), 0xff_0000);
    quiet(&mut w);
    let before = most(&w, true);
    w.app.pointer_move(r.x + 150.0, r.y + 100.0, NONE);
    w.app.wheel(0.0, 5000.0, false, NONE);
    paint(&mut w, (r.x + 150.0, r.y + 100.0), 0x00_ff00);
    let after = most(&w, true);
    // The page around only has what is seen of it.
    let page = most(&w, false);
    let end = std::time::Instant::now() + Duration::from_secs(20);
    while resident(&w) + 80 > after && std::time::Instant::now() < end {
        w.pump(Duration::from_millis(100));
    }
    let left = resident(&w);
    println!("antes {before}, al verla {after}, después {left}; la página {page} MB");
    assert!(before + 80 < after, "{before} {after}");
    assert!(left + 80 < after, "{left} {after}");
    assert!(page + 80 < after, "{page} {after}");
    paint(&mut w, (r.x + 150.0, r.y + 100.0), 0x00_ff00);
}

/// A large photo that is broken shows its `alt`, as one that does not come: alone, inside a frame of the same process and
/// of another one, and when it comes into sight.
#[test]
fn a_broken_photo_shows_its_alt() {
    let show = |src: &str| {
        format!(
            "<body style='margin:0;font:20px sans-serif'><img src={src} alt='Una playa al atardecer'><p>Lo que sigue</p>
            <div style='height:3000px'></div><img src={src}?2 alt='Otra playa, más abajo'>"
        )
    };
    let around = "<iframe src='DONDE' style='width:600px;height:300px;border:0'></iframe>";
    let (bad, none) = (show("rota.png"), show("nada.png"));
    let pages = [("sola", "ESTE"), ("dentro", "ESTE"), ("fuera", "OTRO")];
    let host = |of: &str, page: &str| around.replace("DONDE", &format!("{of}/{page}"));
    let texts: Vec<(String, String)> = vec![
        ("sola-rota.html".into(), bad.clone()),
        ("sola-nada.html".into(), none.clone()),
        ("dentro-rota.html".into(), host("ESTE", "sola-rota.html")),
        ("dentro-nada.html".into(), host("ESTE", "sola-nada.html")),
        ("fuera-rota.html".into(), host("OTRO", "sola-rota.html")),
        ("fuera-nada.html".into(), host("OTRO", "sola-nada.html")),
    ];
    let texts: Vec<_> = texts
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let at = serve("rotas", &texts);
    // It fits: until one is near it is not known that it is broken, and it has its size.
    photos("rotas", 400);
    for (kind, _) in pages {
        let mut seen = vec![];
        for how in ["rota", "nada"] {
            let mut w = window(&format!("rotas-{kind}-{how}"), true);
            open(&mut w, at, &format!("{kind}-{how}.html"));
            quiet(&mut w);
            let r = w.app.page_rect();
            let mut looks = vec![];
            for down in [0.0, 9000.0] {
                w.app.pointer_move(r.x + 300.0, r.y + 150.0, NONE);
                w.app.wheel(0.0, down, false, NONE);
                quiet(&mut w);
                quiet(&mut w);
                w.photo(&format!("rotas-{kind}-{how}-{down}"));
                w.app.draw();
                let p = w.app.pixels();
                let rows = r.y as usize..(r.y + r.height) as usize;
                let part = |y: usize| &p.pixels[y * p.width as usize..][..580];
                looks.push(rows.flat_map(|y| part(y).to_vec()).collect::<Vec<u32>>());
            }
            seen.push(looks);
        }
        for n in 0..2 {
            // There is a text, and it is that of the photo that never came.
            assert!(seen[1][n].iter().any(|p| p & 0xff < 0x60), "{kind} {n}");
            assert!(seen[0][n] == seen[1][n], "{kind} {n}");
        }
    }
}
