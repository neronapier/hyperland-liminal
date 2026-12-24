//! What the interface has to say and to ask for: who is listening or recording, and the password of an administrator.
use crate::{
    access::{Item, Reader},
    stage::{Program, Stage, until, wait},
    windows::desktop_in,
    *,
};
use std::{fs::File, os::unix::fs::symlink, process::Child};

/// The desktop stays open for whoever looks at it afterwards.
type Walk = fn(&Stage) -> Res<(Program, Res)>;
pub const CASES: &[(&str, Walk)] = &[("permiso", password), ("privacidad", notices)];

/// Waits for something on the screen, as a reader would find it.
fn find(s: &Stage, what: &str, is: impl Fn(&Item) -> bool) -> Res<Item> {
    let reader = Reader::new(s)?;
    let mut found = None;
    until(12, || {
        found = reader.items().into_iter().find(|i| is(i));
        found.is_some()
    });
    found.ok_or_else(|| format!("no aparece {what}"))
}
fn named(s: &Stage, name: &str) -> Res<Item> {
    find(s, &format!("«{name}»"), |i| i.name == name)
}

pub fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let (from, to) = (e.path(), to.join(e.file_name()));
        if e.file_name() == "assets" {
            symlink(from, to)?;
        } else if from.is_dir() {
            copy(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Two administrators, neither of them who is using the computer. All of it is the real interface, except who checks the password.
fn password(s: &Stage) -> Res<(Program, Res)> {
    let dir = s.home().join(".config/quickshell/permiso");
    copy(&shell(), &dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let service = dir.join("services/PolkitService.qml");
    let real = read(&service)?;
    let ours = real.replace("import Quickshell.Services.Polkit\n", "");
    if ours == real {
        return Err("PolkitService.qml ya no usa el agente de Quickshell".into());
    }
    write(&service, ours)?;
    write(&dir.join("services/PolkitAgent.qml"), read(&own("datos/polkit/PolkitAgent.qml"))?)?;
    let p = desktop_in(s, "permiso", &dir)?;
    wait(2000);
    let walked = asked(s, &p);
    Ok((p, walked))
}

fn asked(s: &Stage, p: &Program) -> Res {
    let accept = if s.look.family == "waffle" { "Sí" } else { "Aceptar" };
    let ask = || s.call(p, &["permiso", "ask"]).ok_or("no se puede pedir el permiso");
    let result = |wanted: &str| {
        let mut got = String::new();
        let done = until(12, || {
            // Quickshell may write notices of its own first
            got = s.call(p, &["permiso", "result"]).unwrap_or_default().lines().last().unwrap_or_default().trim().to_owned();
            got == wanted
        });
        if done { Ok(()) } else { Err(format!("la petición tenía que quedar «{wanted}», y está «{got}»")) }
    };
    // Qt does not give the name of a password field, only what is said about it.
    let field = |text: &str| find(s, &format!("«{text}» en el campo"), |i| i.description.starts_with(text));
    // A new keyboard each time: programs need a moment to know it, and it has to stay until they have read everything.
    let keys =
        |args: &[&str]| s.output("wtype", &[&["-s", "400"], args, &["-s", "400"]].concat()).ok_or("wtype no puede escribir");
    let usable = |yes: bool, when: &str| {
        for name in [accept, "Otro administrador"] {
            if named(s, name)?.enabled != yes {
                return Err(format!("{when}, «{name}» {} poder pulsarse", if yes { "tiene que" } else { "no debe" }));
            }
        }
        Ok(())
    };

    ask()?;
    field("Contraseña de Gonzales Alberto")?;
    usable(true, "al empezar")?;
    s.listen("permiso")?;
    keys(&["mala", "-k", "Return"])?;
    wait(500);
    usable(false, "mientras se comprueba")?;
    field("Contraseña incorrecta")?;
    usable(true, "tras equivocarse")?;
    let _ = s.picture(&left(&format!("{}-permiso-incorrecta.png", s.look.name())));

    s.press(&["Otro administrador"])?;
    field("Contraseña de Pérez Juan")?;
    keys(&["buena perez", "-k", "Return"])?;
    result("concedida")?;

    ask()?;
    field("Contraseña de Gonzales Alberto")?;
    keys(&["-k", "Escape"])?;
    result("cancelada")?;
    // Also from a button
    ask()?;
    field("Contraseña de Gonzales Alberto")?;
    wait(500);
    keys(&["-k", "Tab", "-k", "Escape"])?;
    result("cancelada")
}

/// Closes them at the end, whatever happens.
struct Helpers(Vec<Child>);
impl Drop for Helpers {
    fn drop(&mut self) {
        for c in self.0.iter_mut().rev() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// A program that listens to the microphone and a recording of the screen, both real for the interface.
fn notices(s: &Stage) -> Res<(Program, Res)> {
    let mut helpers = Helpers(vec![]);
    let log = File::create(s.dir.join("pipewire.log")).map_err(|e| e.to_string())?;
    let mut start = |program: &str, args: &[&str]| -> Res {
        let copy = || log.try_clone().map_err(|e| e.to_string());
        let child = s.command(program).args(args).stdout(copy()?).stderr(copy()?).spawn();
        helpers.0.push(child.map_err(|e| format!("{program}: {e}"))?);
        Ok(())
    };
    start("pipewire", &[])?;
    if !until(10, || s.dir.join("run/pipewire-0").exists()) {
        return Err("pipewire no arranca".into());
    }
    start("wireplumber", &[])?;
    start("pw-loopback", &["--playback-props", "media.class=Audio/Source node.name=micro node.description=Micro"])?;
    let p = desktop_in(s, "privacidad", &s.home().join(".config/quickshell/ii"))?;
    wait(2000);

    let listens = |i: &Item| i.name.contains("está usando el micrófono");
    let recording = |i: &Item| i.name == "Detener la grabación";
    let gone = |what: &str, is: &dyn Fn(&Item) -> bool| {
        let reader = Reader::new(s)?;
        if until(10, || !reader.items().iter().any(is)) { Ok(()) } else { Err(format!("{what} no desaparece solo")) }
    };
    let mut walk = || -> Res {
        // At rest it used to say yes to everything.
        gone("el aviso del micrófono", &listens)?;
        gone("el aviso de la grabación", &recording)?;

        start("pw-record", &["--target", "micro", "/dev/null"])?;
        find(s, "el aviso del micrófono", listens)?;
        // With the name of the one that records, `sleep` is a recording for whoever looks at the processes.
        let recorder = s.dir.join("bin/wf-recorder");
        let sleep = env::var_os("PATH").and_then(|p| env::split_paths(&p).map(|d| d.join("sleep")).find(|f| f.exists()));
        symlink(sleep.ok_or("falta «sleep»")?, &recorder).map_err(|e| e.to_string())?;
        let mut child = s.command(&recorder.to_string_lossy()).arg("600").spawn().map_err(|e| e.to_string())?;
        let since = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs());
        let state = serde_json::json!({ "pid": child.id(), "since": since, "sound": true, "mic": true });
        let place = s.dir.join("run/liminal-recording");
        write(&place.with_extension("nuevo"), state.to_string())?;
        fs::rename(place.with_extension("nuevo"), &place).map_err(|e| e.to_string())?;
        let shown = find(s, "el aviso de la grabación", recording).and_then(|_| {
            let _ = s.picture(&left(&format!("{}-privacidad-avisos.png", s.look.name())));
            s.listen("privacidad")?;
            // One press, and nothing else.
            s.press(&["Detener la grabación"])
        });
        if !until(10, || !matches!(child.try_wait(), Ok(None))) {
            let _ = child.kill();
            let _ = child.wait();
            return shown.and(Err("la grabación sigue después de pulsar".into()));
        }
        shown?;
        gone("el aviso de la grabación", &recording)?;
        find(s, "el aviso del micrófono", listens).map(|_| ())
    };
    let walked = walk();
    // The programs go away and the notice with them, without anybody asking.
    drop(helpers);
    let walked = walked.and_then(|()| gone("el aviso del micrófono", &listens));
    Ok((p, walked))
}
