//! The public tests of the URL standard. They are not kept here: `browser/tests/README.md` says how to get them.
use lb_net::Url;
use serde_json::Value;
use std::path::PathBuf;

fn load(name: &str) -> Option<Value> {
    let dir = std::env::var_os("LB_PRUEBAS_URL").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/externas/url"),
        PathBuf::from,
    );
    let Ok(text) = std::fs::read_to_string(dir.join(name)) else {
        eprintln!("{name}: no está; se omite");
        return None;
    };
    serde_json::from_str(&text).ok()
}

/// Half surrogates cannot be written in UTF-8: the engine replaces them before they get here.
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn part(u: &Url, name: &str) -> String {
    let with = |mark: &str, v: Option<&str>| match v {
        Some(v) if !v.is_empty() => format!("{mark}{v}"),
        _ => String::new(),
    };
    match name {
        "href" => u.to_string(),
        "origin" => u.origin().to_string(),
        "protocol" => format!("{}:", u.scheme()),
        "username" => u.username().into(),
        "password" => u.password().into(),
        "host" => u.host_and_port(),
        "hostname" => u.hostname(),
        "port" => u.port().map(|p| p.to_string()).unwrap_or_default(),
        "pathname" => u.path(),
        "search" => with("?", u.query()),
        "hash" => with("#", u.fragment()),
        _ => String::new(),
    }
}

const PARTS: [&str; 11] = [
    "href", "origin", "protocol", "username", "password", "host", "hostname", "port", "pathname",
    "search", "hash",
];

#[test]
fn urltestdata() {
    let Some(data) = load("urltestdata.json") else {
        return;
    };
    let (mut total, mut failed) = (0, vec![]);
    for t in data
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t.is_object())
    {
        total += 1;
        let base = t["base"].as_str().map(|b| Url::parse(b, None));
        let got = match base {
            Some(Err(e)) => Err(e),
            Some(Ok(b)) => Url::parse(text(&t["input"]), Some(&b)),
            None => Url::parse(text(&t["input"]), None),
        };
        let ok = match &got {
            Err(_) => t["failure"].as_bool() == Some(true),
            Ok(u) => {
                t["failure"].as_bool() != Some(true)
                    && PARTS
                        .iter()
                        .all(|p| t[p].as_str().is_none_or(|e| e == part(u, p)))
            }
        };
        if !ok {
            failed.push(format!(
                "{} (base {}): {:?}",
                t["input"],
                t["base"],
                got.map(|u| u.to_string())
            ));
        }
    }
    println!("urltestdata: {} de {total}", total - failed.len());
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn setters() {
    let Some(data) = load("setters_tests.json") else {
        return;
    };
    let (mut total, mut failed) = (0, vec![]);
    for (name, tests) in data.as_object().into_iter().flatten() {
        if name == "comment" {
            continue;
        }
        for t in tests.as_array().into_iter().flatten() {
            total += 1;
            let mut u = match Url::parse(text(&t["href"]), None) {
                Ok(u) => u,
                Err(_) => {
                    failed.push(format!("{}", t["href"]));
                    continue;
                }
            };
            let v = text(&t["new_value"]);
            match name.as_str() {
                "protocol" => u.set_protocol(v),
                "username" => u.set_username(v),
                "password" => u.set_password(v),
                "host" => u.set_host(v),
                "hostname" => u.set_hostname(v),
                "port" => u.set_port(v),
                "pathname" => u.set_path(v),
                "search" => u.set_query(v),
                "hash" => u.set_fragment(v),
                _ => {
                    if let Ok(n) = Url::parse(v, None) {
                        u = n;
                    }
                }
            }
            for (p, e) in t["expected"].as_object().into_iter().flatten() {
                if text(e) != part(&u, p) {
                    failed.push(format!(
                        "{name}: {} = {}: {p} {e} != {}",
                        t["href"],
                        t["new_value"],
                        part(&u, p)
                    ));
                }
            }
        }
    }
    println!("setters: {} de {total}", total - failed.len());
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn to_ascii() {
    let Some(data) = load("toascii.json") else {
        return;
    };
    let (mut total, mut failed) = (0, vec![]);
    for t in data
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t.is_object())
    {
        total += 1;
        let got = Url::parse(&format!("https://{}/x", text(&t["input"])), None).ok();
        if got.as_ref().map(Url::hostname).as_deref() != t["output"].as_str() {
            failed.push(format!("{t}: {got:?}"));
        }
    }
    println!("toascii: {} de {total}", total - failed.len());
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
