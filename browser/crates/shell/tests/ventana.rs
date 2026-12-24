#[path = "../examples/servir.rs"]
#[allow(dead_code)]
mod servir;

mod comun;
use comun::*;
use lb_shell::{app::Effect, pages};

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
