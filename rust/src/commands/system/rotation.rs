//! Turns the built-in screen as the computer is held, with the sensor that iio-sensor-proxy reads.
use super::{Screen, apply, built_in, current, read_all};
use crate::util::*;
use dbus::{arg::PropMap, arg::prop_cast, message::MatchRule};
use std::{
    cell::RefCell,
    fs,
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

const NAME: &str = "net.hadess.SensorProxy";
const PATH: &str = "/net/hadess/SensorProxy";

/// Whether the computer knows how it is held.
pub fn sensor() -> bool {
    found(Path::new("/sys/bus/iio/devices"))
}

fn found(devices: &Path) -> bool {
    fs::read_dir(devices).into_iter().flatten().flatten().any(|d| {
        let text = |n: &str| fs::read_to_string(d.path().join(n)).unwrap_or_default();
        // Some convertibles have another one under the keyboard.
        let base = ["label", "location"].iter().any(|n| text(n).trim().ends_with("base"));
        d.path().join("in_accel_x_raw").exists() && !base
    })
}

pub fn installed() -> bool {
    Path::new("/usr/lib/iio-sensor-proxy").exists()
}

/// The turn that puts straight what is seen, as Hyprland counts it.
fn transform(orientation: &str) -> Option<i64> {
    match orientation {
        "normal" => Some(0),
        "left-up" => Some(1),
        "bottom-up" => Some(2),
        "right-up" => Some(3),
        // Flat on the table: it stays as it was.
        _ => None,
    }
}

pub fn follow() -> Res<i32> {
    // SAFETY: only affects this process. The interface may end without stopping it.
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) };
    if !sensor() || !installed() {
        return Ok(0);
    }
    let bus = Bus::system()?;
    let proxy = bus.object(NAME, PATH);
    let heard = Rc::new(RefCell::new(None));
    let to = heard.clone();
    let rule = MatchRule::new_signal("org.freedesktop.DBus.Properties", "PropertiesChanged").with_path(PATH);
    let added = bus.raw().add_match(rule, move |(_, new): (String, PropMap), _, _| {
        if let Some(o) = prop_cast::<String>(&new, "AccelerometerOrientation") {
            *to.borrow_mut() = Some((o.clone(), Instant::now()));
        }
        true
    });
    added.map_err(|e| format!("no se puede seguir al sensor: {e}"))?;
    proxy.call::<_, ()>(NAME, "ClaimAccelerometer", ())?;
    let now = proxy.get::<String>(NAME, "AccelerometerOrientation").unwrap_or_default();
    heard.borrow_mut().get_or_insert((now, Instant::now()));
    loop {
        bus.raw().process(Duration::from_millis(1000)).map_err(|e| format!("sensor: {e}"))?;
        // While it is being turned, it goes through others.
        while heard.borrow().as_ref().is_some_and(|(_, at): &(String, Instant)| at.elapsed() < Duration::from_millis(350)) {
            bus.raw().process(Duration::from_millis(100)).map_err(|e| format!("sensor: {e}"))?;
        }
        let last = heard.borrow_mut().take();
        if let Some(t) = last.and_then(|(o, _)| transform(&o))
            && let Err(e) = turn(t)
        {
            eprintln!("{e}");
        }
        if bus.owner(NAME).is_none() {
            return Err("el sensor ha dejado de responder".into());
        }
    }
}

fn turn(transform: i64) -> Res {
    // Someone is deciding whether to keep another arrangement.
    if runtime_file("displays.json").exists() {
        return Ok(());
    }
    let mut all = read_all(&current())?;
    if !turned(&mut all, transform) {
        return Ok(());
    }
    apply(&all)?;
    // What is touched goes where it is seen.
    let code = format!(
        "hl.config({{ input = {{ touchdevice = {{ transform = {transform} }}, tablet = {{ transform = {transform} }} }} }})"
    );
    match output("hyprctl", &["eval", &code]).as_deref() {
        Some("ok") => Ok(()),
        said => Err(format!("Hyprland no ha aceptado el cambio: {}", said.unwrap_or_default())),
    }
}

/// Turns the built-in screen, and moves those that were after it so that there are neither gaps nor overlaps.
fn turned(all: &mut [Screen], transform: i64) -> bool {
    let Some(i) = all.iter().position(|s| s.on && built_in(&s.name) && s.transform != transform) else { return false };
    let (x, y, (w, h)) = (all[i].x, all[i].y, size(&all[i]));
    all[i].transform = transform;
    let (nw, nh) = size(&all[i]);
    for (_, s) in all.iter_mut().enumerate().filter(|(n, _)| *n != i) {
        if s.x >= x + w {
            s.x += nw - w;
        } else if s.y >= y + h {
            s.y += nh - h;
        }
    }
    true
}

fn size(s: &Screen) -> (i64, i64) {
    let [w, h] = [s.mode.0, s.mode.1].map(|n| (n as f64 / s.scale).round() as i64);
    if s.transform % 2 == 1 { (h, w) } else { (w, h) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(name: &str, x: i64, y: i64) -> Screen {
        Screen { name: name.into(), on: true, mode: (1920, 1200, 60.0), x, y, scale: 1.0, transform: 0, vrr: false, hdr: false }
    }

    #[test]
    fn neighbours_stay_together() {
        let mut all = [screen("eDP-1", 0, 0), screen("HDMI-A-1", 1920, 0), screen("DP-1", 0, 1200)];
        assert!(turned(&mut all, 1));
        assert_eq!((all[0].transform, all[1].x, all[1].transform, all[2].y), (1, 1200, 0, 1920));
        assert!(!turned(&mut all, 1));
        assert!(turned(&mut all, 0) && all[1].x == 1920 && all[2].y == 1200);
        assert!(!turned(&mut [screen("HDMI-A-1", 0, 0)], 1));
    }

    #[test]
    fn directions() {
        assert_eq!(["normal", "left-up", "bottom-up", "right-up"].map(transform), [Some(0), Some(1), Some(2), Some(3)]);
        assert_eq!(transform("undefined"), None);
    }

    #[test]
    fn sensors() {
        let root = std::env::temp_dir().join(format!("liminal-iio-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        assert!(!found(&root));
        for (name, label) in [("iio:device0", "accel-base\n"), ("iio:device1", "accel-display\n")] {
            write(&root.join(name).join("label"), label).unwrap();
            assert!(!found(&root), "{name}");
            write(&root.join(name).join("in_accel_x_raw"), "0").unwrap();
            assert_eq!(found(&root), name == "iio:device1");
        }
        fs::remove_dir_all(&root).unwrap();
    }
}
