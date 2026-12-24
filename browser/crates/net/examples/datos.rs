//! Makes the data of the package `liminal-browser-datos`: which certificates were cancelled and which sites are only
//! visited over TLS. Everything is public, it is asked for with the browser itself, and nothing of who asks goes in it.
//!
//!     cargo run --release -p lb-net --example datos -- FOLDER
use base64::{Engine, prelude::BASE64_STANDARD as BASE64};
use lb_net::{Cancel, Config, Fetcher, Request, date, hsts, revoked};
use ring::digest::{SHA256, digest};
use serde_json::Value;
use std::{path::PathBuf, sync::Arc};

type Failure = Box<dyn std::error::Error>;

const RECORDS: &str =
    "https://firefox.settings.services.mozilla.com/v1/buckets/security-state/collections";
const FILES: &str = "https://firefox-settings-attachments.cdn.mozilla.net/";
const SITES: &str = "https://raw.githubusercontent.com/mozilla-firefox/firefox/main/security/manager/ssl/nsSTSPreloadList.inc";

fn get(f: &Arc<Fetcher>, url: &str) -> Result<Vec<u8>, Failure> {
    let r = f.fetch(Request::navigate(url.parse()?), &Cancel::default())?;
    if !r.ok() {
        return Err(format!("{url}: {}", r.status).into());
    }
    Ok(Arc::unwrap_or_clone(r.body))
}

fn records(f: &Arc<Fetcher>, name: &str) -> Result<Vec<Value>, Failure> {
    let mut all: Value = serde_json::from_slice(&get(f, &format!("{RECORDS}/{name}/records"))?)?;
    match all["data"].take() {
        Value::Array(a) if !a.is_empty() => Ok(a),
        _ => Err(format!("{name}: no hay nada").into()),
    }
}

/// The last whole list and all that has been added to it since, each piece as it was published.
fn cancelled(f: &Arc<Fetcher>) -> Result<Vec<Vec<u8>>, Failure> {
    let mut all = records(f, "cert-revocations")?;
    all.retain(|r| r["channel"] == "default");
    all.sort_by_key(|r| r["effectiveTimestamp"].as_i64());
    let whole = all.iter().rposition(|r| r["incremental"] == false);
    let mut out = vec![];
    for r in &all[whole.ok_or("no hay una lista entera")?..] {
        let a = &r["attachment"];
        let place = a["location"].as_str().ok_or("falta dónde está")?;
        let body = get(f, &format!("{FILES}{place}"))?;
        let sum: String = (digest(&SHA256, &body).as_ref().iter())
            .map(|b| format!("{b:02x}"))
            .collect();
        if a["hash"].as_str() != Some(&sum) {
            return Err(format!("{place}: no es lo que dice ser").into());
        }
        out.push(body);
    }
    Ok(out)
}

fn middle(f: &Arc<Fetcher>) -> Result<Vec<[u8; 32]>, Failure> {
    let mut out = vec![];
    for r in records(f, "onecrl")? {
        let get = |k: &str| r[k].as_str().and_then(|t| BASE64.decode(t).ok());
        out.push(match (get("issuerName"), get("serialNumber")) {
            (Some(i), Some(s)) => revoked::by_number(&i, &s),
            _ => match (get("subject"), get("pubKeyHash")) {
                (Some(s), Some(k)) => revoked::by_key(&s, &k),
                _ => return Err("un certificado intermedio sin nombre".into()),
            },
        });
    }
    Ok(out)
}

fn main() -> Result<(), Failure> {
    let to = PathBuf::from(std::env::args().nth(1).ok_or("falta la carpeta")?);
    std::fs::create_dir_all(&to)?;
    let f = Fetcher::new(Config::default())?;

    let (cards, middle) = (cancelled(&f)?, middle(&f)?);
    let mut out = revoked::MAGIC.to_vec();
    out.extend((cards.len() as u64).to_le_bytes());
    for c in &cards {
        out.extend((c.len() as u64).to_le_bytes());
        out.extend(c);
    }
    out.extend((middle.len() as u64).to_le_bytes());
    out.extend(middle.concat());
    let path = to.join("revocados");
    std::fs::write(&path, &out)?;
    // The browser itself has to understand it.
    let (until, _) = revoked::Revoked::open(&path)?.until();
    println!(
        "revocados: {} bytes, {} partes, {} intermedios, hasta el {}",
        out.len(),
        cards.len(),
        middle.len(),
        date::format(until)
    );

    let text = get(&f, SITES)?;
    let list = hsts::Preload::pack(std::str::from_utf8(&text)?).ok_or("la lista ha cambiado")?;
    let known = hsts::Preload::read(&list).ok_or("la lista no se puede leer")?;
    std::fs::write(to.join("solo-https"), &list)?;
    println!(
        "solo-https: {} bytes, {} sitios, hasta el {}",
        list.len(),
        known.len(),
        date::format(known.until())
    );
    Ok(())
}
