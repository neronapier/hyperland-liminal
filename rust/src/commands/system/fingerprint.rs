//! The fingerprints of whoever is using the computer, with fprintd. Only the screen lock asks for them, and the password is
//! always valid: what is kept here only opens a session that was already open.
use crate::{cli::Command, util::*};
use dbus::{Path, message::MatchRule};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::VecDeque,
    fs,
    io::Write as _,
    path::Path as File,
    rc::Rc,
    time::{Duration, Instant},
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system fingerprint",
        about: "El lector de huellas y los dedos registrados, en JSON",
        run: |_| status(),
        ..Command::BASE
    },
    Command {
        name: "system fingerprint add",
        args: "<dedo>",
        about: "Registra un dedo; cuenta cada toque, un JSON por línea",
        run: |a| add(&a.rest[0]),
        ..Command::BASE
    },
    Command {
        name: "system fingerprint test",
        about: "Espera un dedo registrado y dice si lo reconoce, un JSON por línea",
        run: |_| test(),
        ..Command::BASE
    },
    Command {
        name: "system fingerprint remove",
        args: "<dedo>",
        about: "Olvida un dedo",
        run: |a| remove(&a.rest[0]),
        ..Command::BASE
    },
];

const SERVICE: &str = "net.reactivated.Fprint";
const DEVICE: &str = "net.reactivated.Fprint.Device";
const DAEMON: &str = "/usr/lib/fprintd";
/// Those that libfprint knows, which systemd brings even when libfprint is not there.
const KNOWN: &str = "/usr/lib/udev/hwdb.d/60-autosuspend-fingerprint-reader.hwdb";
const FINGERS: [&str; 10] = [
    "right-thumb",
    "right-index-finger",
    "right-middle-finger",
    "right-ring-finger",
    "right-little-finger",
    "left-thumb",
    "left-index-finger",
    "left-middle-finger",
    "left-ring-finger",
    "left-little-finger",
];
/// Without anyone touching the reader.
const PATIENCE: Duration = Duration::from_secs(90);
/// Enough to type the password.
const ASK: Duration = Duration::from_secs(300);

fn status() -> Res<i32> {
    let installed = File::new(DAEMON).is_file();
    let mut v = json!({ "reader": plugged(), "installed": installed, "ready": false, "fingers": [] });
    if installed && let Ok(bus) = Bus::system() {
        // It can be one that is not USB, or not be there.
        if let Some(path) = reader(&bus) {
            let device = bus.object(SERVICE, path);
            v["reader"] = true.into();
            v["ready"] = true.into();
            v["name"] = device.get::<String>(DEVICE, "name").into();
            v["swipe"] = (device.get::<String>(DEVICE, "scan-type").as_deref() == Some("swipe")).into();
            // Without any, it answers with an error.
            let kept: Result<(Vec<String>,), _> = device.attempt(Duration::from_secs(10), DEVICE, "ListEnrolledFingers", ("",));
            let kept = kept.map(|r| r.0).unwrap_or_default();
            v["fingers"] = FINGERS.iter().filter(|f| kept.iter().any(|k| k == *f)).copied().collect::<Value>();
        }
    }
    answer(&v)
}

fn reader(bus: &Bus) -> Option<Path<'static>> {
    let manager = bus.object(SERVICE, "/net/reactivated/Fprint/Manager");
    let found: Result<(Path<'static>,), _> =
        manager.attempt(Duration::from_secs(10), "net.reactivated.Fprint.Manager", "GetDefaultDevice", ());
    found.ok().map(|r| r.0)
}

/// Whether there is one that would work with fprintd.
fn plugged() -> bool {
    let known = fs::read_to_string(KNOWN).unwrap_or_default();
    let known = supported(&known);
    fs::read_dir("/sys/bus/usb/devices").into_iter().flatten().flatten().any(|d| {
        let id = |n: &str| fs::read_to_string(d.path().join(n)).unwrap_or_default().trim().to_uppercase();
        known.contains(&format!("usb:v{}p{}*", id("idVendor"), id("idProduct")).as_str())
    })
}

/// At the end it also has those that nobody has made work.
fn supported(list: &str) -> Vec<&str> {
    let end = list.find("# Known unsupported").unwrap_or(list.len());
    list[..end].lines().map(str::trim).filter(|l| l.starts_with("usb:")).collect()
}

fn finger(name: &str) -> Res<&'static str> {
    FINGERS.into_iter().find(|f| *f == name).ok_or_else(|| format!("no es un dedo: {name:?}"))
}

/// The reader, for this program alone. If it ends halfway, fprintd lets go of it.
struct Reader<'a> {
    bus: &'a Bus,
    path: Path<'static>,
    heard: Rc<RefCell<VecDeque<(String, bool)>>>,
}

impl<'a> Reader<'a> {
    fn claim(bus: &'a Bus) -> Res<Self> {
        let path = reader(bus).ok_or("no se encuentra el lector de huellas")?;
        let r = Self { bus, path, heard: Rc::default() };
        r.ask::<_, ()>("Claim", ("",))?;
        Ok(r)
    }

    fn ask<A: dbus::arg::AppendAll, R: dbus::arg::ReadAll>(&self, method: &str, args: A) -> Res<R> {
        self.bus.object(SERVICE, self.path.clone()).attempt(ASK, DEVICE, method, args).map_err(|e| explain(&e))
    }

    fn listen(&self, signal: &'static str) -> Res {
        let to = self.heard.clone();
        let rule = MatchRule::new_signal(DEVICE, signal).with_path(self.path.clone());
        let added = self.bus.raw().add_match(rule, move |(what, done): (String, bool), _, _| {
            to.borrow_mut().push_back((what, done));
            true
        });
        added.map(drop).map_err(|e| format!("no se puede seguir al lector: {e}"))
    }

    /// The next thing that the reader says, and whether it has finished.
    fn next(&self) -> Res<(String, bool)> {
        let start = Instant::now();
        loop {
            if let Some(said) = self.heard.borrow_mut().pop_front() {
                return Ok(said);
            }
            if start.elapsed() > PATIENCE {
                return Err("nadie ha tocado el lector: vuelve a intentarlo".into());
            }
            self.bus.raw().process(Duration::from_millis(100)).map_err(|e| format!("lector de huellas: {e}"))?;
        }
    }
}

fn explain(e: &dbus::Error) -> String {
    let name = e.name().unwrap_or_default();
    match name.rsplit('.').next().unwrap_or_default() {
        "PermissionDenied" => DENIED.into(),
        "AlreadyInUse" => "otro programa está usando el lector de huellas".into(),
        "NoSuchDevice" => "no se encuentra el lector de huellas".into(),
        "NoEnrolledPrints" => "no hay ninguna huella registrada".into(),
        "PrintsNotDeleted" | "PrintsNotDeletedFromDevice" => "el lector no ha podido borrar la huella".into(),
        _ => format!("el lector de huellas no responde: {}", e.message().unwrap_or(name)),
    }
}

/// What it means that a touch has not been any use, or the reason to give up.
fn problem(said: &str) -> Res<&'static str> {
    Ok(match said.split_once('-').map_or(said, |s| s.1) {
        "retry-scan" => "retry",
        "swipe-too-short" => "short",
        "too-fast" => "fast",
        "finger-not-centered" => "center",
        "remove-and-retry" => "lift",
        "duplicate" => return Err("ese dedo ya está registrado".into()),
        "data-full" => return Err("en el lector no caben más huellas: borra alguna".into()),
        "disconnected" => return Err("el lector de huellas se ha desconectado".into()),
        _ => return Err("el lector no ha podido leer la huella: vuelve a intentarlo".into()),
    })
}

fn tell(event: &str, step: i32, steps: i32) -> Res {
    println!("{}", json!({ "event": event, "step": step, "steps": steps }));
    std::io::stdout().flush().map_err(|e| e.to_string())
}

fn add(name: &str) -> Res<i32> {
    let finger = finger(name)?;
    let bus = Bus::system()?;
    let reader = Reader::claim(&bus)?;
    let steps = bus.object(SERVICE, reader.path.clone()).get::<i32>(DEVICE, "num-enroll-stages").unwrap_or(0).max(0);
    reader.listen("EnrollStatus")?;
    reader.ask::<_, ()>("EnrollStart", (finger,))?;
    tell("ready", 0, steps)?;
    let mut step = 0;
    loop {
        let (said, _) = reader.next()?;
        match said.as_str() {
            "enroll-completed" => break,
            "enroll-stage-passed" => {
                step += 1;
                tell("passed", step, steps)?;
            }
            _ => tell(problem(&said)?, step, steps)?,
        }
    }
    let _ = reader.ask::<_, ()>("EnrollStop", ());
    let _ = reader.ask::<_, ()>("Release", ());
    tell("done", steps, steps)?;
    Ok(0)
}

fn test() -> Res<i32> {
    let bus = Bus::system()?;
    let reader = Reader::claim(&bus)?;
    reader.listen("VerifyStatus")?;
    reader.ask::<_, ()>("VerifyStart", ("any",))?;
    tell("ready", 0, 0)?;
    loop {
        let (said, done) = reader.next()?;
        match said.as_str() {
            "verify-match" => break,
            "verify-no-match" => tell("unknown", 0, 0)?,
            _ => tell(problem(&said)?, 0, 0)?,
        }
        // Each reading ends with an answer, and another finger may be the right one.
        if done {
            reader.ask::<_, ()>("VerifyStop", ())?;
            reader.ask::<_, ()>("VerifyStart", ("any",))?;
        }
    }
    let _ = reader.ask::<_, ()>("VerifyStop", ());
    let _ = reader.ask::<_, ()>("Release", ());
    tell("done", 0, 0)?;
    Ok(0)
}

fn remove(name: &str) -> Res<i32> {
    let finger = finger(name)?;
    let bus = Bus::system()?;
    let reader = Reader::claim(&bus)?;
    reader.ask::<_, ()>("DeleteEnrolledFinger", (finger,))?;
    let _ = reader.ask::<_, ()>("Release", ());
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_that_work() {
        let list = "# Supported by libfprint driver aes1610\nusb:v08FFp1600*\n ID_AUTOSUSPEND=1\n\n# Known unsupported devices\nusb:v006Bp00DA*\n";
        assert_eq!(supported(list), ["usb:v08FFp1600*"]);
        assert!(supported("").is_empty());
    }

    #[test]
    fn names() {
        assert_eq!(finger("left-thumb"), Ok("left-thumb"));
        assert!(finger("any").is_err() && finger("../x").is_err());
    }

    #[test]
    fn what_a_touch_says() {
        assert_eq!(problem("enroll-retry-scan"), Ok("retry"));
        assert_eq!(problem("verify-finger-not-centered"), Ok("center"));
        assert!(problem("enroll-duplicate").is_err_and(|e| e.contains("ya está")));
        assert!(problem("verify-disconnected").is_err() && problem("verify-unknown-error").is_err());
    }
}
