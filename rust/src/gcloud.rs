//! Exchanges a Google service account key for an access token.
use crate::util::*;
use base64::{Engine, prelude::*};
use ring::{rand::SystemRandom, rsa::KeyPair, signature};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";

/// The key may also come in SERVICE_KEY_CONTENT, where other users can't see it (arguments are public in /proc).
pub fn run(args: Vec<String>) -> Res<i32> {
    let key = match args.as_slice() {
        [cmd, key] if cmd == "token" => key.clone(),
        [cmd] if cmd == "token" => std::env::var("SERVICE_KEY_CONTENT").unwrap_or_default(),
        _ => String::new(),
    };
    if key.is_empty() {
        return Err("uso: liminal gcloud token '<json>'  (o con la clave en SERVICE_KEY_CONTENT)".into());
    }
    println!("{}", token(&key)?);
    Ok(0)
}

fn token(key: &str) -> Res<Value> {
    let key: Value = serde_json::from_str(key).map_err(|_| "la clave no es JSON válido")?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs();
    let url = key["token_uri"].as_str().unwrap_or(TOKEN_URL);
    let assertion = jwt(&key, now)?;
    let form = [("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"), ("assertion", assertion.as_str())];
    let mut res = http(30).post(url).config().http_status_as_error(false).build().send_form(form).map_err(net)?;
    let status = res.status();
    let body: Value = res.body_mut().read_json().map_err(net)?;
    let Some(token) = body["access_token"].as_str() else {
        let why = body["error_description"].as_str().or(body["error"].as_str()).unwrap_or("respuesta sin token");
        return Err(format!("Google ({status}): {why}"));
    };
    Ok(json!({ "token": token, "expiry": now + body["expires_in"].as_u64().unwrap_or(3600) }))
}

fn jwt(key: &Value, now: u64) -> Res<String> {
    let field = |k: &str| key[k].as_str().ok_or(format!("a la clave le falta {k}"));
    let mut header = json!({ "typ": "JWT", "alg": "RS256" });
    if let Some(id) = key["private_key_id"].as_str() {
        header["kid"] = id.into();
    }
    let claims = json!({ "iat": now, "exp": now + 3600, "iss": field("client_email")?, "aud": TOKEN_URL, "scope": SCOPE });
    let b64 = |b: &[u8]| BASE64_URL_SAFE_NO_PAD.encode(b);
    let text = format!("{}.{}", b64(header.to_string().as_bytes()), b64(claims.to_string().as_bytes()));

    let pem = field("private_key")?;
    let body: String = pem.lines().map(str::trim).filter(|l| !l.starts_with("-----")).collect();
    let der = BASE64_STANDARD.decode(body).map_err(|_| "la clave privada no es PEM válido")?;
    let pair = if pem.contains("BEGIN RSA PRIVATE KEY") { KeyPair::from_der(&der) } else { KeyPair::from_pkcs8(&der) }
        .map_err(|e| format!("clave privada no válida: {e}"))?;
    let mut sig = vec![0; pair.public().modulus_len()];
    pair.sign(&signature::RSA_PKCS1_SHA256, &SystemRandom::new(), text.as_bytes(), &mut sig)
        .map_err(|_| "no se pudo firmar")?;
    Ok(format!("{text}.{}", b64(&sig)))
}
