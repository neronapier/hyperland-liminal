//! Exchanges a Google service account key for an access token.
use crate::{cli::Command, util::*};
use base64::{Engine, prelude::*};
use ring::{rand::SystemRandom, rsa::KeyPair, signature};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";

pub const COMMANDS: &[Command] = &[Command {
    name: "gcloud token",
    about: "Cambia una clave de cuenta de servicio de Google por un token; la lee de SERVICE_KEY_CONTENT o de la entrada estándar",
    run: |_| run(),
    ..Command::BASE
}];

/// The key is not taken as an argument, because every user can read those in /proc.
fn run() -> Res<i32> {
    let key = match std::env::var("SERVICE_KEY_CONTENT") {
        Ok(k) if !k.is_empty() => k,
        _ => std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())?,
    };
    if key.trim().is_empty() {
        return Err("falta la clave, en SERVICE_KEY_CONTENT o en la entrada estándar".into());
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
    let mut res = http(30).post(url).config().http_status_as_error(false).build().send_form(form).map_err(net(url))?;
    let status = res.status();
    let body: Value = read_answer(url, res.body_mut())?;
    let Some(token) = body["access_token"].as_str() else {
        let why = body["error_description"].as_str().or(body["error"].as_str()).unwrap_or("respuesta sin token");
        return Err(format!("Google ({status}): {why}"));
    };
    Ok(json!({ "token": token, "expiry": now + body["expires_in"].as_u64().unwrap_or(3600) }))
}

fn field<'a>(key: &'a Value, name: &str) -> Res<&'a str> {
    key[name].as_str().ok_or_else(|| format!("a la clave le falta {name}"))
}

/// Header and claims, which is what gets signed.
fn unsigned(key: &Value, now: u64) -> Res<String> {
    let mut header = json!({ "typ": "JWT", "alg": "RS256" });
    if let Some(id) = key["private_key_id"].as_str() {
        header["kid"] = id.into();
    }
    let claims = json!({ "iat": now, "exp": now + 3600, "iss": field(key, "client_email")?, "aud": TOKEN_URL, "scope": SCOPE });
    let b64 = |v: Value| BASE64_URL_SAFE_NO_PAD.encode(v.to_string());
    Ok(format!("{}.{}", b64(header), b64(claims)))
}

fn jwt(key: &Value, now: u64) -> Res<String> {
    let text = unsigned(key, now)?;
    let pem = field(key, "private_key")?;
    let body: String = pem.lines().map(str::trim).filter(|l| !l.starts_with("-----")).collect();
    let der = BASE64_STANDARD.decode(body).map_err(|_| "la clave privada no es PEM válido")?;
    let pair = if pem.contains("BEGIN RSA PRIVATE KEY") { KeyPair::from_der(&der) } else { KeyPair::from_pkcs8(&der) }
        .map_err(|e| format!("clave privada no válida: {e}"))?;
    let mut sig = vec![0; pair.public().modulus_len()];
    pair.sign(&signature::RSA_PKCS1_SHA256, &SystemRandom::new(), text.as_bytes(), &mut sig).map_err(|_| "no se pudo firmar")?;
    Ok(format!("{text}.{}", BASE64_URL_SAFE_NO_PAD.encode(&sig)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_contents() {
        let key = json!({ "client_email": "prueba@ejemplo.test", "private_key_id": "abc" });
        let text = unsigned(&key, 1000).unwrap();
        let parts: Vec<Value> =
            text.split('.').map(|p| serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(p).unwrap()).unwrap()).collect();
        assert_eq!(parts[0], json!({ "typ": "JWT", "alg": "RS256", "kid": "abc" }));
        assert_eq!(parts[1], json!({ "iat": 1000, "exp": 4600, "iss": "prueba@ejemplo.test", "aud": TOKEN_URL, "scope": SCOPE }));
    }

    #[test]
    fn incomplete_keys_say_what_is_missing() {
        assert_eq!(jwt(&json!({}), 0).unwrap_err(), "a la clave le falta client_email");
        assert_eq!(jwt(&json!({ "client_email": "a" }), 0).unwrap_err(), "a la clave le falta private_key");
        assert!(jwt(&json!({ "client_email": "a", "private_key": "??" }), 0).is_err());
        assert!(token("no").is_err());
    }
}
