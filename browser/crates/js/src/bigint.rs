//! Integers of any size: a sign and 64-bit limbs, least significant first, without leading zeros.
use std::cmp::Ordering;

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct BigInt {
    neg: bool,
    mag: Vec<u64>,
}

/// Past this many bits operations fail with a RangeError: a page must not freeze the browser with one product.
pub const MAX_BITS: usize = 1 << 22;

fn trim(v: &mut Vec<u64>) {
    while v.last() == Some(&0) {
        v.pop();
    }
}
fn cmp_mag(a: &[u64], b: &[u64]) -> Ordering {
    a.len()
        .cmp(&b.len())
        .then_with(|| a.iter().rev().cmp(b.iter().rev()))
}
fn add_mag(a: &[u64], b: &[u64]) -> Vec<u64> {
    let (a, b) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut out = Vec::with_capacity(a.len() + 1);
    let mut carry = 0u128;
    for i in 0..a.len() {
        let s = a[i] as u128 + b.get(i).copied().unwrap_or(0) as u128 + carry;
        out.push(s as u64);
        carry = s >> 64;
    }
    if carry > 0 {
        out.push(carry as u64);
    }
    out
}
/// `a - b`, with `a >= b`.
fn sub_mag(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = false;
    for i in 0..a.len() {
        let (x, b1) = a[i].overflowing_sub(b.get(i).copied().unwrap_or(0));
        let (x, b2) = x.overflowing_sub(borrow as u64);
        borrow = b1 | b2;
        out.push(x);
    }
    trim(&mut out);
    out
}
fn mul_mag(a: &[u64], b: &[u64]) -> Vec<u64> {
    if a.is_empty() || b.is_empty() {
        return vec![];
    }
    if a.len().min(b.len()) >= 40 {
        // Karatsuba.
        let h = a.len().max(b.len()) / 2;
        let split = |x: &[u64]| {
            let (mut l, mut u) = (x[..h.min(x.len())].to_vec(), x[h.min(x.len())..].to_vec());
            trim(&mut l);
            trim(&mut u);
            (l, u)
        };
        let ((a0, a1), (b0, b1)) = (split(a), split(b));
        let lo = mul_mag(&a0, &b0);
        let hi = mul_mag(&a1, &b1);
        let mid = sub_mag(
            &sub_mag(&mul_mag(&add_mag(&a0, &a1), &add_mag(&b0, &b1)), &lo),
            &hi,
        );
        let shift = |v: Vec<u64>, n: usize| {
            if v.is_empty() {
                v
            } else {
                [vec![0; n], v].concat()
            }
        };
        let mut r = add_mag(&add_mag(&lo, &shift(mid, h)), &shift(hi, 2 * h));
        trim(&mut r);
        return r;
    }
    let mut out = vec![0u64; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        let mut carry = 0u128;
        for (j, &y) in b.iter().enumerate() {
            let t = x as u128 * y as u128 + out[i + j] as u128 + carry;
            out[i + j] = t as u64;
            carry = t >> 64;
        }
        out[i + b.len()] = carry as u64;
    }
    trim(&mut out);
    out
}
fn div_small(a: &mut Vec<u64>, d: u64) -> u64 {
    let mut rem = 0u128;
    for x in a.iter_mut().rev() {
        let t = rem << 64 | *x as u128;
        *x = (t / d as u128) as u64;
        rem = t % d as u128;
    }
    trim(a);
    rem as u64
}
fn shl_mag(a: &[u64], n: usize) -> Vec<u64> {
    if a.is_empty() {
        return vec![];
    }
    let (w, b) = (n / 64, n % 64);
    let mut out = vec![0; w];
    let mut carry = 0;
    for &x in a {
        out.push(if b == 0 { x } else { x << b | carry });
        carry = if b == 0 { 0 } else { x >> (64 - b) };
    }
    out.push(carry);
    trim(&mut out);
    out
}
fn shr_mag(a: &[u64], n: usize) -> Vec<u64> {
    let (w, b) = (n / 64, n % 64);
    let mut out: Vec<u64> = (w..a.len())
        .map(|i| {
            if b == 0 {
                a[i]
            } else {
                a[i] >> b | a.get(i + 1).map_or(0, |x| x << (64 - b))
            }
        })
        .collect();
    trim(&mut out);
    out
}
/// Knuth's algorithm D.
fn divrem_mag(a: &[u64], b: &[u64]) -> (Vec<u64>, Vec<u64>) {
    if cmp_mag(a, b) == Ordering::Less {
        return (vec![], a.to_vec());
    }
    if b.len() == 1 {
        let mut q = a.to_vec();
        let r = div_small(&mut q, b[0]);
        return (q, if r == 0 { vec![] } else { vec![r] });
    }
    let s = b[b.len() - 1].leading_zeros() as usize;
    let b = shl_mag(b, s);
    let mut u = shl_mag(a, s);
    u.resize(a.len() + 1, 0);
    let n = b.len();
    let mut q = vec![0u64; u.len() - n];
    for j in (0..q.len()).rev() {
        let top = (u[j + n] as u128) << 64 | u[j + n - 1] as u128;
        let mut qh = top / b[n - 1] as u128;
        let mut rh = top % b[n - 1] as u128;
        while qh >> 64 != 0 || qh * b[n - 2] as u128 > (rh << 64 | u[j + n - 2] as u128) {
            qh -= 1;
            rh += b[n - 1] as u128;
            if rh >> 64 != 0 {
                break;
            }
        }
        let (mut borrow, mut carry) = (0i128, 0u128);
        for i in 0..n {
            let p = qh * b[i] as u128 + carry;
            carry = p >> 64;
            let t = u[i + j] as i128 - borrow - (p as u64) as i128;
            u[i + j] = t as u64;
            borrow = (t < 0) as i128;
        }
        let t = u[j + n] as i128 - borrow - carry as i128;
        u[j + n] = t as u64;
        if t < 0 {
            qh -= 1;
            let mut c = 0u128;
            for i in 0..n {
                let t = u[i + j] as u128 + b[i] as u128 + c;
                u[i + j] = t as u64;
                c = t >> 64;
            }
            u[j + n] = u[j + n].wrapping_add(c as u64);
        }
        q[j] = qh as u64;
    }
    trim(&mut q);
    trim(&mut u);
    (q, shr_mag(&u, s))
}

impl BigInt {
    fn new(neg: bool, mut mag: Vec<u64>) -> BigInt {
        trim(&mut mag);
        BigInt {
            neg: neg && !mag.is_empty(),
            mag,
        }
    }
    pub fn from_u64(v: u64) -> BigInt {
        BigInt::new(false, vec![v])
    }
    pub fn from_i64(v: i64) -> BigInt {
        BigInt::new(v < 0, vec![v.unsigned_abs()])
    }
    /// `f` has to be an integer.
    pub fn from_f64(f: f64) -> BigInt {
        let bits = f.to_bits();
        let e = (bits >> 52 & 0x7FF) as i32 - 1075;
        let m = bits & ((1 << 52) - 1) | 1 << 52;
        let mag = if f == 0.0 {
            vec![]
        } else if e >= 0 {
            shl_mag(&[m], e as usize)
        } else if e > -64 {
            vec![m >> -e]
        } else {
            vec![]
        };
        BigInt::new(f < 0.0, mag)
    }
    /// Rounded to the nearest double, ties to even.
    pub fn to_f64(&self) -> f64 {
        let bits = self.bits();
        let m = if bits <= 64 {
            self.mag.first().copied().unwrap_or(0) as f64
        } else if bits > 1024 {
            f64::INFINITY
        } else {
            let cut = bits - 64;
            let mut top = shr_mag(&self.mag, cut)[0];
            let lost = self.mag[..cut / 64].iter().any(|&x| x != 0)
                || !cut.is_multiple_of(64) && self.mag[cut / 64] << (64 - cut % 64) != 0;
            // The lowest bit is far below the rounding point: it only breaks ties.
            top |= lost as u64;
            top as f64 * 2f64.powi(cut as i32)
        };
        if self.neg { -m } else { m }
    }
    pub fn bits(&self) -> usize {
        self.mag
            .last()
            .map_or(0, |t| self.mag.len() * 64 - t.leading_zeros() as usize)
    }
    pub fn bytes(&self) -> usize {
        self.mag.capacity() * 8 + 48
    }
    pub fn is_zero(&self) -> bool {
        self.mag.is_empty()
    }
    pub fn is_neg(&self) -> bool {
        self.neg
    }
    pub fn low_u64(&self) -> u64 {
        let l = self.mag.first().copied().unwrap_or(0);
        if self.neg { l.wrapping_neg() } else { l }
    }
    /// Digits only, at least one, all valid in `radix`.
    pub fn parse(s: &[u8], radix: u32) -> Option<BigInt> {
        if s.is_empty() || s.len() > MAX_BITS / 2 {
            return None;
        }
        if radix.is_power_of_two() {
            let b = radix.trailing_zeros() as usize;
            let mut mag = vec![0u64; s.len() * b / 64 + 1];
            for (i, &c) in s.iter().rev().enumerate() {
                let d = (c as char).to_digit(radix)? as u64;
                let at = i * b;
                mag[at / 64] |= d << (at % 64);
                if at % 64 + b > 64 {
                    mag[at / 64 + 1] |= d >> (64 - at % 64);
                }
            }
            return Some(BigInt::new(false, mag));
        }
        fn go(s: &[u8], radix: u32) -> Option<Vec<u64>> {
            if s.len() <= 16 {
                let mut v = 0u64;
                for &c in s {
                    v = v * radix as u64 + (c as char).to_digit(radix)? as u64;
                }
                return Some(if v == 0 { vec![] } else { vec![v] });
            }
            let k = s.len() / 2;
            let (hi, lo) = (go(&s[..s.len() - k], radix)?, go(&s[s.len() - k..], radix)?);
            Some(add_mag(&mul_mag(&hi, &pow_mag(radix as u64, k)), &lo))
        }
        go(s, radix).map(|m| BigInt::new(false, m))
    }
    pub fn to_radix(&self, radix: u32) -> String {
        if self.is_zero() {
            return "0".into();
        }
        let mut chunk = radix as u64;
        let mut digits = 1;
        while let Some(c) = chunk.checked_mul(radix as u64) {
            chunk = c;
            digits += 1;
        }
        fn go(m: &[u64], radix: u32, chunk: u64, digits: usize, pad: usize, out: &mut Vec<u8>) {
            if m.len() > 30 {
                // Halve by a power of the radix, so that the cost follows the product and not the square.
                let k = (m.len() * 64) as f64 / (radix as f64).log2() / 2.0;
                let k = k as usize;
                let (q, r) = divrem_mag(m, &pow_mag(radix as u64, k));
                go(&q, radix, chunk, digits, pad.saturating_sub(k), out);
                go(&r, radix, chunk, digits, k, out);
                return;
            }
            let mut m = m.to_vec();
            let mut rev = vec![];
            while !m.is_empty() {
                let mut r = div_small(&mut m, chunk);
                for _ in 0..digits {
                    if m.is_empty() && r == 0 {
                        break;
                    }
                    rev.push(
                        char::from_digit((r % radix as u64) as u32, radix).unwrap_or('0') as u8,
                    );
                    r /= radix as u64;
                }
            }
            while rev.len() < pad {
                rev.push(b'0');
            }
            out.extend(rev.iter().rev());
        }
        let mut out = vec![];
        go(&self.mag, radix, chunk, digits, 0, &mut out);
        let s: String = out
            .iter()
            .skip_while(|&&c| c == b'0')
            .map(|&c| c as char)
            .collect();
        if self.neg { format!("-{s}") } else { s }
    }
    pub fn neg(&self) -> BigInt {
        BigInt::new(!self.neg, self.mag.clone())
    }
    pub fn add(&self, o: &BigInt) -> BigInt {
        if self.neg == o.neg {
            return BigInt::new(self.neg, add_mag(&self.mag, &o.mag));
        }
        match cmp_mag(&self.mag, &o.mag) {
            Ordering::Equal => BigInt::default(),
            Ordering::Greater => BigInt::new(self.neg, sub_mag(&self.mag, &o.mag)),
            Ordering::Less => BigInt::new(o.neg, sub_mag(&o.mag, &self.mag)),
        }
    }
    pub fn sub(&self, o: &BigInt) -> BigInt {
        self.add(&o.neg())
    }
    pub fn mul(&self, o: &BigInt) -> Option<BigInt> {
        (self.bits() + o.bits() <= MAX_BITS)
            .then(|| BigInt::new(self.neg != o.neg, mul_mag(&self.mag, &o.mag)))
    }
    /// Quotient towards zero and remainder; `None` when dividing by zero.
    pub fn divrem(&self, o: &BigInt) -> Option<(BigInt, BigInt)> {
        if o.is_zero() {
            return None;
        }
        let (q, r) = divrem_mag(&self.mag, &o.mag);
        Some((BigInt::new(self.neg != o.neg, q), BigInt::new(self.neg, r)))
    }
    /// `None` when the result would be too big. The exponent is not negative.
    pub fn pow(&self, e: &BigInt) -> Option<BigInt> {
        if e.is_zero() {
            return Some(BigInt::from_u64(1));
        }
        if self.is_zero() || self.mag == [1] {
            return Some(BigInt::new(self.neg && e.mag[0] & 1 == 1, self.mag.clone()));
        }
        if e.mag.len() > 1
            || e.mag[0] as usize > MAX_BITS
            || (self.bits() - 1) * e.mag[0] as usize > MAX_BITS
        {
            return None;
        }
        let (mut n, mut base, mut r) = (e.mag[0], self.clone(), BigInt::from_u64(1));
        loop {
            if n & 1 == 1 {
                r = r.mul(&base)?;
            }
            n >>= 1;
            if n == 0 {
                return Some(r);
            }
            base = base.mul(&base)?;
        }
    }
    /// Left when `n` is positive, right (towards minus infinity) when negative.
    pub fn shift(&self, n: &BigInt, left: bool) -> Option<BigInt> {
        if self.is_zero() || n.is_zero() {
            return Some(self.clone());
        }
        let huge = n.mag.len() > 1 || n.mag[0] as usize > MAX_BITS;
        if left != n.neg {
            if huge || self.bits() + n.mag[0] as usize > MAX_BITS {
                return None;
            }
            return Some(BigInt::new(self.neg, shl_mag(&self.mag, n.mag[0] as usize)));
        }
        let floor = if self.neg {
            BigInt::from_i64(-1)
        } else {
            BigInt::default()
        };
        if huge || n.mag[0] as usize >= self.bits() {
            return Some(floor);
        }
        let k = n.mag[0] as usize;
        let r = BigInt::new(self.neg, shr_mag(&self.mag, k));
        let lost = self.mag[..k / 64].iter().any(|&x| x != 0)
            || !k.is_multiple_of(64) && self.mag[k / 64] << (64 - k % 64) != 0;
        Some(if self.neg && lost { r.add(&floor) } else { r })
    }
    /// Two's complement in `n` limbs.
    fn twos(&self, n: usize) -> Vec<u64> {
        let mut v = self.mag.clone();
        v.resize(n, 0);
        if self.neg {
            let mut carry = true;
            for x in &mut v {
                let (y, c) = (!*x).overflowing_add(carry as u64);
                *x = y;
                carry = c;
            }
        }
        v
    }
    fn from_twos(mut v: Vec<u64>, neg: bool) -> BigInt {
        if neg {
            let mut carry = true;
            for x in &mut v {
                let (y, c) = (!*x).overflowing_add(carry as u64);
                *x = y;
                carry = c;
            }
        }
        BigInt::new(neg, v)
    }
    pub fn bitop(&self, o: &BigInt, f: impl Fn(u64, u64) -> u64) -> BigInt {
        let n = self.mag.len().max(o.mag.len()) + 1;
        let v: Vec<u64> = self
            .twos(n)
            .into_iter()
            .zip(o.twos(n))
            .map(|(a, b)| f(a, b))
            .collect();
        let neg = v[n - 1] >> 63 == 1;
        BigInt::from_twos(v, neg)
    }
    /// Modulo 2^bits, read as signed or not.
    pub fn wrap(&self, bits: usize, signed: bool) -> Option<BigInt> {
        if bits == 0 {
            return Some(BigInt::default());
        }
        if self.bits() < bits && (!self.neg || signed) {
            return Some(self.clone());
        }
        if bits > MAX_BITS {
            return None;
        }
        let n = bits.div_ceil(64);
        let mut v = self.twos(n.max(self.mag.len()));
        v.truncate(n);
        if !bits.is_multiple_of(64) {
            v[n - 1] &= (1 << (bits % 64)) - 1;
        }
        let neg = signed && v[(bits - 1) / 64] >> ((bits - 1) % 64) & 1 == 1;
        if neg && !bits.is_multiple_of(64) {
            v[n - 1] |= !0 << (bits % 64);
        }
        Some(BigInt::from_twos(v, neg))
    }
    pub fn cmp_f64(&self, f: f64) -> Option<Ordering> {
        if f.is_nan() {
            return None;
        }
        if f.is_infinite() {
            return Some(if f > 0.0 {
                Ordering::Less
            } else {
                Ordering::Greater
            });
        }
        let t = f.trunc();
        Some(
            self.cmp(&BigInt::from_f64(t))
                .then_with(|| t.partial_cmp(&f).unwrap_or(Ordering::Equal)),
        )
    }
}
fn pow_mag(base: u64, mut n: usize) -> Vec<u64> {
    let (mut b, mut r) = (vec![base], vec![1]);
    while n > 0 {
        if n & 1 == 1 {
            r = mul_mag(&r, &b);
        }
        n >>= 1;
        if n > 0 {
            b = mul_mag(&b, &b);
        }
    }
    r
}
impl PartialOrd for BigInt {
    fn partial_cmp(&self, o: &BigInt) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for BigInt {
    fn cmp(&self, o: &BigInt) -> Ordering {
        match (self.neg, o.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => cmp_mag(&self.mag, &o.mag),
            (true, true) => cmp_mag(&o.mag, &self.mag),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn b(s: &str) -> BigInt {
        match s.strip_prefix('-') {
            Some(s) => BigInt::parse(s.as_bytes(), 10).unwrap().neg(),
            None => BigInt::parse(s.as_bytes(), 10).unwrap(),
        }
    }
    #[test]
    fn round_trips_and_division_agree_with_multiplication() {
        let mut x = b("123456789012345678901234567890");
        for i in 1..40u64 {
            x = x.mul(&BigInt::from_u64(u64::MAX - i * 7919)).unwrap();
            assert_eq!(b(&x.to_radix(10)), x);
            assert_eq!(BigInt::parse(x.to_radix(16).as_bytes(), 16).unwrap(), x);
            let d = b("-98765432109876543210987654321098765432109876543210");
            let (q, r) = x.divrem(&d).unwrap();
            assert_eq!(q.mul(&d).unwrap().add(&r), x);
            assert!(cmp_mag(&r.mag, &d.mag) == Ordering::Less);
        }
        let big = BigInt::from_u64(3).pow(&BigInt::from_u64(20000)).unwrap();
        assert_eq!(b(&big.to_radix(10)), big);
    }
    #[test]
    fn negative_numbers_behave_as_twos_complement() {
        assert_eq!(b("-5").bitop(&b("3"), |a, b| a & b), b("3"));
        assert_eq!(b("-5").shift(&b("1"), false).unwrap(), b("-3"));
        assert_eq!(b("255").wrap(8, true).unwrap(), b("-1"));
        assert_eq!(b("-1").wrap(64, false).unwrap(), b("18446744073709551615"));
        assert_eq!(b("9007199254740993").to_f64(), 9007199254740992.0);
        assert_eq!(b("-9007199254740995").to_f64(), -9007199254740996.0);
    }
}
