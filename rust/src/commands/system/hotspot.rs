//! The Internet of this computer for others, over its own Wi-Fi. NetworkManager makes the network, gives the addresses (with
//! dnsmasq, which is installed when asked for) and takes it down.
use super::network::{
    ACTIVE, CONNECTION, DEVICE, NM, Settings, WIRELESS, active, connections, down, field, group, nm, secrets, ssid, variant,
    wait, watch, wireless,
};
use crate::{
    cli::{Args, Command},
    util::*,
};
use dbus::Path;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system network hotspot",
        about: "Nombre y contraseña de la red Wi-Fi para compartir internet, o unos nuevos, en JSON",
        run: |_| details(),
        ..Command::BASE
    },
    Command {
        name: "system network hotspot on",
        args: "<nombre>",
        about: "Comparte internet con una red Wi-Fi propia; la contraseña se lee de la entrada estándar",
        run: start,
        ..Command::BASE
    },
    Command {
        name: "system network hotspot off",
        about: "Deja de compartir internet",
        run: |_| {
            let bus = Bus::system()?;
            if let Some((_, s)) = own(&bus) {
                down(&bus, &field(&s, "connection", "uuid"))?;
            }
            Ok(0)
        },
        ..Command::BASE
    },
];

/// What the interface needs to know; null without a card that can do it.
pub fn state(bus: &Bus) -> Value {
    let Some(card) = card(bus) else { return Value::Null };
    let own = own(bus);
    let uuid = own.as_ref().map(|(_, s)| field(s, "connection", "uuid"));
    let running = |p: Path<'static>| {
        let c = bus.object(NM, p);
        c.get::<String>(ACTIVE, "Uuid") == uuid && c.get::<u32>(ACTIVE, "State") == Some(2)
    };
    json!({
        "ready": std::path::Path::new("/usr/bin/dnsmasq").exists(),
        "on": uuid.is_some() && active(bus).into_iter().any(running),
        // The only card is what the Internet comes in through.
        "taken": card.1,
        "uuid": uuid,
        "ssid": own.and_then(|(_, s)| ssid(&s)).map(|n| String::from_utf8_lossy(&n).into_owned()),
    })
}

/// A saved connection that is a network of this computer, and not one to join.
pub fn is_own(s: &Settings) -> bool {
    field(s, "802-11-wireless", "mode") == "ap"
}

fn own(bus: &Bus) -> Option<(Path<'static>, Settings)> {
    connections(bus).into_iter().find(|(_, s)| is_own(s) && field(s, "ipv4", "method") == "shared")
}

/// The best card to make a network with, and whether the Internet comes in through it.
fn card(bus: &Bus) -> Option<(Path<'static>, bool)> {
    let main = nm(bus).get::<Path<'static>>(NM, "PrimaryConnection").filter(|p| p.len() > 1);
    let through: Vec<Path<'static>> = main.and_then(|p| bus.object(NM, p).get(ACTIVE, "Devices")).unwrap_or_default();
    let able =
        |p: &Path<'static>| bus.object(NM, p.clone()).get::<u32>(WIRELESS, "WirelessCapabilities").unwrap_or(0) & 0x40 != 0;
    let mut all: Vec<_> = wireless(bus)
        .into_iter()
        .filter(able)
        .map(|p| (through.contains(&p), bus.object(NM, p.clone()).get::<u32>(DEVICE, "State") == Some(100), p))
        .collect();
    all.sort_by_key(|(taken, used, _)| (*taken, *used));
    all.into_iter().next().map(|(taken, _, p)| (p, taken))
}

fn details() -> Res<i32> {
    let bus = Bus::system()?;
    if let Some((path, s)) = own(&bus) {
        let secret = secrets(&bus, &path, "802-11-wireless-security")?;
        let name = ssid(&s).unwrap_or_default();
        return answer(&json!({
            "ssid": String::from_utf8_lossy(&name),
            "password": field(&secret, "802-11-wireless-security", "psk"),
        }));
    }
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    // Without letters and numbers that look the same: it is going to be copied by hand.
    let letters = b"abcdefghjkmnpqrstuvwxyz23456789";
    let password: String = (0..10).map(|_| letters[random(letters.len())] as char).collect();
    answer(&json!({ "ssid": name.trim().chars().take(32).collect::<String>(), "password": password }))
}

fn right(name: &str, password: &str) -> Res {
    if name.trim().is_empty() {
        return Err("la red necesita un nombre".into());
    }
    if name.len() > 32 {
        return Err("el nombre de una red no pasa de 32 caracteres".into());
    }
    if !(8..=63).contains(&password.len()) {
        return Err("la contraseña de esta red tiene entre 8 y 63 caracteres".into());
    }
    // It is what the standard says, and some phones could not even write the others.
    if !password.bytes().all(|b| (32..127).contains(&b)) {
        return Err("la contraseña del Wi-Fi no puede llevar tildes, eñes ni emojis".into());
    }
    Ok(())
}

fn start(a: Args) -> Res<i32> {
    let name = a.rest[0].clone();
    let password = stdin_text()?.trim_end_matches(['\n', '\r']).to_owned();
    right(&name, &password)?;
    let bus = Bus::system()?;
    if nm(&bus).get::<bool>(NM, "WirelessEnabled") == Some(false) {
        nm(&bus).set(NM, "WirelessEnabled", true)?;
    }
    let (card, taken) = card(&bus).ok_or("este equipo no tiene una tarjeta Wi-Fi que pueda compartir internet")?;
    if taken {
        return Err("internet entra por la única tarjeta Wi-Fi: para compartirlo, conecta un cable".into());
    }
    // Just turned on, it takes a moment.
    let end = Instant::now() + Duration::from_secs(10);
    while bus.object(NM, card.clone()).get::<u32>(DEVICE, "State").unwrap_or(0) < 30 {
        if Instant::now() > end {
            return Err("no hay tarjeta Wi-Fi, o está apagada".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let text = |t: &str| variant(t.to_owned());
    let mut connection = vec![("id", text(&name)), ("type", text("802-11-wireless")), ("autoconnect", variant(false))];
    // That of NetworkManager would also let them in through SSH. An older system does not know ours until it restarts.
    if has_zone(&bus) {
        connection.push(("zone", text(ZONE)));
    }
    let settings: Settings = HashMap::from([
        ("connection".into(), group(connection)),
        // The band that all devices know and that gets through the walls.
        ("802-11-wireless".into(), group(vec![("ssid", variant(name.into_bytes())), ("mode", text("ap")), ("band", text("bg"))])),
        (
            "802-11-wireless-security".into(),
            group(vec![
                ("key-mgmt", text("wpa-psk")),
                ("proto", variant(vec!["rsn".to_owned()])),
                ("pairwise", variant(vec!["ccmp".to_owned()])),
                ("group", variant(vec!["ccmp".to_owned()])),
                ("psk", variant(password)),
            ]),
        ),
        ("ipv4".into(), group(vec![("method", text("shared"))])),
        ("ipv6".into(), group(vec![("method", text("ignore"))])),
    ]);
    let old = own(&bus);
    let reason = watch(&bus, &card)?;
    let (path, running): (Path<'static>, Path<'static>) =
        nm(&bus).call(NM, "AddAndActivateConnection", (settings, card, Path::from("/")))?;
    let forget = |p: Path<'static>| bus.object(NM, p).call::<_, ()>(CONNECTION, "Delete", ());
    match wait(&bus, &running, &reason) {
        Ok(()) => {
            if let Some((p, _)) = old {
                let _ = forget(p);
            }
            Ok(0)
        }
        Err(_) => {
            let why = match reason.get() {
                // The service that gives the addresses.
                15..=17 | 5 | 6 => "no se han podido dar direcciones a los demás aparatos",
                _ => "la tarjeta Wi-Fi no ha podido crear la red",
            };
            let _ = forget(path);
            Err(why.into())
        }
    }
}

const ZONE: &str = "liminal-wifi";

fn has_zone(bus: &Bus) -> bool {
    let firewall = bus.object("org.fedoraproject.FirewallD1", "/org/fedoraproject/FirewallD1");
    let zones: Result<(Vec<String>,), _> =
        firewall.attempt(Duration::from_secs(5), "org.fedoraproject.FirewallD1.zone", "getZones", ());
    zones.is_ok_and(|z| z.0.iter().any(|n| n == ZONE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_passwords() {
        assert!(right("Casa de Gonzales", "abcdefgh").is_ok() && right("x", &"a".repeat(63)).is_ok());
        assert!(right(" ", "abcdefgh").is_err() && right(&"ñ".repeat(17), "abcdefgh").is_err());
        assert!(right("x", "abcdefg").is_err() && right("x", &"a".repeat(64)).is_err());
        assert!(right("x", "contraseña").is_err_and(|e| e.contains("eñes")));
    }
}
