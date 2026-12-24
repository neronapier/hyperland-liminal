//! Networks, through NetworkManager. Passwords arrive by the standard input and leave by D-Bus:
//! they are never in a command line, where any program could read them.
use super::hotspot;
use crate::{
    cli::{Args, Command, flag, opt},
    util::*,
};
use dbus::{
    Path,
    arg::{PropMap, RefArg, Variant, prop_cast},
    message::MatchRule,
};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap},
    fs,
    io::Write as _,
    process::Stdio,
    rc::Rc,
    time::{Duration, Instant},
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system network",
        about: "Tarjetas de red, conexiones guardadas y estado, en JSON",
        run: |_| answer(&status(&Bus::system()?)?),
        ..Command::BASE
    },
    Command {
        name: "system network now",
        about: "Lo que la barra dice de la red: por dónde va, su nombre y su fuerza, en JSON",
        run: |_| answer(&in_short(&Bus::system()?)?),
        ..Command::BASE
    },
    Command {
        name: "system network wifi",
        about: "Redes Wi-Fi al alcance, en JSON",
        options: &[flag(&["--scan"], "busca de nuevo antes de responder")],
        run: |a| {
            let bus = Bus::system()?;
            if a.flag("--scan") {
                scan(&bus);
            }
            answer(&wifi(&bus)?)
        },
        ..Command::BASE
    },
    Command {
        name: "system network radio",
        args: "<wifi|airplane> <on|off>",
        about: "Enciende o apaga el Wi-Fi, o el modo avión",
        run: |a| {
            let (bus, on) = (Bus::system()?, on_off(&a.rest[1])?);
            match a.rest[0].as_str() {
                "wifi" => nm(&bus).set(NM, "WirelessEnabled", on)?,
                "airplane" => airplane(&bus, on)?,
                other => return Err(format!("no existe la radio {other}")),
            }
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system network join",
        args: "<nombre>",
        about: "Conecta a una red Wi-Fi; la contraseña se lee de la entrada estándar",
        options: &[
            opt(&["--security"], "<tipo>", "open, wpa, sae o enterprise; si falta, la de la red encontrada"),
            opt(&["--user"], "<usuario>", "usuario de una red de empresa o universidad"),
            flag(&["--hidden"], "la red no anuncia su nombre"),
        ],
        run: join,
        ..Command::BASE
    },
    Command {
        name: "system network up",
        args: "<uuid>",
        about: "Activa una conexión guardada",
        run: |a| {
            let bus = Bus::system()?;
            up(&bus, &a.rest[0])?;
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system network down",
        args: "<uuid>",
        about: "Desconecta",
        run: |a| {
            let bus = Bus::system()?;
            down(&bus, &a.rest[0])?;
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system network forget",
        args: "<uuid>",
        about: "Borra una conexión guardada, con su contraseña",
        run: |a| {
            let bus = Bus::system()?;
            let (path, s) = saved(&bus, &a.rest[0])?;
            bus.object(NM, path).call::<_, ()>(CONNECTION, "Delete", ())?;
            let used: Vec<_> = connections(&bus).iter().flat_map(|(_, s)| keys_of(s)).collect();
            for f in keys_of(&s).iter().filter(|f| !used.contains(f)) {
                let _ = fs::remove_file(f);
            }
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system network edit",
        args: "<uuid>",
        about: "Cambia el nombre, la dirección IP o los DNS de una conexión, y la aplica si está activa",
        options: &[
            opt(&["--name"], "<nombre>", "nombre de la conexión"),
            opt(&["--auto"], "<on|off>", "se conecta sola"),
            opt(&["--method"], "<auto|manual>", "dirección IPv4 automática o a mano"),
            opt(&["--address"], "<ip/prefijo>", "192.168.1.20/24"),
            opt(&["--gateway"], "<ip>", "puerta de enlace"),
            opt(&["--dns"], "<ip,ip>", "servidores DNS, IPv4 o IPv6; vacío, los de la red"),
            opt(&["--everything"], "<on|off>", "todo internet pasa por la VPN, o solo la red a la que da acceso"),
        ],
        needs: &["nmcli"],
        run: edit,
        ..Command::BASE
    },
    Command {
        name: "system network qr",
        args: "<uuid>",
        about: "Código QR para compartir una red Wi-Fi, como filas de unos y ceros en JSON",
        needs: &["qrencode"],
        run: qr,
        ..Command::BASE
    },
    Command {
        name: "system network import",
        args: "<archivo>",
        about: "Importa una VPN de WireGuard (.conf) o de OpenVPN (.ovpn)",
        run: import,
        ..Command::BASE
    },
    Command {
        name: "system network login",
        args: "<uuid> <usuario>",
        about: "Guarda el usuario y la contraseña de una VPN; la contraseña se lee de la entrada estándar",
        run: login,
        ..Command::BASE
    },
];

pub(super) const NM: &str = "org.freedesktop.NetworkManager";
const ROOT: &str = "/org/freedesktop/NetworkManager";
pub(super) const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
pub(super) const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
pub(super) const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
pub(super) const CONNECTION: &str = "org.freedesktop.NetworkManager.Settings.Connection";

const ETHERNET: u32 = 1;
const WIFI: u32 = 2;
/// The mode of a card that has its own network.
const AP: u32 = 3;

pub(super) type Settings = HashMap<String, PropMap>;

pub(super) fn nm(bus: &Bus) -> Object<'_> {
    bus.object(NM, ROOT)
}

pub(super) fn devices(bus: &Bus) -> Res<Vec<Path<'static>>> {
    nm(bus).get(NM, "Devices").ok_or_else(|| "NetworkManager no está en marcha".to_owned())
}

pub(super) fn active(bus: &Bus) -> Vec<Path<'static>> {
    nm(bus).get(NM, "ActiveConnections").unwrap_or_default()
}

pub(super) fn connections(bus: &Bus) -> Vec<(Path<'static>, Settings)> {
    let list = bus.object(NM, format!("{ROOT}/Settings")).call::<_, (Vec<Path<'static>>,)>(SETTINGS, "ListConnections", ());
    let read = |p: Path<'static>| {
        let s = bus.object(NM, p.clone()).call::<_, (Settings,)>(CONNECTION, "GetSettings", ()).ok()?;
        Some((p, s.0))
    };
    list.map(|l| l.0).unwrap_or_default().into_iter().filter_map(read).collect()
}

fn saved(bus: &Bus, uuid: &str) -> Res<(Path<'static>, Settings)> {
    let found = connections(bus).into_iter().find(|(_, s)| field(s, "connection", "uuid") == uuid);
    found.ok_or_else(|| "esa conexión ya no existe".to_owned())
}

pub(super) fn field(s: &Settings, group: &str, key: &str) -> String {
    s.get(group).map(|g| prop_str(g, key)).unwrap_or_default()
}

pub(super) fn ssid(s: &Settings) -> Option<Vec<u8>> {
    prop_cast::<Vec<u8>>(s.get("802-11-wireless")?, "ssid").cloned()
}

fn flag_of(s: &Settings, group: &str, key: &str, default: bool) -> bool {
    s.get(group).and_then(|g| prop_cast::<bool>(g, key)).copied().unwrap_or(default)
}

fn show(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Addresses with their prefix, of `address-data` or `AddressData`.
fn addresses(list: &[PropMap]) -> Vec<String> {
    list.iter().map(|a| format!("{}/{}", prop_str(a, "address"), prop_str(a, "prefix"))).collect()
}

/// A list of maps inside a map: it arrives as a generic value.
fn maps(g: &PropMap, key: &str) -> Vec<Vec<(String, String)>> {
    let Some(list) = g.get(key).and_then(|v| v.0.as_iter()) else { return vec![] };
    list.filter_map(|m| {
        let all: Vec<String> = m.as_iter()?.map(ref_str).collect();
        Some(all.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0].clone(), c[1].clone())).collect())
    })
    .collect()
}

fn ip(s: &Settings, group: &str) -> Value {
    let Some(g) = s.get(group) else { return json!({"method": "auto", "addresses": [], "gateway": "", "dns": []}) };
    let addresses: Vec<String> = maps(g, "address-data")
        .iter()
        .map(|a| {
            let get = |k: &str| a.iter().find(|x| x.0 == k).map(|x| x.1.as_str()).unwrap_or_default();
            format!("{}/{}", get("address"), get("prefix"))
        })
        .collect();
    let dns: Vec<String> = prop_cast::<Vec<String>>(g, "dns-data").cloned().unwrap_or_default();
    json!({"method": prop_str(g, "method"), "addresses": addresses, "gateway": prop_str(g, "gateway"), "dns": dns})
}

fn in_short(bus: &Bus) -> Res<Value> {
    let root = nm(bus);
    let (mut cable, mut present, mut state, mut strength) = (false, false, "disconnected", 0);
    let mut names = [None, None]; // cable and Wi-Fi
    for path in devices(bus)? {
        let d = bus.object(NM, path);
        let code = d.get::<u32>(DEVICE, "State").unwrap_or(0);
        let connection = || d.get::<Path<'static>>(DEVICE, "ActiveConnection").filter(|p| code == 100 && p.len() > 1);
        match d.get::<u32>(DEVICE, "DeviceType") {
            Some(ETHERNET) => {
                cable |= code == 100;
                names[0] = names[0].take().or_else(connection);
            }
            Some(WIFI) => {
                present = true;
                // Its own network, for others: it is not connected to anything.
                if d.get::<u32>(WIRELESS, "Mode") == Some(AP) {
                    continue;
                }
                names[1] = names[1].take().or_else(connection);
                match code {
                    100 => {
                        // Limited: there is no Internet behind it.
                        state = if root.get::<u32>(NM, "Connectivity") == Some(3) { "limited" } else { "connected" };
                        let point = d.get::<Path<'static>>(WIRELESS, "ActiveAccessPoint").filter(|p| p.len() > 1);
                        let signal = point.and_then(|p| bus.object(NM, p).get::<u8>(POINT, "Strength"));
                        strength = signal.unwrap_or(0).max(strength);
                    }
                    40..=90 if state != "connected" => state = "connecting",
                    20 if state == "disconnected" => state = "disabled",
                    _ => {}
                }
            }
            _ => {}
        }
    }
    // Without a way out to the Internet there is no primary one, but the computer is still connected to something.
    let main = root.get::<Path<'static>>(NM, "PrimaryConnection").filter(|p| p.len() > 1);
    let main = main.or_else(|| names.into_iter().flatten().next());
    Ok(json!({
        "ethernet": cable,
        "wifi": state == "connected",
        "present": present,
        "status": state,
        "enabled": root.get::<bool>(NM, "WirelessEnabled").unwrap_or(false),
        "name": main.and_then(|p| bus.object(NM, p).get::<String>(ACTIVE, "Id")).unwrap_or_default(),
        "strength": strength,
    }))
}

fn status(bus: &Bus) -> Res<Value> {
    let mut running = BTreeMap::new();
    for path in active(bus) {
        let c = bus.object(NM, path);
        if let Some(uuid) = c.get::<String>(ACTIVE, "Uuid") {
            running.insert(uuid, c.get::<u32>(ACTIVE, "State").unwrap_or(0));
        }
    }
    let state = |uuid: &str| match running.get(uuid) {
        Some(1) => "connecting",
        Some(2) => "connected",
        Some(3) => "disconnecting",
        _ => "off",
    };
    let mut cards = vec![];
    for path in devices(bus)? {
        let d = bus.object(NM, path);
        let kind = match d.get::<u32>(DEVICE, "DeviceType") {
            Some(ETHERNET) => "ethernet",
            Some(WIFI) => "wifi",
            _ => continue,
        };
        let code = d.get::<u32>(DEVICE, "State").unwrap_or(0);
        if code == 10 {
            // Not managed: it belongs to a container, a virtual machine…
            continue;
        }
        let of = |list: &str, i: &str| -> (Vec<String>, String, Vec<String>) {
            let Some(p) = d.get::<Path<'static>>(DEVICE, list).filter(|p| p.len() > 1) else { return Default::default() };
            let c = bus.object(NM, p);
            let dns = c.get::<Vec<PropMap>>(i, "NameserverData").unwrap_or_default();
            (
                addresses(&c.get::<Vec<PropMap>>(i, "AddressData").unwrap_or_default()),
                c.get::<String>(i, "Gateway").unwrap_or_default(),
                dns.iter().map(|x| prop_str(x, "address")).collect(),
            )
        };
        let (v4, gateway, mut dns) = of("Ip4Config", "org.freedesktop.NetworkManager.IP4Config");
        let (v6, _, _) = of("Ip6Config", "org.freedesktop.NetworkManager.IP6Config");
        dns.dedup();
        let connection = d.get::<Path<'static>>(DEVICE, "ActiveConnection").filter(|p| p.len() > 1);
        let uuid = connection.and_then(|p| bus.object(NM, p).get::<String>(ACTIVE, "Uuid")).unwrap_or_default();
        let speed = match kind {
            "ethernet" => d.get::<u32>("org.freedesktop.NetworkManager.Device.Wired", "Speed").unwrap_or(0),
            _ => d.get::<u32>(WIRELESS, "Bitrate").unwrap_or(0) / 1000,
        };
        cards.push(json!({
            "name": d.get::<String>(DEVICE, "Interface"),
            "kind": kind,
            "cable": d.get::<bool>("org.freedesktop.NetworkManager.Device.Wired", "Carrier").unwrap_or(false),
            "state": match code { 100 => "connected", 40..=90 => "connecting", 110 => "disconnecting", 20 => "unavailable", _ => "off" },
            "uuid": uuid,
            "mac": d.get::<String>(DEVICE, "HwAddress"),
            "speed": speed,
            "ipv4": v4, "ipv6": v6, "gateway": gateway, "dns": dns,
        }));
    }
    let mut all: Vec<Value> = connections(bus)
        .iter()
        .filter(|(_, s)| !hotspot::is_own(s))
        .filter_map(|(_, s)| {
            let kind = match field(s, "connection", "type").as_str() {
                "802-3-ethernet" => "ethernet",
                "802-11-wireless" => "wifi",
                "wireguard" => "wireguard",
                "vpn" => "vpn",
                _ => return None,
            };
            let uuid = field(s, "connection", "uuid");
            let data = s.get("vpn").map(|v| pairs(v, "data")).unwrap_or_default();
            // `connection-type` of OpenVPN: the ones that ask for a user.
            let asks = data.iter().any(|(k, v)| k == "connection-type" && v.contains("password"));
            Some(json!({
                "uuid": uuid,
                "name": field(s, "connection", "id"),
                "kind": kind,
                "ssid": ssid(s).map(|b| show(&b)),
                "auto": flag_of(s, "connection", "autoconnect", true),
                "state": state(&uuid),
                "user": data.iter().find(|p| p.0 == "username").map(|p| p.1.clone()).unwrap_or_default(),
                "asksUser": asks,
                "everything": !flag_of(s, "ipv4", "never-default", false),
                "secured": s.contains_key("802-11-wireless-security"),
                "ip": ip(s, "ipv4"),
                "ipv6": ip(s, "ipv6"),
            }))
        })
        .collect();
    all.sort_by_key(|c| c["name"].as_str().map(str::to_lowercase));
    let root = nm(bus);
    Ok(json!({
        "devices": cards,
        "connections": all,
        "wifi": {
            "present": cards.iter().any(|d| d["kind"] == "wifi"),
            "on": root.get::<bool>(NM, "WirelessEnabled").unwrap_or(false),
            // Off by a key or a switch of the computer.
            "blocked": !root.get::<bool>(NM, "WirelessHardwareEnabled").unwrap_or(true),
        },
        "hotspot": hotspot::state(bus),
        "airplane": is_airplane(),
        "online": match root.get::<u32>(NM, "Connectivity") { Some(4) => "yes", Some(2) => "portal", Some(3) => "limited", Some(1) => "no", _ => "unknown" },
        "openvpn": std::path::Path::new("/usr/lib/NetworkManager/VPN/nm-openvpn-service.name").exists(),
    }))
}

/// A map of texts inside a map.
fn pairs(g: &PropMap, key: &str) -> Vec<(String, String)> {
    let all: Vec<String> = g.get(key).and_then(|v| v.0.as_iter()).map(|i| i.map(ref_str).collect()).unwrap_or_default();
    all.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0].clone(), c[1].clone())).collect()
}

pub(super) fn wireless(bus: &Bus) -> Vec<Path<'static>> {
    let is_wifi = |p: &Path<'static>| {
        let d = bus.object(NM, p.clone());
        d.get::<u32>(DEVICE, "DeviceType") == Some(WIFI) && d.get::<u32>(DEVICE, "State").is_some_and(|s| s > 10)
    };
    devices(bus).unwrap_or_default().into_iter().filter(is_wifi).collect()
}

/// Asks for a new search and waits for it, a few seconds at most.
fn scan(bus: &Bus) {
    let cards = wireless(bus);
    let last = |p: &Path<'static>| bus.object(NM, p.clone()).get::<i64>(WIRELESS, "LastScan").unwrap_or(0);
    // A second search too soon is refused: then what is known is recent.
    let asked: Vec<_> = cards
        .into_iter()
        .map(|p| (last(&p), p))
        .filter(|(_, p)| bus.object(NM, p.clone()).call::<_, ()>(WIRELESS, "RequestScan", (PropMap::new(),)).is_ok())
        .collect();
    let end = Instant::now() + Duration::from_secs(8);
    while Instant::now() < end && asked.iter().any(|(before, p)| last(p) == *before) {
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// `open`, `wep`, `wpa`, `sae` or `enterprise`, from the flags of an access point.
fn security(flags: u32, wpa: u32, rsn: u32) -> &'static str {
    let all = wpa | rsn;
    match () {
        // 802.1X, or its 192 bit variant.
        () if all & (0x200 | 0x2000) != 0 => "enterprise",
        () if all & 0x100 != 0 => "wpa",
        () if all & 0x400 != 0 => "sae",
        // OWE encrypts without a password.
        () if all & 0x800 != 0 => "open",
        () if flags & 1 != 0 => "wep",
        () => "open",
    }
}

fn wifi(bus: &Bus) -> Res<Value> {
    let known = connections(bus);
    let mut best: BTreeMap<Vec<u8>, Value> = BTreeMap::new();
    let (sharing, cards): (Vec<_>, Vec<_>) =
        wireless(bus).into_iter().partition(|p| bus.object(NM, p.clone()).get::<u32>(WIRELESS, "Mode") == Some(AP));
    // Another card of this computer also sees its network.
    let own: Vec<String> = sharing.into_iter().filter_map(|p| bus.object(NM, p).get(DEVICE, "HwAddress")).collect();
    for card in cards {
        let d = bus.object(NM, card);
        let used = d.get::<Path<'static>>(WIRELESS, "ActiveAccessPoint");
        let code = d.get::<u32>(DEVICE, "State").unwrap_or(0);
        for path in d.get::<Vec<Path<'static>>>(WIRELESS, "AccessPoints").unwrap_or_default() {
            let a = bus.object(NM, path.clone());
            let Some(name) = a.get::<Vec<u8>>(POINT, "Ssid").filter(|n| n.iter().any(|b| *b != 0)) else { continue };
            if a.get::<String>(POINT, "HwAddress").is_some_and(|m| own.contains(&m)) {
                continue;
            }
            let n = |k: &str| a.get::<u32>(POINT, k).unwrap_or(0);
            let strength = a.get::<u8>(POINT, "Strength").unwrap_or(0);
            let state = match code {
                _ if used.as_ref() != Some(&path) => "off",
                100 => "connected",
                40..=99 => "connecting",
                _ => "off",
            };
            let uuid = known.iter().find(|(_, s)| ssid(s).as_ref() == Some(&name)).map(|(_, s)| field(s, "connection", "uuid"));
            let new = json!({
                "ssid": show(&name),
                "strength": strength,
                "security": security(n("Flags"), n("WpaFlags"), n("RsnFlags")),
                "band": match n("Frequency") { 0..=3000 => "2,4 GHz", 3001..=5924 => "5 GHz", _ => "6 GHz" },
                "state": state,
                "uuid": uuid,
            });
            // The same network from several antennas is one: the one in use, or the strongest.
            let rank = |v: &Value| (v["state"] != "off", v["strength"].as_u64());
            let old = best.entry(name).or_insert_with(|| new.clone());
            if rank(&new) > rank(old) {
                *old = new;
            }
        }
    }
    let mut all: Vec<Value> = best.into_values().collect();
    all.sort_by_key(|n| std::cmp::Reverse((n["state"] != "off", n["uuid"].is_string(), n["strength"].as_u64())));
    Ok(Value::Array(all))
}

/// (type, blocked) of each radio.
pub(super) fn radios() -> Vec<(String, bool)> {
    let read = |p: std::path::PathBuf| fs::read_to_string(p).unwrap_or_default().trim().to_owned();
    let all = fs::read_dir("/sys/class/rfkill").into_iter().flatten().flatten().map(|e| e.path());
    all.map(|p| (read(p.join("type")), read(p.join("soft")) == "1" || read(p.join("hard")) == "1")).collect()
}

fn is_airplane() -> bool {
    let all = radios();
    !all.is_empty() && all.iter().all(|r| r.1)
}

/// Blocks every radio with the kernel's own switch, which this session may use, and unblocks them.
fn airplane(bus: &Bus, on: bool) -> Res {
    if radios().is_empty() {
        return Err("este equipo no tiene Wi-Fi ni Bluetooth que apagar".into());
    }
    if !on {
        // NetworkManager keeps its own switch: it would leave the Wi-Fi off.
        nm(bus).set(NM, "WirelessEnabled", true)?;
    }
    // struct rfkill_event: index, type (0, all), operation (3, change all), soft, hard.
    let event = [0, 0, 0, 0, 0, 3, u8::from(on), 0];
    let mut f = fs::OpenOptions::new().write(true).open("/dev/rfkill").map_err(|e| format!("/dev/rfkill: {e}"))?;
    f.write_all(&event).map_err(|e| format!("/dev/rfkill: {e}"))
}

pub(super) fn variant(v: impl RefArg + 'static) -> Variant<Box<dyn RefArg>> {
    Variant(Box::new(v))
}

pub(super) fn group(all: Vec<(&str, Variant<Box<dyn RefArg>>)>) -> PropMap {
    all.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

fn join(a: Args) -> Res<i32> {
    let name = a.rest[0].as_bytes();
    if name.len() > 32 {
        return Err("el nombre de una red no pasa de 32 caracteres".into());
    }
    let bus = Bus::system()?;
    let cards = wireless(&bus);
    let seen = wifi(&bus)?;
    let found = items(&seen).find(|n| n["ssid"].as_str().map(str::as_bytes) == Some(name));
    let kind = match a.value("--security") {
        Some(k) => k.to_owned(),
        None => found.and_then(|n| n["security"].as_str()).ok_or("la red ya no está al alcance")?.to_owned(),
    };
    let password = if kind == "open" { String::new() } else { stdin_text()?.trim_end_matches(['\n', '\r']).to_owned() };
    let mut wireless = vec![("ssid", variant(name.to_vec())), ("mode", variant("infrastructure".to_owned()))];
    if a.flag("--hidden") {
        wireless.push(("hidden", variant(true)));
    }
    let connection = vec![("id", variant(a.rest[0].clone())), ("type", variant("802-11-wireless".to_owned()))];
    let mut s: Settings = HashMap::from([
        ("connection".into(), group(connection)),
        ("802-11-wireless".into(), group(wireless)),
        ("ipv4".into(), group(vec![("method", variant("auto".to_owned()))])),
        ("ipv6".into(), group(vec![("method", variant("auto".to_owned()))])),
    ]);
    let key = |k: &str| ("key-mgmt", variant(k.to_owned()));
    let long = |min: usize| (min..=64).contains(&password.len());
    let keys = match kind.as_str() {
        "open" => None,
        "wpa" if !long(8) => return Err("la contraseña de esta red tiene entre 8 y 63 caracteres".into()),
        "wpa" => Some(vec![key("wpa-psk"), ("psk", variant(password))]),
        "sae" if password.is_empty() => return Err("falta la contraseña".into()),
        "sae" => Some(vec![key("sae"), ("psk", variant(password))]),
        "enterprise" => {
            let user = a.value("--user").filter(|u| !u.trim().is_empty()).ok_or("falta el usuario")?;
            let peap = vec![
                ("eap", variant(vec!["peap".to_owned()])),
                ("identity", variant(user.trim().to_owned())),
                ("password", variant(password)),
                ("phase2-auth", variant("mschapv2".to_owned())),
            ];
            s.insert("802-1x".into(), group(peap));
            Some(vec![key("wpa-eap")])
        }
        "wep" => return Err("esta red usa WEP, un cifrado roto que el sistema ya no admite".into()),
        other => return Err(format!("seguridad no válida: {other}")),
    };
    if let Some(k) = keys {
        s.insert("802-11-wireless-security".into(), group(k));
    }
    let card = cards.into_iter().next().ok_or("no hay tarjeta Wi-Fi, o está apagada")?;
    // The old one with the same name had, at best, the same password.
    let old: Vec<_> = connections(&bus).into_iter().filter(|(_, o)| ssid(o).as_deref() == Some(name)).map(|c| c.0).collect();
    let any = Path::from("/");
    let reason = watch(&bus, &card)?;
    let (path, running): (Path<'static>, Path<'static>) =
        nm(&bus).call(NM, "AddAndActivateConnection", (s, card.clone(), any))?;
    match wait(&bus, &running, &reason) {
        Ok(()) => {
            for p in old {
                let _ = bus.object(NM, p).call::<_, ()>(CONNECTION, "Delete", ());
            }
            Ok(0)
        }
        Err(e) => {
            let _ = bus.object(NM, path).call::<_, ()>(CONNECTION, "Delete", ());
            Err(e)
        }
    }
}

/// The last reason why a card stopped. It is only told by a signal: the state lasts milliseconds.
pub(super) fn watch(bus: &Bus, card: &Path<'static>) -> Res<Rc<Cell<u32>>> {
    let reason = Rc::new(Cell::new(0));
    let kept = reason.clone();
    let rule = MatchRule::new_signal(DEVICE, "StateChanged").with_path(card.clone());
    let heard = bus.raw().add_match(rule, move |(new, _, why): (u32, u32, u32), _, _| {
        if new == 120 {
            kept.set(why);
        }
        true
    });
    heard.map(|_| reason).map_err(|e| format!("no se puede seguir la conexión: {e}"))
}

/// Until it is connected, or the reason why it is not.
pub(super) fn wait(bus: &Bus, running: &Path<'static>, reason: &Cell<u32>) -> Res {
    let end = Instant::now() + Duration::from_secs(60);
    let turn = || {
        let _ = bus.raw().process(Duration::from_millis(200));
    };
    let mut last = 0;
    while Instant::now() < end {
        let state = bus.object(NM, running.clone()).get::<u32>(ACTIVE, "State");
        turn();
        match state {
            Some(2) => return Ok(()),
            Some(s @ (0 | 1)) => last = s,
            // It disappears when it fails.
            _ => {
                return Err(match reason.get() {
                    7..=11 => "no se ha podido entrar: revisa la contraseña",
                    5 | 6 | 15..=17 => "la red no da una dirección IP",
                    53 => "la red ya no está al alcance",
                    40 => "el cable está desconectado",
                    _ => "no se ha podido conectar",
                }
                .into());
            }
        }
    }
    let _ = nm(bus).call::<_, ()>(NM, "DeactivateConnection", (running.clone(),));
    Err(if last == 1 { "la red no responde" } else { "no se ha podido conectar" }.into())
}

/// Whether it was active.
pub(super) fn down(bus: &Bus, uuid: &str) -> Res<bool> {
    let mut was = false;
    for path in active(bus) {
        if bus.object(NM, path.clone()).get::<String>(ACTIVE, "Uuid").as_deref() == Some(uuid) {
            nm(bus).call::<_, ()>(NM, "DeactivateConnection", (path,))?;
            was = true;
        }
    }
    Ok(was)
}

fn up(bus: &Bus, uuid: &str) -> Res {
    let (path, s) = saved(bus, uuid)?;
    let kind = field(&s, "connection", "type");
    let wanted = match kind.as_str() {
        "802-11-wireless" => Some(WIFI),
        "802-3-ethernet" => Some(ETHERNET),
        _ => None,
    };
    let bound = field(&s, "connection", "interface-name");
    let mut card = Path::from("/");
    if let Some(kind) = wanted {
        let fits = |p: &Path<'static>| {
            let d = bus.object(NM, p.clone());
            let state = d.get::<u32>(DEVICE, "State").unwrap_or(0);
            let name = d.get::<String>(DEVICE, "Interface").unwrap_or_default();
            d.get::<u32>(DEVICE, "DeviceType") == Some(kind) && state > 20 && (bound.is_empty() || bound == name)
        };
        card = devices(bus)?.into_iter().find(fits).ok_or("no hay una tarjeta de red libre para esta conexión")?;
    }
    // The others are applied again; a VPN that is active is only refused.
    if kind == "vpn" && down(bus, uuid)? {
        let end = Instant::now() + Duration::from_secs(10);
        let there = || active(bus).into_iter().any(|p| bus.object(NM, p).get::<String>(ACTIVE, "Uuid").as_deref() == Some(uuid));
        while there() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let reason = if wanted.is_some() { watch(bus, &card)? } else { Rc::default() };
    let (running,): (Path<'static>,) = nm(bus).call(NM, "ActivateConnection", (path, card.clone(), Path::from("/")))?;
    wait(bus, &running, &reason).map_err(|e| match kind.as_str() {
        "vpn" => "la VPN no se ha conectado: revisa el usuario, la contraseña y que el servidor esté en marcha".into(),
        _ => e,
    })
}

fn edit(a: Args) -> Res<i32> {
    let uuid = &a.rest[0];
    let bus = Bus::system()?;
    saved(&bus, uuid)?;
    let mut change: Vec<String> = vec![];
    let mut set = |k: &str, v: String| change.extend([k.to_owned(), v]);
    if let Some(n) = a.value("--name") {
        if n.trim().is_empty() {
            return Err("la conexión necesita un nombre".into());
        }
        set("connection.id", n.trim().to_owned());
    }
    if let Some(v) = a.value("--auto") {
        set("connection.autoconnect", if on_off(v)? { "yes" } else { "no" }.into());
    }
    let is_v4 = |t: &str| t.parse::<std::net::Ipv4Addr>().is_ok();
    match a.value("--method") {
        Some("auto") => {
            set("ipv4.method", "auto".into());
            set("ipv4.addresses", String::new());
            set("ipv4.gateway", String::new());
        }
        Some("manual") => {
            let address = a.value("--address").unwrap_or_default().trim();
            let (host, prefix) = address.split_once('/').unwrap_or((address, "24"));
            if !is_v4(host) || !prefix.parse::<u8>().is_ok_and(|p| (1..=32).contains(&p)) {
                return Err(format!("dirección IP no válida: «{address}» (ejemplo: 192.168.1.20/24)"));
            }
            let gateway = a.value("--gateway").unwrap_or_default().trim();
            if !gateway.is_empty() && !is_v4(gateway) {
                return Err(format!("puerta de enlace no válida: «{gateway}»"));
            }
            set("ipv4.addresses", format!("{host}/{prefix}"));
            set("ipv4.gateway", gateway.into());
            set("ipv4.method", "manual".into());
        }
        Some(m) => return Err(format!("método no válido: {m}")),
        None => {}
    }
    if let Some(dns) = a.value("--dns") {
        let (mut v4, mut v6) = (vec![], vec![]);
        for d in dns.split([',', ' ']).filter(|d| !d.is_empty()) {
            match d.parse::<std::net::IpAddr>() {
                Ok(std::net::IpAddr::V4(_)) => v4.push(d),
                Ok(std::net::IpAddr::V6(_)) => v6.push(d),
                Err(_) => return Err(format!("servidor DNS no válido: «{d}»")),
            }
        }
        // With servers of our own, those of the network are not used.
        let own = if v4.is_empty() && v6.is_empty() { "no" } else { "yes" };
        for (group, list) in [("ipv4", v4), ("ipv6", v6)] {
            set(&format!("{group}.dns"), list.join(","));
            set(&format!("{group}.ignore-auto-dns"), own.into());
        }
    }
    if let Some(v) = a.value("--everything") {
        let only = if on_off(v)? { "no" } else { "yes" };
        for group in ["ipv4", "ipv6"] {
            set(&format!("{group}.never-default"), only.into());
        }
    }
    if change.is_empty() {
        return Err("no hay nada que cambiar".into());
    }
    let mut args = vec!["connection", "modify", "uuid", uuid];
    args.extend(change.iter().map(String::as_str));
    // Time to type the password that polkit may ask for.
    if !quiet_for(Duration::from_secs(300), "nmcli", &args) {
        return Err("NetworkManager no ha aceptado el cambio".into());
    }
    let network = ["--method", "--dns", "--everything"].iter().any(|o| a.value(o).is_some());
    let on = active(&bus).into_iter().any(|p| bus.object(NM, p).get::<String>(ACTIVE, "Uuid").as_ref() == Some(uuid));
    if network && on {
        up(&bus, uuid)?;
    }
    Ok(0)
}

pub(super) fn secrets(bus: &Bus, path: &Path<'static>, group: &str) -> Res<Settings> {
    bus.object(NM, path.clone()).call::<_, (Settings,)>(CONNECTION, "GetSecrets", (group,)).map(|r| r.0)
}

fn qr(a: Args) -> Res<i32> {
    let bus = Bus::system()?;
    let (path, s) = saved(&bus, &a.rest[0])?;
    let name = ssid(&s).ok_or("esta conexión no es Wi-Fi")?;
    let safe = |t: &str| {
        t.chars().flat_map(|c| ['\\', ';', ',', '"', ':'].contains(&c).then_some('\\').into_iter().chain([c])).collect::<String>()
    };
    let kind = field(&s, "802-11-wireless-security", "key-mgmt");
    let (kind, password) = match kind.as_str() {
        "" => ("nopass", String::new()),
        "wpa-psk" | "sae" => {
            let found = secrets(&bus, &path, "802-11-wireless-security")?;
            ("WPA", field(&found, "802-11-wireless-security", "psk"))
        }
        _ => return Err("las redes con usuario no se pueden compartir así".into()),
    };
    let hidden = if flag_of(&s, "802-11-wireless", "hidden", false) { "H:true;" } else { "" };
    let text = format!("WIFI:T:{kind};S:{};P:{};{hidden};", safe(&show(&name)), safe(&password));
    let rows = super::qr(&text)?;
    answer(&json!({"rows": rows, "ssid": show(&name), "password": password}))
}

fn import(a: Args) -> Res<i32> {
    let from = expand(&a.rest[0]);
    let text = fs::read(&from).map_err(|e| fail(&from, e)).map(|b| show(&b))?;
    let stem = from.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let wireguard = text.lines().any(|l| l.trim().eq_ignore_ascii_case("[Interface]"));
    let openvpn = text.lines().any(|l| l.trim_start().starts_with("remote ") || l.trim() == "client");
    if !wireguard && !openvpn {
        return Err("el archivo no es una configuración de WireGuard ni de OpenVPN".into());
    }
    let bus = Bus::system()?;
    let before: Vec<String> = connections(&bus).iter().map(|(_, s)| field(s, "connection", "uuid")).collect();
    // The copy holds private keys, so only this user can read it.
    let dir = runtime_file(&format!("vpn-{}", std::process::id()));
    let clean = |t: &str, most: usize| -> String {
        t.chars().filter(|c| c.is_ascii_alphanumeric() || "_-".contains(*c)).take(most).collect()
    };
    let (name, text) = if wireguard {
        // The name of the file becomes the name of the network card, with its limits: 15 letters and no strange ones.
        let name = Some(clean(&stem, 12)).filter(|n| !n.is_empty()).unwrap_or_else(|| "wg".into());
        let used = |n: &str| std::path::Path::new("/sys/class/net").join(n).exists();
        let free = (0..100).map(|i| if i == 0 { name.clone() } else { format!("{name}{i}") }).find(|n| !used(n)).unwrap_or(name);
        (format!("{free}.conf"), text)
    } else {
        // NetworkManager keeps the certificates in files with the name of this one. Many are called `client.ovpn`, and the second
        // one would write over those of the first.
        let text = whole(&text, from.parent().unwrap_or(std::path::Path::new(".")))?;
        (format!("{}-{:x}.ovpn", clean(&stem, 24), now_id()), text)
    };
    let file = fs::create_dir(&dir).map_err(|e| fail(&dir, e)).and_then(|()| {
        use std::os::unix::fs::OpenOptionsExt;
        let copy = dir.join(name);
        let f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&copy);
        f.and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| fail(&copy, e)).map(|()| copy)
    });
    let kind = if wireguard { "wireguard" } else { "openvpn" };
    let done = file.and_then(|f| {
        let mut c = std::process::Command::new("nmcli");
        c.args(["connection", "import", "type", kind, "file"]).arg(&f).env("LC_ALL", "C");
        run_for(Duration::from_secs(300), c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()))
    });
    let _ = fs::remove_dir_all(dir);
    let done = done?;
    if !done.status.success() {
        let why = show(&done.stderr);
        let why = why.trim().trim_start_matches("Error: ");
        return Err(match why {
            w if w.contains("plugin") => "falta el complemento de OpenVPN: instala networkmanager-openvpn".into(),
            w => format!("no se ha podido importar: {w}"),
        });
    }
    let new = connections(&bus).into_iter().map(|(_, s)| s).find(|s| !before.contains(&field(s, "connection", "uuid")));
    let uuid = new.map(|s| field(&s, "connection", "uuid")).ok_or("la VPN no aparece después de importarla")?;
    // NetworkManager connects a new WireGuard at once and at every start; that is for the user to decide.
    let name = if stem.trim().is_empty() { "VPN" } else { stem.trim() };
    quiet("nmcli", &["connection", "modify", "uuid", &uuid, "connection.id", name, "connection.autoconnect", "no"]);
    if wireguard {
        quiet("nmcli", &["connection", "down", "uuid", &uuid]);
    }
    answer(&json!({"uuid": uuid, "name": name}))
}

fn now_id() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// The words of a line of OpenVPN, which can have quotes and comments.
fn words(line: &str) -> Vec<String> {
    let (mut out, mut word, mut quote, mut inside) = (vec![], String::new(), None, false);
    let mut letters = line.trim().chars();
    while let Some(c) = letters.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None | Some('"'), '\\') => word.extend(letters.next()),
            (None, '"' | '\'') => (quote, inside) = (Some(c), true),
            (None, '#' | ';') if word.is_empty() && !inside => break,
            (None, c) if c.is_whitespace() => {
                if inside || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                inside = false;
            }
            _ => word.push(c),
        }
    }
    if inside || !word.is_empty() {
        out.push(word);
    }
    out
}

/// The configuration with the files that it names inside: whoever downloaded them will end up deleting them.
fn whole(text: &str, folder: &std::path::Path) -> Res<String> {
    const TEXTS: [&str; 6] = ["ca", "cert", "key", "tls-auth", "tls-crypt", "tls-crypt-v2"];
    let mut out = String::new();
    let mut block: Option<String> = None;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let l = line.trim();
        if let Some(end) = &block {
            if l == end {
                block = None;
            }
        } else if let Some(tag) = l.strip_prefix('<').and_then(|t| t.strip_suffix('>')) {
            block = Some(format!("</{tag}>"));
        } else {
            let all = words(l);
            let file = all.get(1).filter(|f| *f != "[inline]").map(|f| folder.join(f));
            let kind = all.first().map(String::as_str).unwrap_or_default();
            if let Some(f) = file.filter(|_| TEXTS.contains(&kind) || kind == "pkcs12") {
                let missing = |_| format!("falta el archivo {}, que tiene que estar junto al de la VPN", f.display());
                let bytes = fs::read(&f).map_err(missing)?;
                if kind == "pkcs12" {
                    let f = std::path::absolute(&f).map_err(|e| fail(&f, e))?;
                    out += &format!("pkcs12 \"{}\"\n", f.display().to_string().replace('\\', "\\\\").replace('"', "\\\""));
                    continue;
                }
                if let Some(way) = all.get(2).filter(|_| kind == "tls-auth") {
                    out += &format!("key-direction {way}\n");
                }
                out += &format!("<{kind}>\n{}\n</{kind}>\n", show(&bytes).trim());
                continue;
            }
        }
        out += line;
        out.push('\n');
    }
    Ok(out)
}

/// The files that NetworkManager made for a connection when importing it. Those that the user has are not its own.
fn keys_of(s: &Settings) -> Vec<std::path::PathBuf> {
    let own = data().join("networkmanagement/certificates");
    let all = s.get("vpn").map(|v| pairs(v, "data")).unwrap_or_default().into_iter().map(|p| std::path::PathBuf::from(p.1));
    all.filter(|f| f.starts_with(&own) && !f.components().any(|c| c == std::path::Component::ParentDir)).collect()
}

fn login(a: Args) -> Res<i32> {
    let password = stdin_text()?.trim_end_matches(['\n', '\r']).to_owned();
    let bus = Bus::system()?;
    let (path, mut s) = saved(&bus, &a.rest[0])?;
    let old = secrets(&bus, &path, "vpn").unwrap_or_default();
    let vpn = s.get_mut("vpn").ok_or("esta conexión no pide usuario")?;
    let mut data: HashMap<String, String> = pairs(vpn, "data").into_iter().collect();
    data.insert("username".into(), a.rest[1].trim().to_owned());
    // 0: kept by the system with the connection.
    data.insert("password-flags".into(), "0".into());
    let mut hidden: HashMap<String, String> =
        old.get("vpn").map(|v| pairs(v, "secrets")).unwrap_or_default().into_iter().collect();
    hidden.insert("password".into(), password);
    vpn.insert("data".into(), variant(data));
    vpn.insert("secrets".into(), variant(hidden));
    bus.object(NM, path).call::<_, ()>(CONNECTION, "Update", (s,))?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_of_security() {
        assert_eq!(security(0, 0, 0), "open");
        assert_eq!(security(1, 0, 0), "wep");
        assert_eq!(security(1, 0, 0x188), "wpa");
        // WPA3 with a transition mode also admits WPA2, which every card understands.
        assert_eq!(security(1, 0, 0x588), "wpa");
        assert_eq!(security(1, 0, 0x488), "sae");
        assert_eq!(security(1, 0x200, 0x288), "enterprise");
        assert_eq!(security(0, 0, 0x888), "open");
    }

    #[test]
    fn words_of_openvpn() {
        assert_eq!(words(r#"ca "mi ca.crt" # la de la oficina"#), ["ca", "mi ca.crt"]);
        assert_eq!(words(r"key C:\\claves\ mias\\k.key"), ["key", r"C:\claves mias\k.key"]);
        assert_eq!(words("tls-auth 'ta.key'\t1;"), ["tls-auth", "ta.key", "1;"]);
        assert!(words("  ; ca x").is_empty() && words("").is_empty() && words("x ''") == ["x", ""]);
    }

    #[test]
    fn a_vpn_does_not_depend_on_other_files() {
        let dir = std::env::temp_dir().join(format!("liminal-vpn-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (f, t) in [("mi ca.crt", "CA\n"), ("ta.key", "TA"), ("todo.p12", "")] {
            fs::write(dir.join(f), t).unwrap();
        }
        let text = "\u{feff}client\r\nca \"mi ca.crt\"\r\ntls-auth ta.key 1\n<cert>\nca otra.crt\n</cert>\nkey [inline]\nverb 3";
        let expected = "client\n<ca>\nCA\n</ca>\nkey-direction 1\n<tls-auth>\nTA\n</tls-auth>\n<cert>\nca otra.crt\n</cert>\nkey [inline]\nverb 3\n";
        assert_eq!(whole(text, &dir).unwrap(), expected);
        assert_eq!(whole("pkcs12 todo.p12", &dir).unwrap(), format!("pkcs12 \"{}\"\n", dir.join("todo.p12").display()));
        assert!(whole("cert no.crt", &dir).unwrap_err().starts_with("falta el archivo "));
        fs::remove_dir_all(&dir).unwrap();
    }
}
