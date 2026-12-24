//! Certificates that were cancelled before their time. Nobody is asked about them: it would tell which sites are visited.
//! There is a file with all of them, that Mozilla makes every twelve hours for Firefox from the lists that the
//! authorities publish (CRLite), and that comes in the package `liminal-browser-datos`. Here it is only read.
//!
//! Each piece is a «clubcard»: for each authority, some columns of bits. A certificate gives a row of 256 bits, by its
//! hash, and it is cancelled if the product with all the columns is zero. It only holds for those that were in the public
//! records when it was made, so the date of the certificate in them is looked at first.
use crate::{date, x509};
use ring::digest::{SHA256, digest};
use rustls::RootCertStore;
use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufReader, Read, Seek},
    os::unix::fs::FileExt,
    path::Path,
};

/// Of the file: then, how many pieces there are, each one with its length before, and the intermediate ones.
pub const MAGIC: &[u8; 8] = b"LBREV001";
/// Without new ones for this long, it is said.
const OLD: i64 = 45 * 86_400;
/// Nothing that is counted in the file has more than these: a broken one does not take the memory.
const MANY: u64 = 1 << 20;

type Hash = [u8; 32];

/// What there is of an authority in a piece.
struct Entry {
    approx: (u64, u64),
    rank: usize,
    exact: (u64, u64),
    inverted: bool,
    exceptions: Vec<Vec<u8>>,
}

/// A row of bits in the file: where it begins and how many words it has.
type Column = (u64, u64);

struct Card {
    /// The public records that it knows and between which times.
    covers: HashMap<Hash, (u64, u64)>,
    issuers: HashMap<Hash, Entry>,
    approx: Vec<Column>,
    exact: Column,
}

pub struct Revoked {
    file: File,
    cards: Vec<Card>,
    /// Hash of issuer and number, or of subject and key, of the intermediate ones.
    middle: Vec<Hash>,
    until: i64,
}

fn bad() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn word(r: &mut impl Read) -> io::Result<u64> {
    let mut b = [0; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}
fn count(r: &mut impl Read) -> io::Result<usize> {
    let n = word(r)?;
    if n > MANY {
        return Err(bad());
    }
    usize::try_from(n).map_err(|_| bad())
}
fn hash(r: &mut impl Read) -> io::Result<Hash> {
    let mut b = [0; 32];
    r.read_exact(&mut b)?;
    Ok(b)
}

fn sha(parts: &[&[u8]]) -> Hash {
    let mut out = [0; 32];
    out.copy_from_slice(digest(&SHA256, &parts.concat()).as_ref());
    out
}

fn column(r: &mut BufReader<&File>, end: u64) -> io::Result<Column> {
    let words = word(r)?;
    let at = r.stream_position()?;
    let bytes = words.checked_mul(8).ok_or_else(bad)?;
    if at.checked_add(bytes).is_none_or(|e| e > end) {
        return Err(bad());
    }
    r.seek_relative(i64::try_from(bytes).map_err(|_| bad())?)?;
    Ok((at, words))
}

impl Card {
    /// As the library of Mozilla writes it (version 3). The bits stay in the file.
    fn read(r: &mut BufReader<&File>, end: u64) -> io::Result<Self> {
        let mut version = [0; 2];
        r.read_exact(&mut version)?;
        if version != [3, 0] {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "la lista de certificados tiene un formato nuevo",
            ));
        }
        let mut covers = HashMap::new();
        for _ in 0..count(r)? {
            covers.insert(hash(r)?, (word(r)?, word(r)?));
        }
        let mut issuers = HashMap::new();
        for _ in 0..count(r)? {
            if word(r)? != 32 {
                return Err(bad());
            }
            let issuer = hash(r)?;
            let (approx_m, exact_m, rank) = (word(r)?, word(r)?, count(r)?);
            let (approx_at, exact_at) = (word(r)?, word(r)?);
            let mut inverted = [0];
            r.read_exact(&mut inverted)?;
            let mut exceptions = vec![];
            for _ in 0..count(r)? {
                let mut serial = vec![0; count(r)?.min(1 << 10)];
                r.read_exact(&mut serial)?;
                exceptions.push(serial);
            }
            let e = Entry {
                approx: (approx_m, approx_at),
                rank,
                exact: (exact_m, exact_at),
                inverted: inverted[0] != 0,
                exceptions,
            };
            issuers.insert(issuer, e);
        }
        let columns = count(r)?;
        let approx = (0..columns)
            .map(|_| column(r, end))
            .collect::<io::Result<Vec<_>>>()?;
        let exact = column(r, end)?;
        if r.stream_position()? != end || issuers.values().any(|e| e.rank > approx.len()) {
            return Err(bad());
        }
        Ok(Self {
            covers,
            issuers,
            approx,
            exact,
        })
    }

    /// `None`: it knows nothing of that certificate.
    fn has(&self, file: &File, c: &Asked) -> io::Result<Option<bool>> {
        let covered = |(log, time): &(Hash, u64)| {
            let c = self.covers.get(log);
            c.is_some_and(|(from, to)| (from..=to).contains(&time))
        };
        let Some(e) = self.issuers.get(&c.issuer) else {
            return Ok(None);
        };
        if !c.logged.iter().any(covered) {
            return Ok(None);
        }
        Ok(Some(e.inverted ^ self.inside(file, e, c)?))
    }

    fn inside(&self, file: &File, e: &Entry, c: &Asked) -> io::Result<bool> {
        if e.approx.0 == 0 {
            return Ok(false);
        }
        for column in &self.approx[..e.rank] {
            if odd(file, *column, e.approx, &c.row)? {
                return Ok(false);
            }
        }
        Ok(!odd(file, self.exact, e.exact, &c.row)? && !e.exceptions.contains(&c.serial))
    }
}

/// The product, in bits, of a row and the part of a column that belongs to an authority.
fn odd(file: &File, column: Column, (m, offset): (u64, u64), row: &[u64; 4]) -> io::Result<bool> {
    // The lowest bit is always one, so the row begins exactly here.
    let start = offset.checked_add(row[3] % m.max(1)).ok_or_else(bad)?;
    let (limb, shift) = (start / 64, start % 64);
    let mut words = [0; 40];
    let there = column.1.saturating_sub(limb).min(5) as usize;
    file.read_exact_at(&mut words[..there * 8], column.0 + limb.saturating_mul(8))?;
    let words: Vec<u64> = (words
        .as_chunks::<8>()
        .0
        .iter()
        .map(|w| u64::from_le_bytes(*w)))
    .collect();
    let mut all = 0;
    // The place comes from the whole last word, but the first one has its lowest bit changed.
    let row = [row[0] | 1, row[1], row[2], row[3]];
    for i in 0..4 {
        let high = if shift == 0 {
            0
        } else {
            words[i + 1] << (64 - shift)
        };
        all ^= (words[i] >> shift | high) & row[i];
    }
    Ok(all.count_ones() % 2 == 1)
}

/// What is looked for of a certificate.
struct Asked {
    issuer: Hash,
    serial: Vec<u8>,
    row: [u64; 4],
    logged: Vec<(Hash, u64)>,
}

impl Asked {
    fn new(issuer: Hash, serial: &[u8], logged: Vec<(Hash, u64)>) -> Self {
        let h = sha(&[&issuer, serial]);
        let mut row = [0; 4];
        for (r, b) in row.iter_mut().zip(h.as_chunks::<8>().0) {
            *r = u64::from_le_bytes(*b);
        }
        Self {
            issuer,
            serial: serial.to_vec(),
            row,
            logged,
        }
    }
}

/// How the intermediate ones are kept: by who signs and their number.
pub fn by_number(issuer: &[u8], serial: &[u8]) -> Hash {
    sha(&[b"n", &sha(&[issuer]), serial])
}
/// Or by their name and the hash of their key.
pub fn by_key(subject: &[u8], key: &[u8]) -> Hash {
    sha(&[b"k", &sha(&[subject]), key])
}

impl Revoked {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let (cards, middle) = {
            let mut r = BufReader::with_capacity(1 << 16, &file);
            let mut magic = [0; 8];
            r.read_exact(&mut magic)?;
            if &magic != MAGIC {
                return Err(bad());
            }
            let mut cards = vec![];
            for _ in 0..count(&mut r)? {
                let end = word(&mut r)?;
                let end = end.checked_add(r.stream_position()?).ok_or_else(bad)?;
                cards.push(Card::read(&mut r, end)?);
            }
            let mut middle = vec![];
            for _ in 0..count(&mut r)? {
                middle.push(hash(&mut r)?);
            }
            (cards, middle)
        };
        let last = |c: &Card| c.covers.values().map(|v| v.1).max();
        let until = cards.iter().filter_map(last).max().ok_or_else(bad)?;
        Ok(Self {
            file,
            cards,
            middle,
            until: (until / 1000) as i64,
        })
    }

    /// Up to when it knows, in seconds, and whether that is too long ago.
    pub fn until(&self) -> (i64, bool) {
        (self.until, self.until + OLD < date::now())
    }

    /// Whether the certificate, or one of those between it and its root, was cancelled. The chain is already good.
    pub fn has(&self, chain: &[&[u8]], roots: &RootCertStore) -> bool {
        let read: Vec<x509::Parts> = chain.iter().filter_map(|c| x509::parts(c)).collect();
        let Some(mut now) = read.first() else {
            return false;
        };
        if self.leaf(now, &read, roots) {
            return true;
        }
        // Not all that a server sends is used: only up to the first one that a root signs.
        for _ in 0..read.len() {
            if roots
                .roots
                .iter()
                .any(|r| x509::same_name(now.issuer, &r.subject))
            {
                return false;
            }
            let above: Vec<&x509::Parts> = (read[1..].iter())
                .filter(|p| p.subject == now.issuer)
                .collect();
            let gone = |p: &&x509::Parts| {
                let key = sha(&[p.key]);
                self.middle.contains(&by_number(p.issuer, p.serial))
                    || self.middle.contains(&by_key(p.subject, &key))
            };
            let Some(next) = above.iter().find(|p| !gone(p)) else {
                return !above.is_empty();
            };
            now = next;
        }
        false
    }

    fn leaf(&self, leaf: &x509::Parts, read: &[x509::Parts], roots: &RootCertStore) -> bool {
        let sent = read[1..].iter().filter(|p| p.subject == leaf.issuer);
        let mut keys: Vec<Hash> = sent.map(|p| sha(&[p.key])).collect();
        for r in &roots.roots {
            if x509::same_name(leaf.issuer, &r.subject) {
                keys.push(sha(&[&x509::sequence(&r.subject_public_key_info)]));
            }
        }
        keys.dedup();
        keys.iter()
            .any(|k| self.asks(*k, leaf.serial, &leaf.logged))
    }

    #[doc(hidden)]
    pub fn asks(&self, issuer: Hash, serial: &[u8], logged: &[(Hash, u64)]) -> bool {
        let a = Asked::new(issuer, serial, logged.to_vec());
        let gone = |c: &Card| matches!(c.has(&self.file, &a), Ok(Some(true)));
        self.cards.iter().any(gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: Hash = [7; 32];
    const ISSUER: Hash = [9; 32];

    #[test]
    fn a_chain() {
        use rcgen::{
            BasicConstraints, CertificateParams, CustomExtension, DnType, IsCa, Issuer, KeyPair,
        };
        let ca = |name: &str| {
            let mut p = CertificateParams::new(vec![]).unwrap();
            p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            p.distinguished_name.push(DnType::OrganizationName, name);
            (p, KeyPair::generate().unwrap())
        };
        let (p, key) = ca("Raíz");
        let mut roots = RootCertStore::empty();
        roots
            .add(p.self_signed(&key).unwrap().der().clone())
            .unwrap();
        let root = Issuer::new(p, key);
        let (p, key) = ca("Intermedia");
        let middle = p.signed_by(&key, &root).unwrap();
        let signer = Issuer::new(p, key);
        // One record, of the version 1, seen by `LOG` at 1500.
        let one = [&[0u8][..], &LOG, &1500u64.to_be_bytes(), &[0; 6]].concat();
        let list = [&[4, 51, 0, 49, 0, 47][..], &one].concat();
        let leaf = |by: &Issuer<'_, KeyPair>| {
            let mut p = CertificateParams::new(vec!["uno.example".into()]).unwrap();
            p.serial_number = Some(vec![5, 6, 7].into());
            let id = [1, 3, 6, 1, 4, 1, 11129, 2, 4, 2];
            let e = CustomExtension::from_oid_content(&id, list.clone());
            p.custom_extensions.push(e);
            p.signed_by(&KeyPair::generate().unwrap(), by).unwrap()
        };
        let (under, direct) = (leaf(&signer), leaf(&root));
        assert_eq!(x509::parts(under.der()).unwrap().logged, [(LOG, 1500)]);
        let m = x509::parts(middle.der()).unwrap();
        let open = |name: &str, middle: &[Hash]| {
            let path = file(name, &[card(&[b"x"], &[b"y"], false, b"")]);
            let mut all = std::fs::read(&path).unwrap();
            all.truncate(all.len() - 8);
            all.extend((middle.len() as u64).to_le_bytes());
            all.extend(middle.concat());
            std::fs::write(&path, all).unwrap();
            Revoked::open(&path).unwrap()
        };
        let chain: [&[u8]; 2] = [under.der(), middle.der()];
        assert!(!open("tres", &[]).has(&chain, &roots));
        let by_key = by_key(m.subject, &sha(&[m.key]));
        for gone in [by_number(m.issuer, m.serial), by_key] {
            let r = open("tres", &[gone]);
            assert!(r.has(&chain, &roots));
            // It is sent, but it is not used.
            assert!(!r.has(&[direct.der(), middle.der()], &roots));
        }
        // Signed by one that is sent and by a root, that has to be looked for among those of the system.
        let root = sha(&[&x509::sequence(&roots.roots[0].subject_public_key_info)]);
        for (issuer, chain) in [
            (sha(&[m.key]), &chain[..]),
            (root, &[direct.der().as_ref()][..]),
        ] {
            let bad: &[u8] = &[5, 6, 7];
            let one = |gone: &[u8], good: &[u8]| {
                let path = file("cuatro", &[card_of(issuer, &[gone], &[good], false, b"")]);
                Revoked::open(&path).unwrap().has(chain, &roots)
            };
            assert!(one(bad, b"bueno") && !one(b"otro", bad));
        }
    }

    /// One with a column for each thing, that says that `gone` was cancelled and `good` was not.
    fn card(gone: &[&[u8]], good: &[&[u8]], inverted: bool, exception: &[u8]) -> Vec<u8> {
        card_of(ISSUER, gone, good, inverted, exception)
    }

    fn card_of(
        issuer: Hash,
        gone: &[&[u8]],
        good: &[&[u8]],
        inverted: bool,
        exception: &[u8],
    ) -> Vec<u8> {
        let row = |s: &&[u8]| Asked::new(issuer, s, vec![]).row;
        // Instead of solving the equations, it is tried until it comes out.
        let words = (0u64..1 << 20)
            .map(|n| -> Vec<u64> {
                let h = sha(&[&n.to_le_bytes()]);
                h.as_chunks::<8>()
                    .0
                    .iter()
                    .map(|b| u64::from_le_bytes(*b))
                    .chain([n])
                    .collect()
            })
            .find(|w| {
                let is = |r: [u64; 4]| product(w, (64, 3), r);
                gone.iter().map(row).all(|r| !is(r)) && good.iter().map(row).all(is)
            })
            .unwrap();
        let mut out = vec![3, 0];
        let n = |v: &[u64], out: &mut Vec<u8>| v.iter().for_each(|x| out.extend(x.to_le_bytes()));
        n(&[1], &mut out);
        out.extend(LOG);
        n(&[1000, 2000, 1, 32], &mut out);
        out.extend(issuer);
        n(&[64, 64, 0, 3, 3], &mut out);
        out.push(u8::from(inverted));
        n(&[1, exception.len() as u64], &mut out);
        out.extend(exception);
        n(&[0, words.len() as u64], &mut out);
        n(&words, &mut out);
        out
    }

    /// Bit by bit, to check the other.
    fn product(words: &[u64], (m, offset): (u64, u64), row: [u64; 4]) -> bool {
        let at = (offset + row[3] % m) as usize;
        let row = [row[0] | 1, row[1], row[2], row[3]];
        let bit = |w: &[u64], i: usize| w.get(i / 64).is_some_and(|x| x >> (i % 64) & 1 == 1);
        (0..256)
            .filter(|i| bit(&row, *i) && bit(words, at + i))
            .count()
            % 2
            == 1
    }

    fn file(name: &str, cards: &[Vec<u8>]) -> std::path::PathBuf {
        let mut all = MAGIC.to_vec();
        all.extend((cards.len() as u64).to_le_bytes());
        for c in cards {
            all.extend((c.len() as u64).to_le_bytes());
            all.extend(c);
        }
        all.extend(0u64.to_le_bytes());
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp/revocados");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, all).unwrap();
        path
    }

    #[test]
    fn who_was_cancelled() {
        let path = file(
            "uno",
            &[
                card(&[b"malo", b"salvado"], &[b"bueno"], false, b"salvado"),
                card(&[b"otro"], &[b"malo", b"bueno", b"salvado"], false, b""),
            ],
        );
        let r = Revoked::open(&path).unwrap();
        assert_eq!(r.until().0, 2);
        let asks = |serial: &[u8], time| r.asks(ISSUER, serial, &[([1; 32], 1500), (LOG, time)]);
        assert!(asks(b"malo", 1500) && asks(b"otro", 2000));
        assert!(!asks(b"bueno", 1500) && !asks(b"salvado", 1500));
        // Newer than the list, or of someone that it does not know: nothing can be said.
        assert!(!asks(b"malo", 2001));
        assert!(!r.asks([8; 32], b"malo", &[(LOG, 1500)]));
        let path = file("dos", &[card(&[b"bueno"], &[b"malo"], true, b"")]);
        let r = Revoked::open(&path).unwrap();
        assert!(r.asks(ISSUER, b"malo", &[(LOG, 1500)]));
        assert!(!r.asks(ISSUER, b"bueno", &[(LOG, 1500)]));
    }

    #[test]
    fn a_broken_file_is_not_read() {
        let whole = card(&[b"malo"], &[b"bueno"], false, b"");
        let path = file("roto", std::slice::from_ref(&whole));
        let all = std::fs::read(&path).unwrap();
        for n in 0..all.len() {
            std::fs::write(&path, &all[..n]).unwrap();
            assert!(Revoked::open(&path).is_err(), "{n}");
        }
        // Whatever each byte says, neither does it fall nor take the memory.
        for n in 8..all.len() {
            let mut b = all.clone();
            b[n] ^= 0xff;
            std::fs::write(&path, &b).unwrap();
            if let Ok(r) = Revoked::open(&path) {
                r.asks(ISSUER, b"malo", &[(LOG, 1500)]);
            }
        }
    }
}
