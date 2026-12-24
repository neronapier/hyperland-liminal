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
    w.until("volver", |a| a.tab().unwrap().url().unwrap().to_string() == pages::HOME && a.can_go(1));
    w.loaded();
    w.key("ArrowRight", ALT);
    w.until("avanzar", |a| a.tab().unwrap().title == "Página básica");
    w.loaded();

    w.key("t", CTRL);
    w.loaded();
    assert_eq!((w.app.tabs.len(), w.app.active), (2, 1));
    let ids: Vec<u32> = w.app.tabs.iter().map(|t| t.process().unwrap().id()).collect();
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
    assert!(!w.app.can_go(-1), "una pestaña nueva no tiene adónde volver");
    let id = w.app.tab().unwrap().process().unwrap().id();
    rustix::process::kill_process(rustix::process::Pid::from_raw(id as i32).unwrap(), rustix::process::Signal::KILL).unwrap();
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
