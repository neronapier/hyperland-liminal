//! Lists that keep the first few elements inside, without asking for memory: most objects have few properties,
//! and most strings are short.
use crate::value::Value;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

const FEW: usize = 4;
/// Values: the properties of an object, or the variables of an environment.
#[derive(Clone)]
pub enum Slots {
    Few(u8, [Value; FEW]),
    Many(Vec<Value>),
}
impl Slots {
    #[inline]
    pub const fn new() -> Slots {
        Slots::Few(0, [Value::UNDEFINED; FEW])
    }
    #[inline]
    pub fn push(&mut self, v: Value) {
        match self {
            Slots::Few(n, a) => {
                if let Some(x) = a.get_mut(*n as usize) {
                    *x = v;
                    *n += 1;
                } else {
                    let mut m = Vec::with_capacity(FEW * 2);
                    m.extend_from_slice(a);
                    m.push(v);
                    *self = Slots::Many(m);
                }
            }
            Slots::Many(m) => m.push(v),
        }
    }
    pub fn pop(&mut self) -> Option<Value> {
        match self {
            Slots::Few(n, a) => {
                *n = n.checked_sub(1)?;
                Some(a[*n as usize])
            }
            Slots::Many(m) => m.pop(),
        }
    }
    /// Room for `n` in all, in a list that is still empty.
    #[inline]
    pub fn make_room(&mut self, n: usize) {
        if n > FEW {
            *self = Slots::Many(Vec::with_capacity(n));
        }
    }
    pub fn retain(&mut self, keep: impl FnMut(&Value) -> bool) {
        let mut v = self.to_vec();
        v.retain(keep);
        *self = v.into();
    }
    /// How many values there is room for outside.
    #[inline]
    pub fn outside(&self) -> usize {
        match self {
            Slots::Few(..) => 0,
            Slots::Many(m) => m.capacity(),
        }
    }
}
impl From<Vec<Value>> for Slots {
    fn from(v: Vec<Value>) -> Slots {
        if v.len() > FEW {
            Slots::Many(v)
        } else {
            v[..].into()
        }
    }
}
impl From<&[Value]> for Slots {
    #[inline]
    fn from(v: &[Value]) -> Slots {
        if v.len() > FEW {
            return Slots::Many(v.to_vec());
        }
        let mut a = [Value::UNDEFINED; FEW];
        a[..v.len()].copy_from_slice(v);
        Slots::Few(v.len() as u8, a)
    }
}
impl Deref for Slots {
    type Target = [Value];
    #[inline(always)]
    fn deref(&self) -> &[Value] {
        match self {
            Slots::Few(n, a) => &a[..(*n as usize).min(FEW)],
            Slots::Many(m) => m,
        }
    }
}
impl DerefMut for Slots {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [Value] {
        match self {
            Slots::Few(n, a) => &mut a[..(*n as usize).min(FEW)],
            Slots::Many(m) => m,
        }
    }
}

const SHORT: usize = 22;
/// The Latin-1 text of a string, which never changes.
#[derive(Clone)]
pub enum Bytes {
    Short(u8, [u8; SHORT]),
    Long(Rc<[u8]>),
}
impl Bytes {
    /// Bytes outside.
    pub fn outside(&self) -> usize {
        match self {
            Bytes::Short(..) => 0,
            Bytes::Long(s) => s.len() + 16,
        }
    }
}
impl Deref for Bytes {
    type Target = [u8];
    #[inline(always)]
    fn deref(&self) -> &[u8] {
        match self {
            Bytes::Short(n, a) => &a[..(*n as usize).min(SHORT)],
            Bytes::Long(s) => s,
        }
    }
}
impl From<&[u8]> for Bytes {
    #[inline]
    fn from(s: &[u8]) -> Bytes {
        if s.len() > SHORT {
            return Bytes::Long(s.into());
        }
        let mut a = [0; SHORT];
        a[..s.len()].copy_from_slice(s);
        Bytes::Short(s.len() as u8, a)
    }
}
impl From<Vec<u8>> for Bytes {
    fn from(s: Vec<u8>) -> Bytes {
        s[..].into()
    }
}
impl FromIterator<u8> for Bytes {
    fn from_iter<I: IntoIterator<Item = u8>>(i: I) -> Bytes {
        i.into_iter().collect::<Vec<u8>>().into()
    }
}
impl std::fmt::Debug for Bytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self[..].fmt(f)
    }
}
