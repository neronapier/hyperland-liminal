#[path = "../examples/servir.rs"]
#[allow(dead_code)]
mod servir;

mod comun;
use comun::*;
use lb_page::protocol::ToShell;
use lb_shell::{
    app::{Effect, Event},
    pages,
    process::FromPage,
};

#[test]
fn opens_goes_back_and_keeps_tabs_apart() {
    let mut w = Window::new("ida-y-vuelta", true, (1366.0, 768.0));
    w.app.new_tab(None, true);
    w.loaded();
    w.photo("nueva-oscuro");
    // The bar has the focus from the start.
    w.write(&page("basica.html"));
    w.photo("escribiendo");
    w.key("Enter", NONE);
    w.until("el título", |a| a.tab().unwrap().title == "Página básica");
    w.loaded();
    w.photo("basica");
    let first = w.url();
    assert!(first.ends_with("/basica.html"), "{first}");
    assert!(w.app.can_go(-1) && !w.app.can_go(1));
    w.key("ArrowLeft", ALT);
    w.until("volver", |a| {
        a.tab().unwrap().url().unwrap().to_string() == pages::HOME && a.can_go(1)
    });
    w.loaded();
    w.key("ArrowRight", ALT);
    w.until("avanzar", |a| a.tab().unwrap().title == "Página básica");
    w.loaded();

    w.key("t", CTRL);
    w.loaded();
    assert_eq!((w.app.tabs.len(), w.app.active), (2, 1));
    let ids: Vec<u32> = w
        .app
        .tabs
        .iter()
        .map(|t| t.process().unwrap().id())
        .collect();
    assert_ne!(ids[0], ids[1]);
    w.key("w", CTRL);
    assert_eq!(w.app.tabs.len(), 1);
    w.photo("vuelta");
    w.key("w", CTRL);
    assert!(w.effects.contains(&Effect::Quit));
}

#[test]
fn a_page_that_fails_does_not_take_the_window() {
    let mut w = Window::new("fallo", false, (1000.0, 640.0));
    w.app.new_tab(None, true);
    w.loaded();
    w.app.open_text(&page("basica.html"), true);
    w.loaded();
    assert!(
        !w.app.can_go(-1),
        "una pestaña nueva no tiene adónde volver"
    );
    let id = w.app.tab().unwrap().process().unwrap().id();
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(id as i32).unwrap(),
        rustix::process::Signal::KILL,
    )
    .unwrap();
    w.until("el aviso", |a| a.tab().unwrap().crashed);
    assert!(!w.app.tabs[0].crashed);
    w.photo_anyway("fallo-claro");
    w.key("r", CTRL);
    w.until("volver a abrirla", |a| !a.tab().unwrap().crashed);
    w.loaded();
    w.photo("basica-claro");
}

#[test]
fn menus_and_panels() {
    let mut w = Window::new("menus", false, (1100.0, 700.0));
    w.app.new_tab(None, true);
    w.loaded();
    w.app.open_text(&page("basica.html"), false);
    w.loaded();
    w.key("d", CTRL);
    assert_eq!(w.app.profile.bookmarks.len(), 1);
    w.key("F10", NONE);
    w.photo("menu-claro");
    w.key("Escape", NONE);
    w.key("f", CTRL);
    w.write("párrafo");
    w.until("encontrarlo", |a| a.ui.found == Some((1, 1)));
    w.photo("buscar-claro");
    w.key("Escape", NONE);
    w.key("l", CTRL);
    w.write("bás");
    w.photo("sugerencias-claro");
    w.key("Escape", NONE);
    w.key("Escape", NONE);
    w.app.ask_clear();
    w.photo("pregunta-claro");
    w.key("Escape", NONE);
    assert_eq!(w.app.profile.visits.len(), 1);
    w.app.open_text("https://no-existe.invalid/", false);
    w.loaded();
    w.photo("error-claro");
    w.key("h", CTRL);
    w.loaded();
    w.photo("historial-claro");
    w.app.save();
    assert!(w.folder.join("perfil/historial.json").exists());
}

#[test]
fn wheel_keys_and_links_move_the_page() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../web");
    let at = servir::serve(root, 0);
    let mut w = Window::new("rueda", true, (1580.0, 850.0));
    w.app.open_text(&format!("http://{at}/index.html"), true);
    w.loaded();
    w.photo("rueda-0");
    let scroll = |w: &Window| w.app.tab().unwrap().scroll().1;
    w.app.pointer_move(800.0, 600.0, NONE);
    for _ in 0..4 {
        w.app.wheel(0.0, 100.0, false, NONE);
    }
    w.until("la rueda", |a| a.tab().unwrap().scroll().1 == 400.0);
    w.photo("rueda-1");
    w.key("End", NONE);
    w.until("el final", |a| a.tab().unwrap().scroll().1 > 5000.0);
    w.key("Home", CTRL);
    w.until("el principio", |a| a.tab().unwrap().scroll().1 == 0.0);
    assert_eq!(scroll(&w), 0.0);
    w.press(1130.0, 170.0, 0);
    w.until("ir al enlace", |a| {
        a.tab().unwrap().url().unwrap().fragment() == Some("programas")
    });
    w.loaded();
    w.photo("rueda-2");
    // The title of that part is seen, not the end of the page.
    let end = scroll(&w);
    assert!((2500.0..5000.0).contains(&end), "{end}");
    w.app
        .open_text(&format!("http://{at}/no-existe.html"), false);
    w.loaded();
    w.photo("sin-pagina");
}

/// The button of a video opens a menu of the browser, and only what the person chooses there goes to the player.
#[test]
fn a_video_can_be_opened_in_the_player() {
    use lb_shell::player::{self, Address};
    let mut w = Window::new("video", false, (1000.0, 760.0));
    w.app.open_text(&page("video.html"), true);
    w.loaded();
    w.photo("video");
    let top = w.app.page_rect().y;
    let address = "https://videos.invalid/pel%C3%ADcula.mp4?a=1&b=--no";
    // Out of the button there is nothing, nor when something of the page is over it.
    for (x, y) in [(60.0, 60.0), (240.0, 270.0 * 2.5 + 40.0)] {
        w.press(x, top + y, 0);
        w.pump(std::time::Duration::from_millis(300));
        w.pump(std::time::Duration::from_millis(100));
        assert!(!w.app.has_menu(), "{x} {y}");
    }
    w.press(240.0, top + 135.0, 0);
    w.until("el menú", |a| a.has_menu());
    w.photo("video-menu");
    if player::is_there() {
        w.key("ArrowDown", NONE);
        w.key("Enter", NONE);
        let url = address.parse().unwrap();
        let wanted = Effect::Play(Address::new(&url).unwrap());
        assert!(w.effects.contains(&wanted), "{:?}", w.effects);
    }
    // The second one, with the other button: the `<source>` that can be opened.
    w.press(240.0, top + 405.0, 2);
    w.until("el otro menú", |a| a.has_menu());
    w.key("ArrowDown", NONE);
    w.key("ArrowDown", NONE);
    w.key("Enter", NONE);
    let copied = Effect::Clipboard("http://videos.invalid/otra.webm".into());
    if player::is_there() {
        assert!(w.effects.contains(&copied), "{:?}", w.effects);
    }
}

/// The shape of the mouse goes by what it has under it, although it is the page that moves.
#[test]
fn the_cursor_follows_the_page() {
    use lb_page::protocol::Cursor;
    let last = |w: &Window| {
        let mut cursors = w.effects.iter().filter_map(|e| match e {
            Effect::Cursor(c) => Some(*c),
            _ => None,
        });
        cursors.next_back()
    };
    let mut w = Window::new("cursor", false, (1000.0, 640.0));
    w.app.open_text(&page("cursor.html"), true);
    w.loaded();
    w.app.pointer_move(300.0, 300.0, NONE);
    w.until("la mano", |a| a.tab().unwrap().cursor == Cursor::Pointer);
    // They are two messages: one can be seen without the other for a moment.
    w.until("quitar el enlace", |a| {
        let t = a.tab().unwrap();
        t.cursor == Cursor::Default && t.hover.is_empty()
    });
    w.until("ponerlo otra vez", |a| {
        let t = a.tab().unwrap();
        t.cursor == Cursor::Pointer && t.hover.ends_with("basica.html")
    });
    w.press(300.0, 300.0, 0);
    w.until("ir a otra página", |a| {
        a.tab().unwrap().title == "Página básica"
    });
    w.loaded();
    w.pump(std::time::Duration::from_millis(300));
    assert_ne!(last(&w), Some(Cursor::Pointer));
}

/// A name that nobody knows, or that nobody wants to answer for, ends in a page that says so. Meanwhile the window works.
#[test]
fn a_server_that_is_not_found_does_not_block() {
    let mut w = Window::new("sin-servidor", false, (1000.0, 700.0));
    let start = std::time::Instant::now();
    w.app.open_text("https://no-existe.example/", true);
    w.pump(std::time::Duration::from_millis(100));
    // Another tab while the first one waits.
    w.key("t", CTRL);
    w.loaded();
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
    w.key("Tab", CTRL);
    w.until("decir que no lo encuentra", |a| {
        a.tab()
            .is_some_and(|t| t.url().is_some_and(|u| u.host().is_some()) && !t.is_loading())
    });
    w.loaded();
    println!("{} ms", start.elapsed().as_millis());
    assert!(start.elapsed() < std::time::Duration::from_secs(15));
    w.photo("sin-servidor");
}

/// What a page has drawn can arrive when another tab is already the one that is seen. When it is seen again it has to be
/// asked for: the page believes that it has already done it, and would stay blank for ever.
#[test]
fn the_first_drawing_can_arrive_late() {
    let mut w = Window::new("tarde", false, (1000.0, 700.0));
    w.app.open_text("liminal:nueva", true);
    let first = w.app.tab().unwrap().id;
    let late = w.hold(|e| {
        let Event::Page { tab, what, .. } = e else {
            return false;
        };
        *tab == first && matches!(what, FromPage::Message(ToShell::Frame { .. }))
    });
    w.app.new_tab(None, true);
    w.app.event(late.expect("no dibujó nada"));
    w.loaded();
    w.app.show_tab(0);
    assert_eq!(w.app.tab().unwrap().id, first);
    w.loaded();
}

/// The same with anything else that is on its way: whatever it is, nothing is lost by looking at another tab.
#[test]
fn a_tab_can_be_left_at_any_moment() {
    let mut w = Window::new("cualquiera", false, (1000.0, 700.0));
    w.app.open_text("liminal:nueva", true);
    w.loaded();
    for wait in [false, true] {
        let mut left = 0;
        loop {
            w.app
                .new_tab(Some("liminal:historial".parse().unwrap()), true);
            let mut n = 0;
            let late = w.hold(|_| {
                n += 1;
                n > left
            });
            let Some(late) = late else { break };
            println!("tras {left} mensajes, sin prisa por volver: {wait}");
            w.app.show_tab(0);
            w.app.event(late);
            for _ in 0..if wait { 20 } else { 0 } {
                w.pump(std::time::Duration::from_millis(10));
            }
            w.app.show_tab(1);
            w.loaded();
            w.app.close_tab(1);
            left += 1;
        }
        assert!(left > 3, "{left}");
    }
}

/// What pages make by themselves to be saved: "export", "download as".
#[test]
fn what_a_page_makes_can_be_saved() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/paginas");
    let at = servir::serve(folder.canonicalize().unwrap(), 0);
    let mut w = Window::new("blob", true, (1000.0, 700.0));
    let url = format!("http://{at}/portapapeles.html").parse();
    w.app.new_tab(Some(url.unwrap()), true);
    w.loaded();
    w.press(500.0, 400.0, 0);
    let file = w.folder.join("descargas/datos.txt");
    w.until("el archivo", |_| {
        std::fs::read(&file).is_ok_and(|b| b == b"hola")
    });
}

#[test]
fn what_was_open_comes_back() {
    use lb_net::Url;
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let asked = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let log = asked.clone();
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader, Write};
        for mut c in l.incoming().flatten() {
            let mut lines = BufReader::new(c.try_clone().unwrap()).lines();
            let first = lines.next().unwrap().unwrap_or_default();
            while lines.next().is_some_and(|l| l.is_ok_and(|l| !l.is_empty())) {}
            let path = first.split(' ').nth(1).unwrap_or_default().to_string();
            let _ = write!(
                c,
                "HTTP/1.1 200 X\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n\
                <title>{path}</title><p style=height:3000px>a<script>if ({}) {{ history.pushState({{n: 7}}, '', '/estado'); }} \
                document.title += ' ' + JSON.stringify(history.state)</script>",
                path == "/dos",
            );
            if path != "/favicon.ico" {
                log.lock().unwrap().push(path);
            }
        }
    });
    let page = |p: &str| -> Url { format!("http://{at}{p}").parse().unwrap() };
    let size = (900.0, 600.0);
    let mut w = Window::new("sesion", false, size);
    assert!(!w.app.restore(true));
    w.app.new_tab(Some(page("/uno")), true);
    w.loaded();
    w.app.new_tab(Some(page("/dos")), true);
    w.until("la entrada", |a| a.tab().unwrap().entries.len() == 2);
    w.loaded();
    w.key("End", NONE);
    w.until("bajar", |a| a.tab().unwrap().scroll().1 > 2000.0);
    let quiet = std::time::Instant::now() + std::time::Duration::from_secs(1);
    w.until("que pare", |_| std::time::Instant::now() > quiet);
    let down = w.app.tab().unwrap().scroll().1;
    w.app.new_tab(
        Some(format!("http://quien:clave@{at}/tres").parse().unwrap()),
        false,
    );
    w.until("la otra", |a| {
        !a.tabs[2].is_loading() && a.tabs[2].title.starts_with("/tres")
    });
    // Nobody has said goodbye: as if the power had gone.
    w.until("guardar", |a| {
        a.tick();
        std::fs::read_to_string(folder_of("sesion"))
            .is_ok_and(|t| t.contains("/tres") && t.contains("/estado"))
    });
    let text = std::fs::read_to_string(folder_of("sesion")).unwrap();
    assert!(!text.contains("clave"), "{text}");
    let folder = w.folder.clone();
    drop(w);
    asked.lock().unwrap().clear();

    let mut w = Window::again(folder.clone(), false, size);
    assert!(w.app.restore(true));
    w.loaded();
    let names = |w: &Window| {
        w.app
            .tabs
            .iter()
            .map(|t| t.title.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!((w.app.active, names(&w)[0].as_str()), (1, "/uno null"));
    // Only the one that is seen, where it was and with what it had kept.
    assert_eq!(*asked.lock().unwrap(), ["/estado"]);
    w.until("volver al sitio", |a| a.tab().unwrap().scroll().1 == down);
    assert_eq!(names(&w)[1], r#"/estado {"n":7}"#);
    assert!(w.app.can_go(-1));
    w.photo("sesion");
    w.app.show_tab(2);
    w.loaded();
    assert_eq!(*asked.lock().unwrap(), ["/estado", "/tres"]);
    w.app.close_tab(2);
    w.app.close();
    drop(w);

    asked.lock().unwrap().clear();
    // With an address to open, nothing of the old is asked for.
    let mut w = Window::again(folder.clone(), false, size);
    assert!(w.app.restore(false));
    let i = w.app.new_tab(Some(pages::HOME.parse().unwrap()), true);
    w.loaded();
    assert!(i == 2 && w.app.tabs[..2].iter().all(|t| t.asleep));
    assert!(asked.lock().unwrap().is_empty());
    w.app.close_tab(i);
    w.app.close();
    drop(w);
    asked.lock().unwrap().clear();

    // Three times that it does not last: something of there closes it.
    for n in 0..3 {
        let mut w = Window::again(folder.clone(), false, size);
        assert!(w.app.restore(true));
        assert_eq!(w.app.tabs.len(), if n == 2 { 3 } else { 2 });
        if n == 2 {
            w.loaded();
            assert!(w.app.tab().unwrap().url().unwrap().scheme() == "liminal");
            assert!(w.app.tabs[..2].iter().all(|t| t.asleep));
            let before = asked.lock().unwrap().len();
            w.pump(std::time::Duration::from_millis(300));
            assert_eq!(asked.lock().unwrap().len(), before);
            w.app.close();
        }
    }
    // What the file says is not believed either.
    for bad in [
        "",
        "[]",
        r#"{"pestanas":[{"entradas":[{"url":"javascript:1"},{"url":"data:,x"},{"url":3}]},{},7]}"#,
        r#"{"activa":99,"pestanas":[{"en":99,"zoom":1e300,"entradas":[{"url":"liminal:nueva","x":1e300}]}]}"#,
    ] {
        std::fs::write(folder_of("sesion"), bad).unwrap();
        let mut w = Window::again(folder.clone(), false, size);
        assert_eq!(w.app.restore(true), bad.contains("nueva"), "{bad}");
    }
}

fn folder_of(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(name)
        .join("perfil/sesion.json")
}

/// «Entrar con…»: a window of another origin, that talks with the one that opened it and closes by itself.
#[test]
fn signs_in_with_another_site() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
    let at = servir::serve(folder.canonicalize().unwrap(), 0);
    let mut w = Window::new("entrar", false, (1000.0, 700.0));
    let url = format!("http://{at}/paginas/api/entrar.html");
    w.app.new_tab(None, true);
    w.app.new_tab(Some(url.parse().unwrap()), true);
    w.loaded();
    w.app.new_tab(None, false);
    let r = w.app.page_rect();
    w.press(r.x + 200.0, r.y + 200.0, 0);
    w.until("la otra web", |a| a.tab().unwrap().title == "Otra web");
    assert_eq!(w.app.tabs.len(), 4);
    w.until("volver", |a| {
        let t = &a.tabs[1].title;
        t.starts_with("BIEN") || t.starts_with("MAL")
    });
    assert_eq!(w.app.tabs[1].title, "BIEN 9");
    // It has closed, and what is seen is who asked for it.
    assert_eq!((w.app.tabs.len(), w.app.active), (3, 1));
    assert_eq!(w.url(), url);
}
