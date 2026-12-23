//! The firewall (firewalld): on or off, and what is let in from outside. What goes out is never
//! touched, so nothing done here can leave anybody without a connection.
use super::admin;
use crate::{
    cli::{Args, Command},
    util::*,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system firewall",
        about: "Cómo está el cortafuegos, qué deja entrar y qué programas esperan conexiones, en JSON",
        run: |_| answer(&state()?),
        ..Command::BASE
    },
    Command {
        name: "system firewall set",
        args: "<on|off>",
        about: "Activa o desactiva el cortafuegos",
        run: |a| admin(&["firewall", if on_off(&a.rest[0])? { "on" } else { "off" }]).map(|_| 0),
        ..Command::BASE
    },
    Command {
        name: "system firewall allow",
        args: "<servicio|puerto/protocolo> [otro...]",
        about: "Deja entrar a un servicio de firewalld o por un puerto, como 8080/tcp",
        run: |a| rules("allow", &a),
        ..Command::BASE
    },
    Command {
        name: "system firewall deny",
        args: "<servicio|puerto/protocolo> [otro...]",
        about: "Deja de permitir lo que se permitió con «allow»",
        run: |a| rules("deny", &a),
        ..Command::BASE
    },
];

fn rules(verb: &str, a: &Args) -> Res<i32> {
    let mut args = vec!["firewall", verb];
    args.extend(a.rest.iter().map(String::as_str));
    admin(&args).map(|_| 0)
}

const SERVICE: &str = "org.fedoraproject.FirewallD1";
const PATH: &str = "/org/fedoraproject/FirewallD1";

fn state() -> Res<Value> {
    if !Path::new("/usr/bin/firewall-cmd").exists() {
        return Ok(json!({"installed": false, "on": false, "allowed": []}));
    }
    let bus = Bus::system()?;
    if bus.owner(SERVICE).is_none() {
        return Ok(json!({"installed": true, "on": false, "allowed": [], "listening": listening()}));
    }
    // Not being able to read it is not the same as being off.
    let (zone, services, ports) = zone(&bus).map_err(|_| "no se ha podido leer el cortafuegos")?;
    let mut allowed: Vec<Value> = services.iter().map(|s| json!({"id": s, "port": false})).collect();
    allowed.extend(ports.iter().map(|p| json!({"id": p, "port": true})));
    // What is let in without having been asked for: finding things in the network.
    allowed.retain(|a| !BASE.iter().any(|b| a["id"] == *b));
    Ok(json!({"installed": true, "on": zone != "trusted", "allowed": allowed, "listening": listening()}))
}

const BASE: [&str; 4] = ["dhcpv6-client", "mdns", "ws-discovery-client", "samba-client"];

/// The zone of the connections without one of their own, its services and its ports.
fn zone(bus: &Bus) -> Res<(String, Vec<String>, Vec<String>)> {
    let main = bus.object(SERVICE, PATH);
    let (zone,): (String,) = main.call(SERVICE, "getDefaultZone", ())?;
    // One by one: asking for the whole zone needs a password.
    let of = "org.fedoraproject.FirewallD1.zone";
    let (services,): (Vec<String>,) = main.call(of, "getServices", (zone.as_str(),))?;
    // Each port is a pair: number and protocol.
    let (ports,): (Vec<Vec<String>>,) = main.call(of, "getPorts", (zone.as_str(),))?;
    let ports = ports.iter().map(|p| p.join("/")).collect();
    Ok((zone, services, ports))
}

/// Programs of the user that wait for connections from outside: what somebody may want to let in.
fn listening() -> Vec<Value> {
    let text = output("ss", &["-tulpnH"]).unwrap_or_default();
    let mut all: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, port) in text.lines().filter_map(socket) {
        let ports = all.entry(name).or_default();
        if !ports.contains(&port) {
            ports.push(port);
        }
    }
    all.into_iter().filter(|(_, p)| p.len() <= 8).map(|(n, p)| json!({"name": n, "ports": p})).collect()
}

/// `udp UNCONN 0 0 0.0.0.0:22000 0.0.0.0:* users:(("syncthing",pid=1,fd=2))`
fn socket(line: &str) -> Option<(String, String)> {
    let f: Vec<&str> = line.split_whitespace().collect();
    let (address, port) = f.get(4)?.rsplit_once(':')?;
    let name = line.split("((\"").nth(1)?.split('"').next()?;
    let number: u16 = port.parse().ok()?;
    let inside = address.starts_with("127.") || address.starts_with("[::1]") || address.contains("%lo");
    // Those above are given out by chance each time, and it would be useless to let them in.
    let passing = number >= 32_768 && f[0] == "udp";
    // These belong to finding things in the network, and the browser opens them too.
    let known = [5353, 1900, 3702, 5355].contains(&number);
    (!inside && !passing && !known).then(|| (name.to_owned(), format!("{number}/{}", f[0])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_can_be_reached_from_outside() {
        let line = |proto: &str, at: &str| {
            format!("{proto} LISTEN 0 4096 {at} 0.0.0.0:* users:((\"mi app\",pid=5,fd=3),(\"x\",pid=6,fd=3))")
        };
        assert_eq!(socket(&line("tcp", "0.0.0.0:8080")), Some(("mi app".into(), "8080/tcp".into())));
        assert_eq!(socket(&line("tcp", "[::]:8080")), Some(("mi app".into(), "8080/tcp".into())));
        for hidden in ["127.0.0.1:631", "[::1]:631", "127.0.0.53%lo:53", "0.0.0.0:5353"] {
            assert_eq!(socket(&line("tcp", hidden)), None, "{hidden}");
        }
        assert_eq!(socket(&line("udp", "0.0.0.0:41234")), None);
        assert_eq!(socket("udp UNCONN 0 0 0.0.0.0:68 0.0.0.0:*"), None);
    }
}
