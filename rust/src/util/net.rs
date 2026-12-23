//! HTTP.
use super::*;
use serde_json::Value;
use std::{fs, io, path::Path, path::PathBuf, time::Duration};

/// Largest answer and largest file accepted: a faulty server must not fill the memory or the disk.
const JSON_LIMIT: u64 = 64 << 20;
const FILE_LIMIT: u64 = 512 << 20;

pub fn http(timeout: u64) -> ureq::Agent {
    agent(Some(Duration::from_secs(timeout)), ureq::config::IpFamily::Any)
}

/// For answers that arrive little by little for as long as they need, such as those of an AI.
pub fn http_unhurried() -> ureq::Agent {
    agent(None, ureq::config::IpFamily::Any)
}

fn agent(timeout: Option<Duration>, family: ureq::config::IpFamily) -> ureq::Agent {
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
        .timeout_global(timeout)
        .timeout_connect(Some(Duration::from_secs(30)))
        .ip_family(family)
        .user_agent(concat!("liminal/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// An error with the server's name. Not the whole address, which could hold something private.
pub fn net(url: &str) -> impl Fn(ureq::Error) -> String {
    let host = url.split("://").last().and_then(|u| u.split(['/', '?']).next()).unwrap_or(url).to_owned();
    move |e| match e {
        ureq::Error::Io(_) | ureq::Error::Timeout(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => {
            let text = match near(&host) {
                true => tr("Could not reach %1. Check that the server is running."),
                false => tr("Could not reach %1. Check your internet connection."),
            };
            text.replace("%1", &host)
        }
        e => format!("red ({host}): {e}"),
    }
}

/// A server of this computer or of the local network: the internet has nothing to do with it.
fn near(host: &str) -> bool {
    use std::net::IpAddr;
    let name = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    name == "localhost"
        || match name.parse() {
            Ok(IpAddr::V4(a)) => a.is_loopback() || a.is_private() || a.is_link_local(),
            Ok(IpAddr::V6(a)) => a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local(),
            Err(_) => false,
        }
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
    save(url, agent_or_ours(http(1800).get(url), agent).call().map_err(net(url))?, to, FILE_LIMIT)
}

/// A picture of a web page: small, and soon or never; more time only if a larger one is accepted. Many networks announce
/// IPv6 and do not carry it, so that comes second.
pub fn download_small(url: &str, to: &Path, agent_name: &str, limit: u64) -> Res {
    use ureq::config::IpFamily;
    let time = Duration::from_secs((3 * (limit >> 20)).max(60));
    let get = |f| agent_or_ours(agent(Some(time), f).get(url), agent_name).call();
    let res = get(IpFamily::Ipv4Only).or_else(|e| match e {
        ureq::Error::StatusCode(_) => Err(e),
        _ => get(IpFamily::Any),
    });
    save(url, res.map_err(net(url))?, to, limit)
}

fn save(url: &str, mut res: ureq::http::Response<ureq::Body>, to: &Path, limit: u64) -> Res {
    if let Some(d) = to.parent() {
        fs::create_dir_all(d).map_err(|e| fail(d, e))?;
    }
    // Two downloads of the same file must not mix.
    let part = PathBuf::from(format!("{}.{}.part", to.display(), std::process::id()));
    let mut f = fs::File::create(&part).map_err(|e| fail(&part, e))?;
    let mut body = res.body_mut().with_config().limit(limit).reader();
    let done = io::copy(&mut body, &mut f).and_then(|_| fs::rename(&part, to));
    done.map_err(|e| {
        let _ = fs::remove_file(&part);
        format!("{url}: {e}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_nearby() {
        for host in ["localhost", "localhost:11434", "127.0.0.1:8080", "192.168.1.20:1234", "10.0.0.3", "[::1]:8080", "[fd00::5]"]
        {
            assert!(near(host), "{host}");
        }
        for host in ["example.org", "8.8.8.8", "192.168.1.5.example.org", "localhost.example.org:80", "[2001:db8::1]:80", ""] {
            assert!(!near(host), "{host}");
        }
    }
}
