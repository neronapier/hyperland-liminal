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
    Long(Shared<u8>),
}
impl Bytes {
    /// Bytes outside.
    pub fn outside(&self) -> usize {
        match self {
            Bytes::Short(..) => 0,
            Bytes::Long(s) => s.outside(),
        }
    }
    /// A part of it, without copying it if it is most of it.
    pub fn part(&self, a: usize, b: usize) -> Bytes {
        match self {
            Bytes::Long(s) if b - a > SHORT => Bytes::Long(s.part(a, b)),
            _ => self[a..b].into(),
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
        if s.len() > SHORT {
            return Bytes::Long(s.into());
        }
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

/// A long text, or a part of one that others have too.
#[derive(Clone)]
pub struct Shared<T> {
    all: Rc<Vec<T>>,
    start: u32,
    len: u32,
}
impl<T: Copy> Shared<T> {
    /// Its part of the bytes, among all that have them.
    pub fn outside(&self) -> usize {
        self.all.capacity() * size_of::<T>() / Rc::strong_count(&self.all) + 40
    }
    pub fn part(&self, a: usize, b: usize) -> Shared<T> {
        // A small part would keep all the rest alive.
        if (b - a) * 2 < self.all.len() {
            return self[a..b].into();
        }
        Shared {
            all: self.all.clone(),
            start: self.start + a as u32,
            len: (b - a) as u32,
        }
    }
}
impl<T> Deref for Shared<T> {
    type Target = [T];
    #[inline(always)]
    fn deref(&self) -> &[T] {
        let a = self.start as usize;
        &self.all[a..a + self.len as usize]
    }
}
impl<T> From<Vec<T>> for Shared<T> {
    fn from(mut v: Vec<T>) -> Shared<T> {
        if v.capacity() > v.len() + v.len() / 4 {
            v.shrink_to_fit();
        }
        Shared {
            start: 0,
            len: v.len() as u32,
            all: Rc::new(v),
        }
    }
}
impl<T: Copy> From<&[T]> for Shared<T> {
    fn from(s: &[T]) -> Shared<T> {
        s.to_vec().into()
    }
}
impl<T: std::fmt::Debug> std::fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self[..].fmt(f)
    }
}

/// The elements of an array. Taking the first one only moves the start: queues are common.
#[derive(Clone, Default)]
pub struct Items {
    all: Vec<Value>,
    /// The ones before it have gone.
    start: u32,
}
impl Items {
    pub const fn new() -> Items {
        Items {
            all: Vec::new(),
            start: 0,
        }
    }
    #[inline(always)]
    pub fn get(&self, i: usize) -> Option<&Value> {
        self.all.get(self.start as usize + i)
    }
    #[inline(always)]
    pub fn get_mut(&mut self, i: usize) -> Option<&mut Value> {
        self.all.get_mut(self.start as usize + i)
    }
    #[inline(always)]
    pub fn len(&self) -> usize {
        self.all.len() - self.start as usize
    }
    #[inline]
    pub fn push(&mut self, v: Value) {
        self.all.push(v);
    }
    #[inline]
    pub fn pop(&mut self) -> Option<Value> {
        if self.is_empty() {
            return None;
        }
        self.all.pop()
    }
    pub fn capacity(&self) -> usize {
        self.all.capacity()
    }
    pub fn pop_front(&mut self) -> Option<Value> {
        let v = *self.get(0)?;
        self.start += 1;
        // Each one is moved once at most for every one that goes.
        if self.start as usize * 2 > self.all.len() {
            self.vec();
        }
        Some(v)
    }
    /// The vector, with nothing before the first one.
    pub fn vec(&mut self) -> &mut Vec<Value> {
        if self.start > 0 {
            self.all.drain(..self.start as usize);
            self.start = 0;
            if self.all.capacity() > 64 && self.all.len() * 4 < self.all.capacity() {
                self.all.shrink_to(self.all.len() * 2);
            }
        }
        &mut self.all
    }
}
impl From<Vec<Value>> for Items {
    fn from(all: Vec<Value>) -> Items {
        Items { all, start: 0 }
    }
}
impl Deref for Items {
    type Target = [Value];
    #[inline(always)]
    fn deref(&self) -> &[Value] {
        self.all.get(self.start as usize..).unwrap_or_default()
    }
}
impl DerefMut for Items {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [Value] {
        self.all.get_mut(self.start as usize..).unwrap_or_default()
    }
}
