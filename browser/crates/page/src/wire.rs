//! How messages become bytes. What comes from a page may have been written by someone who took over its process, so
//! reading checks everything and never asks for more memory than what has arrived.
use lb_net::{
    Blocked, CacheMode, CertificateProblem, Credentials, Destination, Error, Head, Headers, Mode,
    Redirect, ReferrerPolicy, Security, Tainting, Url,
};
use std::sync::Arc;

pub trait Wire: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn take(input: &mut &[u8]) -> Option<Self>;
}

macro_rules! numbers {
    ($($t:ty),*) => { $(
        impl Wire for $t {
            fn put(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
            fn take(input: &mut &[u8]) -> Option<Self> {
                let (a, rest) = input.split_first_chunk()?;
                *input = rest;
                Some(Self::from_le_bytes(*a))
            }
        }
    )* };
}
numbers!(u8, u16, u32, u64, i32, i64, f32, f64);

impl Wire for bool {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }
    fn take(input: &mut &[u8]) -> Option<Self> {
        match u8::take(input)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

fn bytes<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = u32::take(input)? as usize;
    let (a, rest) = input.split_at_checked(n)?;
    *input = rest;
    Some(a)
}

fn put_bytes(b: &[u8], out: &mut Vec<u8>) {
    // Four gigabytes in one piece are refused before, in `Request::max_body`.
    let n = u32::try_from(b.len()).unwrap_or(0);
    n.put(out);
    out.extend_from_slice(&b[..n as usize]);
}

impl Wire for String {
    fn put(&self, out: &mut Vec<u8>) {
        put_bytes(self.as_bytes(), out);
    }
    fn take(input: &mut &[u8]) -> Option<Self> {
        String::from_utf8(bytes(input)?.to_vec()).ok()
    }
}

/// Bytes as they are. A `Vec<u8>` would go one by one.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Blob(pub Arc<Vec<u8>>);

impl Wire for Blob {
    fn put(&self, out: &mut Vec<u8>) {
        put_bytes(&self.0, out);
    }
    fn take(input: &mut &[u8]) -> Option<Self> {
        Some(Self(Arc::new(bytes(input)?.to_vec())))
    }
}

impl<T: Wire> Wire for Option<T> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_some().put(out);
        if let Some(v) = self {
            v.put(out);
        }
    }
    fn take(input: &mut &[u8]) -> Option<Self> {
        Some(if bool::take(input)? {
            Some(T::take(input)?)
        } else {
            None
        })
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u32).put(out);
        self.iter().for_each(|v| v.put(out));
    }
    fn take(input: &mut &[u8]) -> Option<Self> {
        let n = u32::take(input)?;
        let mut v = vec![];
        for _ in 0..n {
            v.push(T::take(input)?);
        }
        Some(v)
    }
}

impl<T: Wire, E: Wire> Wire for Result<T, E> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_ok().put(out);
        match self {
            Ok(v) => v.put(out),
            Err(e) => e.put(out),
        }
    }
    fn take(input: &mut &[u8]) -> Option<Self> {
        Some(if bool::take(input)? {
            Ok(T::take(input)?)
        } else {
            Err(E::take(input)?)
        })
    }
}

impl<T: Wire> Wire for Arc<T> {
    fn put(&self, out: &mut Vec<u8>) {
        (**self).put(out);
    }
    fn take(input: &mut &[u8]) -> Option<Self> {
        T::take(input).map(Arc::new)
    }
}

impl<A: Wire, B: Wire> Wire for (A, B) {
    fn put(&self, out: &mut Vec<u8>) {
        self.0.put(out);
        self.1.put(out);
    }
    fn take(input: &mut &[u8]) -> Option<Self> {
        Some((A::take(input)?, B::take(input)?))
    }
}

impl Wire for Url {
    fn put(&self, out: &mut Vec<u8>) {
        self.to_string().put(out);
    }
    fn take(input: &mut &[u8]) -> Option<Self> {
        String::take(input)?.parse().ok()
    }
}

impl Wire for Headers {
    fn put(&self, out: &mut Vec<u8>) {
        self.0.put(out);
    }
    fn take(input: &mut &[u8]) -> Option<Self> {
        Vec::take(input).map(Self)
    }
}

/// A struct, or an enum with fields by name, that is sent field by field.
#[macro_export]
macro_rules! wire {
    ($(#[$m:meta])* pub struct $name:ident { $($(#[$fm:meta])* pub $f:ident : $t:ty,)* }) => {
        $(#[$m])* pub struct $name { $($(#[$fm])* pub $f: $t,)* }
        $crate::wire!(impl struct $name { $($f),* });
    };
    (impl struct $name:ident { $($f:ident),* }) => {
        impl $crate::wire::Wire for $name {
            fn put(&self, out: &mut Vec<u8>) { $(self.$f.put(out);)* }
            fn take(input: &mut &[u8]) -> Option<Self> {
                $(let $f = $crate::wire::Wire::take(input)?;)*
                Some(Self { $($f),* })
            }
        }
    };
    ($(#[$m:meta])* pub enum $name:ident { $($(#[$vm:meta])* $v:ident $({ $($f:ident : $t:ty),* $(,)? })? ,)* }) => {
        #[allow(clippy::large_enum_variant)]
        $(#[$m])* pub enum $name { $($(#[$vm])* $v $({ $($f: $t),* })?,)* }
        impl $crate::wire::Wire for $name {
            fn put(&self, out: &mut Vec<u8>) {
                #[allow(non_camel_case_types, clippy::enum_variant_names)]
                #[repr(u8)]
                enum Tag { $($v),* }
                match self {
                    $(Self::$v $({ $($f),* })? => { out.push(Tag::$v as u8); $($($f.put(out);)*)? })*
                }
            }
            fn take(input: &mut &[u8]) -> Option<Self> {
                #[allow(non_camel_case_types, clippy::enum_variant_names)]
                #[repr(u8)]
                enum Tag { $($v),* }
                let tag = u8::take(input)?;
                $(if tag == Tag::$v as u8 {
                    $($(let $f = $crate::wire::Wire::take(input)?;)*)?
                    return Some(Self::$v $({ $($f),* })?);
                })*
                None
            }
        }
    };
}

/// Enums of others without fields, by their place in the list.
macro_rules! plain {
    ($($name:ident { $($v:ident),* $(,)? })*) => { $(
        impl Wire for $name {
            fn put(&self, out: &mut Vec<u8>) {
                const ALL: &[$name] = &[$($name::$v),*];
                out.push(ALL.iter().position(|v| v == self).unwrap_or(0) as u8);
            }
            fn take(input: &mut &[u8]) -> Option<Self> {
                const ALL: &[$name] = &[$($name::$v),*];
                ALL.get(usize::from(u8::take(input)?)).copied()
            }
        }
    )* };
}

plain! {
    Destination { Empty, Document, Frame, Style, Script, AddedScript, Worker, Image, Font, Media }
    Mode { Navigate, SameOrigin, NoCors, Cors }
    Credentials { Omit, SameOrigin, Include }
    Redirect { Follow, Error, Manual }
    CacheMode { Default, NoStore, Reload, NoCache, ForceCache, OnlyIfCached }
    ReferrerPolicy {
        NoReferrer, NoReferrerWhenDowngrade, Origin, OriginWhenCrossOrigin, SameOrigin, StrictOrigin,
        StrictOriginWhenCrossOrigin, UnsafeUrl,
    }
    Tainting { Basic, Cors, Opaque, OpaqueRedirect }
}

wire!(impl struct Security { protocol, cipher, issuer, valid_from, valid_until });
wire!(impl struct Head { url, status, status_text, headers, tainting, redirected, from_cache, security });

const ERRORS: &[Error] = {
    use CertificateProblem as P;
    &[
        Error::InvalidUrl,
        Error::NameNotFound,
        Error::Offline,
        Error::Refused,
        Error::Timeout,
        Error::ConnectionLost,
        Error::NamesSilent,
        Error::Certificate(P::Expired),
        Error::Certificate(P::NotYetValid),
        Error::Certificate(P::WrongName),
        Error::Certificate(P::UnknownIssuer),
        Error::Certificate(P::Revoked),
        Error::Certificate(P::Other),
        Error::Tls,
        Error::Protocol,
        Error::TooBig,
        Error::Unpack,
        Error::TooManyRedirects,
        Error::Blocked(Blocked::MixedContent),
        Error::Blocked(Blocked::Csp),
        Error::Blocked(Blocked::Cors),
        Error::Blocked(Blocked::Scheme),
        Error::Blocked(Blocked::BadPort),
        Error::Blocked(Blocked::FileAccess),
        Error::Blocked(Blocked::Framing),
        Error::Blocked(Blocked::LocalNetwork),
        Error::FileNotFound,
        Error::FileDenied,
        Error::NotCached,
        Error::Cancelled,
    ]
};

impl Wire for Error {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(ERRORS.iter().position(|e| e == self).unwrap_or(0) as u8);
    }
    fn take(input: &mut &[u8]) -> Option<Self> {
        ERRORS.get(usize::from(u8::take(input)?)).cloned()
    }
}

pub fn encode(m: &impl Wire) -> Vec<u8> {
    let mut out = vec![];
    m.put(&mut out);
    out
}

/// The whole of it: something left over is as wrong as something missing.
pub fn decode<T: Wire>(mut data: &[u8]) -> Option<T> {
    T::take(&mut data).filter(|_| data.is_empty())
}
