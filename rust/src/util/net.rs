//! HTTP.
use super::*;
use serde_json::Value;
use std::{fs, io, path::Path, path::PathBuf, time::Duration};

/// Largest answer and largest file accepted: a faulty server must not fill the memory or the disk.
const JSON_LIMIT: u64 = 64 << 20;
const FILE_LIMIT: u64 = 512 << 20;

pub fn http(timeout: u64) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    // ring is already here for other things; aws-lc, the one that rustls prefers, would add a C library.
    #[allow(deprecated)]
    let ring = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(ring)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(timeout)))
        .user_agent(concat!("liminal/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// An error with the server's name. Not the whole address, which could hold something private.
pub fn net(url: &str) -> impl Fn(ureq::Error) -> String {
    let host = url.split("://").last().and_then(|u| u.split(['/', '?']).next()).unwrap_or(url).to_owned();
    move |e| format!("red ({host}): {e}")
}

fn agent_or_ours(
    mut r: ureq::RequestBuilder<ureq::typestate::WithoutBody>,
    agent: &str,
) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
    if !agent.is_empty() {
        r = r.header("User-Agent", agent);
    }
    r
}

pub fn read_answer(url: &str, body: &mut ureq::Body) -> Res<Value> {
    body.with_config().limit(JSON_LIMIT).read_json().map_err(net(url))
}

/// `agent` replaces our user agent, unless empty.
pub fn get_json(url: &str, agent: &str) -> Res<Value> {
    let mut res = agent_or_ours(http(30).get(url), agent).call().map_err(net(url))?;
    read_answer(url, res.body_mut())
}

pub fn post_json(url: &str, headers: &[(&str, &str)], body: &Value, timeout: u64) -> Res<Value> {
    let r = headers.iter().fold(http(timeout).post(url), |r, (k, v)| r.header(*k, *v));
    read_answer(url, r.send_json(body).map_err(net(url))?.body_mut())
}

pub fn download(url: &str, to: &Path, agent: &str) -> Res {
    let mut res = agent_or_ours(http(1800).get(url), agent).call().map_err(net(url))?;
    if let Some(d) = to.parent() {
        fs::create_dir_all(d).map_err(|e| fail(d, e))?;
    }
    // Two downloads of the same file must not mix.
    let part = PathBuf::from(format!("{}.{}.part", to.display(), std::process::id()));
    let mut f = fs::File::create(&part).map_err(|e| fail(&part, e))?;
    let mut body = res.body_mut().with_config().limit(FILE_LIMIT).reader();
    let done = io::copy(&mut body, &mut f).and_then(|_| fs::rename(&part, to));
    done.map_err(|e| {
        let _ = fs::remove_file(&part);
        format!("{url}: {e}")
    })
}
