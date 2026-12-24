//! Fonts as they travel through the network: WOFF 1 and 2, back to how they are in a disk.
use std::io::Read;

/// Nobody publishes a page with a font larger than this, and a bomb would.
const MOST: usize = 64 << 20;
/// The largest ones do not get to forty.
const MOST_TABLES: u16 = 1024;

/// The font inside, or the same bytes if they were not wrapped. `None` if it is broken.
pub fn unwrap_font(data: Vec<u8>) -> Option<Vec<u8>> {
    match data.get(..4)? {
        b"wOFF" => woff1(&data),
        b"wOF2" => woff2(&data),
        _ => Some(data),
    }
}

/// Reads big-endian numbers without ever going out.
struct In<'a>(&'a [u8]);

impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.0.len() {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        Some(self.take(2)?.iter().fold(0, |a, b| a << 8 | *b as u16))
    }
    fn i16(&mut self) -> Option<i16> {
        Some(self.u16()? as i16)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(self.take(4)?.iter().fold(0, |a, b| a << 8 | *b as u32))
    }
    /// `UIntBase128`.
    fn base128(&mut self) -> Option<u32> {
        let mut v = 0u32;
        for i in 0..5 {
            let b = self.u8()?;
            if (i == 0 && b == 0x80) || v & 0xfe00_0000 != 0 {
                return None;
            }
            v = v << 7 | (b & 127) as u32;
            if b & 128 == 0 {
                return Some(v);
            }
        }
        None
    }
    /// `255UInt16`.
    fn short(&mut self) -> Option<u16> {
        Some(match self.u8()? {
            253 => self.u16()?,
            254 => self.u8()? as u16 + 506,
            255 => self.u8()? as u16 + 253,
            v => v as u16,
        })
    }
}

/// Puts the tables together with their directory.
fn assemble(flavor: u32, mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|t| t.0);
    let n = tables.len() as u16;
    let log = 15 - n.max(1).leading_zeros() as u16;
    let mut out = vec![];
    out.extend(flavor.to_be_bytes());
    for v in [n, 16 << log, log, n * 16 - (16 << log).min(n * 16)] {
        out.extend(v.to_be_bytes());
    }
    let mut at = 12 + tables.len() * 16;
    for (tag, t) in &tables {
        let sum = t.chunks(4).fold(0u32, |s, c| {
            let mut b = [0; 4];
            b[..c.len()].copy_from_slice(c);
            s.wrapping_add(u32::from_be_bytes(b))
        });
        out.extend(tag);
        for v in [sum, at as u32, t.len() as u32] {
            out.extend(v.to_be_bytes());
        }
        at += t.len().next_multiple_of(4);
    }
    for (_, t) in &tables {
        out.extend(t);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

fn woff1(data: &[u8]) -> Option<Vec<u8>> {
    let mut r = In(data.get(4..)?);
    let flavor = r.u32()?;
    r.u32()?;
    let n = r.u16().filter(|n| *n <= MOST_TABLES)?;
    r.take(30)?;
    let mut tables = vec![];
    let mut total = 0;
    for _ in 0..n {
        let tag: [u8; 4] = r.take(4)?.try_into().ok()?;
        let (at, packed, len) = (r.u32()? as usize, r.u32()? as usize, r.u32()? as usize);
        r.u32()?;
        total += len;
        if total > MOST {
            return None;
        }
        let body = data.get(at..at.checked_add(packed)?)?;
        let t = if packed < len {
            let mut out = Vec::new();
            let z = flate2::read::ZlibDecoder::new(body);
            z.take(len as u64).read_to_end(&mut out).ok()?;
            out
        } else {
            body.to_vec()
        };
        if t.len() != len {
            return None;
        }
        tables.push((tag, t));
    }
    Some(assemble(flavor, tables))
}

const TAGS: &[u8; 252] = b"cmapheadhheahmtxmaxpnameOS/2postcvt fpgmglyflocaprepCFF VORGEBDTEBLCgasphdmxkernLTSHPCLTVDMXvheavmtxBASEGDEFGPOSGSUBEBSCJSTFMATHCBDTCBLCCOLRCPALSVG sbixacntavarbdatblocbslncvarfdscfeatfmtxfvargvarhstyjustlcarmortmorxopbdproptrakZapfSilfGlatGlocFeatSill";

fn woff2(data: &[u8]) -> Option<Vec<u8>> {
    let mut r = In(data.get(4..)?);
    let flavor = r.u32()?;
    r.u32()?;
    let n = r.u16().filter(|n| *n <= MOST_TABLES)?;
    r.take(6)?;
    let packed = r.u32()? as usize;
    r.take(24)?;
    // Each table: name, final size, and size and form inside.
    let mut list = vec![];
    for _ in 0..n {
        let flags = r.u8()?;
        let i = (flags & 63) as usize;
        let tag: [u8; 4] = if i == 63 {
            r.take(4)?.try_into().ok()?
        } else {
            TAGS.get(i * 4..i * 4 + 4)?.try_into().ok()?
        };
        let len = r.base128()? as usize;
        let form = flags >> 6;
        let glyphs = matches!(&tag, b"glyf" | b"loca");
        let changed = if glyphs { form != 3 } else { form != 0 };
        let inside = if changed { r.base128()? as usize } else { len };
        list.push((tag, inside, changed));
    }
    let total: usize = list.iter().map(|t| t.1).sum();
    if total > MOST {
        return None;
    }
    // Collections are so rare in pages that they are not supported.
    if flavor == 0x7474_6366 {
        return None;
    }
    let body = r.take(packed)?;
    let mut all = Vec::with_capacity(total.min(MOST));
    brotli_decompressor::Decompressor::new(body, 4096)
        .take(total as u64)
        .read_to_end(&mut all)
        .ok()?;
    if all.len() != total {
        return None;
    }
    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![];
    let mut at = 0;
    let mut bounds = vec![];
    let mut metrics = None;
    for (tag, inside, changed) in &list {
        let t = &all[at..at + inside];
        at += inside;
        match tag {
            b"glyf" if *changed => {
                let g = glyphs(t)?;
                bounds = g.2;
                tables.push((*b"glyf", g.0));
                tables.push((*b"loca", g.1));
            }
            b"loca" if *changed => {}
            b"hmtx" if *changed => metrics = Some(t),
            _ => tables.push((*tag, t.to_vec())),
        }
    }
    if let Some(m) = metrics {
        let head = tables.iter().find(|t| &t.0 == b"hhea")?;
        let count = In(head.1.get(34..)?).u16()? as usize;
        tables.push((*b"hmtx", side_bearings(m, count, &bounds)?));
    }
    Some(assemble(flavor, tables))
}

/// `hmtx` without what can be read from the outlines.
fn side_bearings(data: &[u8], count: usize, bounds: &[i16]) -> Option<Vec<u8>> {
    let mut r = In(data);
    let flags = r.u8()?;
    let n = bounds.len();
    if count == 0 || count > n {
        return None;
    }
    let widths: Vec<u16> = (0..count).map(|_| r.u16()).collect::<Option<_>>()?;
    let mut read = |from: usize, to: usize, missing: bool| -> Option<Vec<i16>> {
        (from..to)
            .map(|i| if missing { Some(bounds[i]) } else { r.i16() })
            .collect()
    };
    let first = read(0, count, flags & 1 != 0)?;
    let rest = read(count, n, flags & 2 != 0)?;
    let mut out = Vec::with_capacity(count * 4 + rest.len() * 2);
    for (w, l) in widths.iter().zip(&first) {
        out.extend(w.to_be_bytes());
        out.extend(l.to_be_bytes());
    }
    rest.iter().for_each(|l| out.extend(l.to_be_bytes()));
    Some(out)
}

/// `glyf` and `loca` from their seven streams, and the left end of each glyph.
fn glyphs(data: &[u8]) -> Option<(Vec<u8>, Vec<u8>, Vec<i16>)> {
    let mut r = In(data);
    r.u16()?;
    let options = r.u16()?;
    let count = r.u16()? as usize;
    let long = r.u16()? != 0;
    let sizes: Vec<usize> = (0..7)
        .map(|_| r.u32().map(|v| v as usize))
        .collect::<Option<_>>()?;
    let mut s = vec![];
    for n in &sizes {
        s.push(In(r.take(*n)?));
    }
    let overlaps = if options & 1 != 0 {
        r.take(count.div_ceil(8))?
    } else {
        &[]
    };
    let [contours, points, flags, coords, composite, boxes, code] = &mut s[..] else {
        return None;
    };
    let has_box = boxes.take(count.div_ceil(32) * 4)?;
    let mut out: Vec<u8> = vec![];
    let mut places = vec![0u32];
    let mut left = vec![];
    for i in 0..count {
        let n = contours.i16()?;
        let boxed = has_box[i / 8] & (128 >> (i % 8)) != 0;
        let mut x_min = 0;
        if n == 0 {
            if boxed {
                return None;
            }
        } else if n < 0 {
            // Made of others: always with its box.
            if !boxed {
                return None;
            }
            let b = boxes.take(8)?;
            x_min = i16::from_be_bytes([b[0], b[1]]);
            out.extend(n.to_be_bytes());
            out.extend(b);
            let mut instructions = false;
            loop {
                let f = composite.u16()?;
                let size = 2
                    + if f & 1 != 0 { 4 } else { 2 }
                    + match f {
                        f if f & 8 != 0 => 2,
                        f if f & 64 != 0 => 4,
                        f if f & 128 != 0 => 8,
                        _ => 0,
                    };
                out.extend(f.to_be_bytes());
                out.extend(composite.take(size)?);
                instructions |= f & 256 != 0;
                if f & 32 == 0 {
                    break;
                }
            }
            if instructions {
                let len = coords.short()?;
                out.extend(len.to_be_bytes());
                out.extend(code.take(len as usize)?);
            }
        } else {
            let mut ends = vec![];
            let mut total = 0usize;
            for _ in 0..n {
                total += points.short()? as usize;
                ends.push(total.checked_sub(1)? as u16);
            }
            if total > 65_535 {
                return None;
            }
            let mut p: Vec<(i16, i16, bool)> = Vec::with_capacity(total);
            let (mut x, mut y) = (0i16, 0i16);
            for _ in 0..total {
                let f = flags.u8()?;
                let (dx, dy) = triplet(f & 127, coords)?;
                (x, y) = (x.wrapping_add(dx), y.wrapping_add(dy));
                p.push((x, y, f & 128 == 0));
            }
            let len = coords.short()?;
            let hints = code.take(len as usize)?;
            let b: Vec<u8> = if boxed {
                boxes.take(8)?.to_vec()
            } else {
                let low = |f: fn(&(i16, i16, bool)) -> i16| p.iter().map(f).min().unwrap_or(0);
                let high = |f: fn(&(i16, i16, bool)) -> i16| p.iter().map(f).max().unwrap_or(0);
                [low(|p| p.0), low(|p| p.1), high(|p| p.0), high(|p| p.1)]
                    .iter()
                    .flat_map(|v| v.to_be_bytes())
                    .collect()
            };
            x_min = i16::from_be_bytes([b[0], b[1]]);
            out.extend(n.to_be_bytes());
            out.extend(b);
            ends.iter().for_each(|e| out.extend(e.to_be_bytes()));
            out.extend(len.to_be_bytes());
            out.extend(hints);
            let overlap = overlaps
                .get(i / 8)
                .is_some_and(|b| b & (128 >> (i % 8)) != 0);
            write_points(&p, overlap, &mut out);
        }
        out.resize(out.len().next_multiple_of(4), 0);
        if out.len() > MOST {
            return None;
        }
        places.push(out.len() as u32);
        left.push(x_min);
    }
    let mut loca = vec![];
    for p in places {
        if long {
            loca.extend(p.to_be_bytes());
        } else {
            loca.extend(u16::try_from(p / 2).ok()?.to_be_bytes());
        }
    }
    Some((out, loca, left))
}

/// How much a point moves: between one and four bytes, depending on its flag.
fn triplet(f: u8, r: &mut In) -> Option<(i16, i16)> {
    let f = f as i32;
    let sign = |bit: i32, v: i32| if bit & 1 != 0 { v } else { -v };
    let (x, y) = if f < 10 {
        (0, sign(f, ((f & 14) << 7) + r.u8()? as i32))
    } else if f < 20 {
        (sign(f, (((f - 10) & 14) << 7) + r.u8()? as i32), 0)
    } else if f < 84 {
        let (b0, b1) = (f - 20, r.u8()? as i32);
        (
            sign(f, 1 + (b0 & 0x30) + (b1 >> 4)),
            sign(f >> 1, 1 + ((b0 & 0x0c) << 2) + (b1 & 15)),
        )
    } else if f < 120 {
        let b0 = f - 84;
        (
            sign(f, 1 + ((b0 / 12) << 8) + r.u8()? as i32),
            sign(f >> 1, 1 + (((b0 % 12) >> 2) << 8) + r.u8()? as i32),
        )
    } else if f < 124 {
        let (a, b, c) = (r.u8()? as i32, r.u8()? as i32, r.u8()? as i32);
        (
            sign(f, (a << 4) + (b >> 4)),
            sign(f >> 1, ((b & 15) << 8) + c),
        )
    } else {
        (sign(f, r.u16()? as i32), sign(f >> 1, r.u16()? as i32))
    };
    Some((x as i16, y as i16))
}

fn write_points(p: &[(i16, i16, bool)], overlap: bool, out: &mut Vec<u8>) {
    let (mut xs, mut ys) = (vec![], vec![]);
    let (mut px, mut py) = (0i16, 0i16);
    for (i, (x, y, on)) in p.iter().enumerate() {
        let mut f = u8::from(*on);
        if overlap && i == 0 {
            f |= 64;
        }
        for (now, before, short, same, list) in [
            (*x, &mut px, 2u8, 16u8, &mut xs),
            (*y, &mut py, 4, 32, &mut ys),
        ] {
            let d = now.wrapping_sub(*before);
            *before = now;
            if d == 0 {
                f |= same;
            } else if d.unsigned_abs() < 256 {
                f |= short | if d > 0 { same } else { 0 };
                list.push(d.unsigned_abs() as u8);
            } else {
                list.extend(d.to_be_bytes());
            }
        }
        out.push(f);
    }
    out.extend(xs);
    out.extend(ys);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The size of the directory is written with 16 bits.
    #[test]
    fn too_many_tables() {
        let n = 5000u16;
        let mut b = [&b"wOFF\0\x01\0\0"[..], &[0; 4], &n.to_be_bytes(), &[0; 30]].concat();
        for i in 0..u32::from(n) {
            b.extend(i.to_be_bytes());
            b.extend([0; 16]);
        }
        assert!(unwrap_font(b).is_none());
    }
    /// The outlines after decompressing, that a file broken at random almost never reaches.
    #[test]
    fn outlines_that_make_no_sense() {
        let mut seed = 1u64;
        let mut dice = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let mut good = 0;
        for _ in 0..100_000 {
            let count = dice(4) as u16;
            let sizes: Vec<u32> = (0..7).map(|_| dice(40) as u32 + 8).collect();
            let mut b = [0u16, dice(2) as u16, count, dice(2) as u16]
                .iter()
                .flat_map(|v| v.to_be_bytes())
                .collect::<Vec<u8>>();
            sizes.iter().for_each(|s| b.extend(s.to_be_bytes()));
            // Mostly small numbers: they are read as counts.
            let small = dice(3) > 0;
            for _ in 0..sizes.iter().sum::<u32>() + 1 {
                b.push(dice(if small { 3 } else { 256 }) as u8);
            }
            if let Some((_, loca, left)) = glyphs(&b) {
                assert_eq!(left.len(), count.into());
                assert!(loca.len() >= (left.len() + 1) * 2);
                side_bearings(&b, dice(5) as usize, &left);
                good += usize::from(count > 0);
            }
        }
        assert!(good > 1000, "{good}");
    }
}
