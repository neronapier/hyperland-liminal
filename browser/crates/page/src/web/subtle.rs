//! The numbers of `crypto.subtle` (`subtle.js`), with `ring`. Everything here comes from the page and may be anything.
use super::window::base64;
use crate::world::World;
use lb_js::{Args, Cx, ElemType, JsResult, Value};
use ring::{
    aead, digest, hkdf, hmac, pbkdf2,
    rand::{SecureRandom, SystemRandom},
    signature::{self, EcdsaKeyPair, KeyPair, RsaPublicKeyComponents, UnparsedPublicKey},
};
use std::{num::NonZeroU32, rc::Rc};

/// It is read when a page needs it. What a page can replace is taken now.
const LAZY: &str = r#"((read, run) => {
    const native = { run, Object, Promise, JSON, Uint8Array, ArrayBuffer, DOMException, TypeError, Array, String, Number };
    let made;
    const load = () => made ??= read()(native);
    const put = (k, value) => Object.defineProperty(globalThis, k, { value, writable: true, configurable: true });
    for (const k of ["CryptoKey", "SubtleCrypto"])
        Object.defineProperty(globalThis, k, {
            get() { const v = load()[k]; put(k, v); return v; },
            set(v) { put(k, v); },
            configurable: true,
        });
    Object.defineProperty(Crypto.prototype, "subtle", { get() { return load().subtle; }, configurable: true, enumerable: true });
})"#;

pub fn define(cx: &mut Cx, w: &Rc<World>) -> JsResult<()> {
    // As the standard says: whoever is in the middle could change the page that keeps the keys.
    if !w.state.borrow().rights().origin().is_trustworthy() {
        return Ok(());
    }
    let f = cx.eval_script(LAZY, "", 1)?;
    let read = cx.new_closure("", 0, |cx, _| {
        cx.eval_script(include_str!("subtle.js"), "", 1)
    });
    let run = cx.new_closure("", 1, run);
    cx.call(f, Value::UNDEFINED, &[read.into(), run.into()])?;
    Ok(())
}

/// `null`: it cannot be.
fn run(cx: &mut Cx, a: &Args) -> JsResult {
    let op = cx.to_rust_string(a.get(0))?;
    let text = |cx: &mut Cx, i: usize| cx.to_rust_string(a.get(i));
    let data = |cx: &Cx, i: usize| cx.bytes(a.get(i)).map(<[u8]>::to_vec).unwrap_or_default();
    let size = |cx: &mut Cx, i: usize| Ok(cx.to_number(a.get(i))?.clamp(0.0, 4e9) as usize);
    let out = match op.as_str() {
        "copy" => cx.bytes(a.get(1)).map(<[u8]>::to_vec),
        "random" => {
            let mut b = vec![0; size(cx, 1)?.min(1 << 17)];
            SystemRandom::new().fill(&mut b).ok().map(|()| b)
        }
        "to64" => {
            let t = base64(&data(cx, 1)).replace('+', "-").replace('/', "_");
            return Ok(cx.string(t.trim_end_matches('=')).into());
        }
        "un64" => {
            let t = text(cx, 1)?.replace('-', "+").replace('_', "/");
            lb_net::data::forgiving_base64(t.as_bytes())
        }
        "digest" => {
            let h = text(cx, 1)?;
            Some(digest::digest(sum(&h), &data(cx, 2)).as_ref().to_vec())
        }
        "hmac" => {
            let h = text(cx, 1)?;
            let k = hmac::Key::new(mac(&h), &data(cx, 2));
            if !a.get(4).is_undefined() {
                let good = hmac::verify(&k, &data(cx, 3), &data(cx, 4)).is_ok();
                return Ok(good.into());
            }
            Some(hmac::sign(&k, &data(cx, 3)).as_ref().to_vec())
        }
        "seal" | "open" => cipher(
            op == "seal",
            &data(cx, 1),
            &data(cx, 2),
            &data(cx, 3),
            data(cx, 4),
        ),
        "pair" => {
            let curve = text(cx, 1)?;
            let Some((d, p)) = new_pair(&curve) else {
                return Ok(Value::NULL);
            };
            return two(cx, d, p);
        }
        "fits" => {
            let curve = text(cx, 1)?;
            return Ok(pair(&curve, &data(cx, 2), &data(cx, 3)).is_some().into());
        }
        "sign" => {
            let curve = text(cx, 1)?;
            pair(&curve, &data(cx, 2), &data(cx, 3))
                .and_then(|k| k.sign(&SystemRandom::new(), &data(cx, 4)).ok())
                .map(|s| s.as_ref().to_vec())
        }
        "verify" => {
            let how = text(cx, 1)?;
            let (key, said, sign, e) = (data(cx, 2), data(cx, 3), data(cx, 4), data(cx, 5));
            return Ok(verify(&how, &key, &e, &said, &sign).into());
        }
        "rsa" => {
            let Some((n, e)) = rsa_parts(&data(cx, 1)) else {
                return Ok(Value::NULL);
            };
            return two(cx, n, e);
        }
        "spki" => Some(rsa_spki(&data(cx, 1), &data(cx, 2))),
        "bits" => {
            let n = data(cx, 1);
            let n = &n[n.iter().take_while(|b| **b == 0).count()..];
            let first = n.first().map_or(0, |b| b.leading_zeros());
            return Ok(Value::number(n.len() as f64 * 8.0 - f64::from(first)));
        }
        "hkdf" => {
            let h = match text(cx, 1)?.as_str() {
                "SHA-1" => hkdf::HKDF_SHA1_FOR_LEGACY_USE_ONLY,
                "SHA-384" => hkdf::HKDF_SHA384,
                "SHA-512" => hkdf::HKDF_SHA512,
                _ => hkdf::HKDF_SHA256,
            };
            let mut out = vec![0; size(cx, 5)?.min(255 * 64)];
            let key = hkdf::Salt::new(h, &data(cx, 3)).extract(&data(cx, 2));
            let info = data(cx, 4);
            let info = [&info[..]];
            let good = key
                .expand(&info, Long(out.len()))
                .and_then(|o| o.fill(&mut out));
            good.ok().map(|()| out)
        }
        "pbkdf2" => {
            let h = match text(cx, 1)?.as_str() {
                "SHA-1" => pbkdf2::PBKDF2_HMAC_SHA1,
                "SHA-384" => pbkdf2::PBKDF2_HMAC_SHA384,
                "SHA-512" => pbkdf2::PBKDF2_HMAC_SHA512,
                _ => pbkdf2::PBKDF2_HMAC_SHA256,
            };
            let mut out = vec![0; size(cx, 4)?.min(1 << 21)];
            let times = NonZeroU32::new(size(cx, 5)? as u32).unwrap_or(NonZeroU32::MIN);
            if !out.is_empty() {
                pbkdf2::derive(h, times, &data(cx, 3), &data(cx, 2), &mut out);
            }
            Some(out)
        }
        _ => None,
    };
    Ok(match out {
        Some(b) => cx.new_typed_array(ElemType::U8, b).into(),
        None => Value::NULL,
    })
}

fn two(cx: &mut Cx, a: Vec<u8>, b: Vec<u8>) -> JsResult {
    let a = cx.new_typed_array(ElemType::U8, a);
    let held = cx.global_handle(a);
    let b = cx.new_typed_array(ElemType::U8, b).into();
    Ok(cx.new_array(vec![held.get(), b]).into())
}

/// How much `hkdf` has to give.
struct Long(usize);
impl hkdf::KeyType for Long {
    fn len(&self) -> usize {
        self.0
    }
}

fn sum(hash: &str) -> &'static digest::Algorithm {
    match hash {
        "SHA-1" => &digest::SHA1_FOR_LEGACY_USE_ONLY,
        "SHA-384" => &digest::SHA384,
        "SHA-512" => &digest::SHA512,
        _ => &digest::SHA256,
    }
}
fn mac(hash: &str) -> hmac::Algorithm {
    match hash {
        "SHA-1" => hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
        "SHA-384" => hmac::HMAC_SHA384,
        "SHA-512" => hmac::HMAC_SHA512,
        _ => hmac::HMAC_SHA256,
    }
}

fn cipher(seal: bool, key: &[u8], iv: &[u8], more: &[u8], mut data: Vec<u8>) -> Option<Vec<u8>> {
    let how = match key.len() {
        16 => &aead::AES_128_GCM,
        32 => &aead::AES_256_GCM,
        _ => return None,
    };
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(how, key).ok()?);
    let iv = aead::Nonce::try_assume_unique_for_key(iv).ok()?;
    let more = aead::Aad::from(more);
    if seal {
        key.seal_in_place_append_tag(iv, more, &mut data).ok()?;
    } else {
        let n = key.open_in_place(iv, more, &mut data).ok()?.len();
        data.truncate(n);
    }
    Some(data)
}

fn signs(curve: &str) -> &'static signature::EcdsaSigningAlgorithm {
    match curve {
        "P-384" => &signature::ECDSA_P384_SHA384_FIXED_SIGNING,
        _ => &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
    }
}

fn pair(curve: &str, d: &[u8], point: &[u8]) -> Option<EcdsaKeyPair> {
    let r = SystemRandom::new();
    EcdsaKeyPair::from_private_key_and_public_key(signs(curve), d, point, &r).ok()
}

fn new_pair(curve: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    let r = SystemRandom::new();
    let made = EcdsaKeyPair::generate_pkcs8(signs(curve), &r).ok()?;
    let k = EcdsaKeyPair::from_pkcs8(signs(curve), made.as_ref(), &r).ok()?;
    // `ring` always writes it so: after a fixed beginning, the number.
    let (from, size) = if curve == "P-384" { (35, 48) } else { (36, 32) };
    let d = made.as_ref().get(from..from + size)?.to_vec();
    let point = k.public_key().as_ref().to_vec();
    pair(curve, &d, &point)?;
    Some((d, point))
}

fn verify(how: &str, key: &[u8], e: &[u8], data: &[u8], sign: &[u8]) -> bool {
    use signature as s;
    let curve: &dyn s::VerificationAlgorithm = match how {
        "P-256" => &s::ECDSA_P256_SHA256_FIXED,
        "P-384" => &s::ECDSA_P384_SHA384_FIXED,
        _ => {
            let how = match how {
                "RSASSA-PKCS1-v1_5SHA-1" => &s::RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY,
                "RSASSA-PKCS1-v1_5SHA-256" => &s::RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY,
                "RSASSA-PKCS1-v1_5SHA-384" => &s::RSA_PKCS1_2048_8192_SHA384,
                "RSASSA-PKCS1-v1_5SHA-512" => &s::RSA_PKCS1_1024_8192_SHA512_FOR_LEGACY_USE_ONLY,
                "RSA-PSSSHA-256" => &s::RSA_PSS_2048_8192_SHA256,
                "RSA-PSSSHA-384" => &s::RSA_PSS_2048_8192_SHA384,
                "RSA-PSSSHA-512" => &s::RSA_PSS_2048_8192_SHA512,
                _ => return false,
            };
            let trim = |b: &[u8]| b[b.iter().take_while(|b| **b == 0).count()..].to_vec();
            let key = RsaPublicKeyComponents {
                n: trim(key),
                e: trim(e),
            };
            return key.verify(how, data, sign).is_ok();
        }
    };
    UnparsedPublicKey::new(curve, key)
        .verify(data, sign)
        .is_ok()
}

/// `1.2.840.113549.1.1.1`, without parameters.
const RSA: &[u8] = &[
    0x30, 13, 6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 1, 5, 0,
];

/// One piece of DER, if it is a `tag`.
fn piece<'a>(b: &mut &'a [u8], tag: u8) -> Option<&'a [u8]> {
    let (head, rest) = b.split_first_chunk::<2>()?;
    if head[0] != tag {
        return None;
    }
    let (n, rest) = match head[1] {
        n @ ..=0x7f => (usize::from(n), rest),
        n @ (0x81 | 0x82) => {
            let (size, rest) = rest.split_at_checked(usize::from(n - 0x80))?;
            let n = size.iter().fold(0, |n, b| n << 8 | usize::from(*b));
            (n, rest)
        }
        _ => return None,
    };
    let (inside, rest) = rest.split_at_checked(n)?;
    *b = rest;
    Some(inside)
}

/// The two numbers of a public key of RSA.
fn rsa_parts(mut b: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut all = piece(&mut b, 0x30)?.strip_prefix(RSA)?;
    let mut bits = piece(&mut all, 3)?.strip_prefix(&[0])?;
    let mut key = piece(&mut bits, 0x30)?;
    let number = |k: &mut &[u8]| {
        let n = piece(k, 2)?;
        Some(n.strip_prefix(&[0]).unwrap_or(n).to_vec()).filter(|n| !n.is_empty())
    };
    let (n, e) = (number(&mut key)?, number(&mut key)?);
    let end = b.is_empty() && all.is_empty() && bits.is_empty() && key.is_empty();
    end.then_some((n, e))
}

fn rsa_spki(n: &[u8], e: &[u8]) -> Vec<u8> {
    let put = |tag: u8, inside: &[u8]| {
        let size = inside.len();
        let mut out = match size {
            0..0x80 => vec![tag, size as u8],
            0x80..0x100 => vec![tag, 0x81, size as u8],
            _ => vec![tag, 0x82, (size >> 8) as u8, size as u8],
        };
        out.extend_from_slice(inside);
        out
    };
    let number = |n: &[u8]| match n.first() {
        // It would be negative.
        Some(0x80..) => put(2, &[&[0], n].concat()),
        _ => put(2, n),
    };
    let key = put(0x30, &[number(n), number(e)].concat());
    put(0x30, &[RSA, &put(3, &[&[0], &key[..]].concat())].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_of_rsa_are_read_and_written() {
        for n in [vec![0x91; 256], vec![0x71; 128], vec![0x80; 100]] {
            let b = rsa_spki(&n, &[1, 0, 1]);
            assert_eq!(rsa_parts(&b), Some((n, vec![1, 0, 1])));
            for i in 0..b.len() {
                assert_eq!(rsa_parts(&b[..i]), None);
                for v in [0, 0x7f, 0x80, 0x82, 0xff] {
                    let mut c = b.clone();
                    c[i] = v;
                    if let Some((n, e)) = rsa_parts(&c) {
                        verify("RSASSA-PKCS1-v1_5SHA-256", &n, &e, b"x", &[1; 256]);
                    }
                }
            }
        }
    }

    #[test]
    fn a_new_pair_is_whole() {
        for (curve, size) in [("P-256", 32), ("P-384", 48)] {
            let (d, p) = new_pair(curve).unwrap();
            assert_eq!((d.len(), p.len()), (size, 2 * size + 1));
            let s = pair(curve, &d, &p).unwrap();
            let s = s.sign(&SystemRandom::new(), b"hola").unwrap();
            assert!(verify(curve, &p, &[], b"hola", s.as_ref()));
            assert!(!verify(curve, &p, &[], b"Hola", s.as_ref()));
            assert!(pair(curve, &p[1..=size], &p).is_none());
        }
    }
}
