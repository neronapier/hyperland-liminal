//! What is needed of IPP, the language of CUPS, to read its state: with its programs the answers come translated
//! and cut to a width.
use super::*;
use std::{
    collections::HashMap,
    io::{Read, Write},
    os::unix::net::UnixStream,
    time::Duration,
};

const SOCKET: &str = "/run/cups/cups.sock";
pub const GET_JOBS: u16 = 0x000A;
pub const GET_DEFAULT: u16 = 0x4001;
pub const GET_PRINTERS: u16 = 0x4002;

/// A printer or a job: each attribute with its values. Numbers and yes/no travel as text.
pub type Attributes = HashMap<String, Vec<String>>;

pub fn first<'a>(a: &'a Attributes, name: &str) -> &'a str {
    a.get(name).and_then(|v| v.first()).map_or("", String::as_str)
}

pub fn all<'a>(a: &'a Attributes, name: &str) -> &'a [String] {
    a.get(name).map_or(&[], Vec::as_slice)
}

/// Asks CUPS and returns the groups of its answer that are not about the operation itself.
pub fn ask(operation: u16, wanted: &[&str]) -> Res<Vec<Attributes>> {
    let error = |_| "el servicio de impresión no responde".to_owned();
    let mut s = UnixStream::connect(SOCKET).map_err(|_| "el servicio de impresión no está en marcha".to_owned())?;
    for set in [UnixStream::set_read_timeout, UnixStream::set_write_timeout] {
        set(&s, Some(Duration::from_secs(10))).map_err(error)?;
    }
    let body = request(operation, wanted);
    let head =
        format!("POST / HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/ipp\r\nContent-Length: {}\r\n\r\n", body.len());
    s.write_all(head.as_bytes()).and_then(|()| s.write_all(&body)).map_err(error)?;
    let mut answer = vec![];
    s.take(8 << 20).read_to_end(&mut answer).map_err(error)?;
    let start = answer.windows(4).position(|w| w == b"\r\n\r\n").ok_or("respuesta inesperada del servicio de impresión")?;
    read(&answer[start + 4..]).ok_or_else(|| "respuesta inesperada del servicio de impresión".into())
}

fn request(operation: u16, wanted: &[&str]) -> Vec<u8> {
    let mut b = vec![2, 0];
    b.extend(operation.to_be_bytes());
    b.extend([0, 0, 0, 1, 1]); // Number of the request, and the group of the operation
    let mut add = |tag: u8, name: &str, value: &str| {
        b.push(tag);
        for text in [name, value] {
            b.extend((text.len() as u16).to_be_bytes());
            b.extend(text.as_bytes());
        }
    };
    add(0x47, "attributes-charset", "utf-8");
    add(0x48, "attributes-natural-language", "en");
    if operation == GET_JOBS {
        add(0x45, "printer-uri", "ipp://localhost/");
        // CUPS only tells the name of a document to its owner.
        add(0x42, "requesting-user-name", &std::env::var("USER").unwrap_or_default());
        add(0x44, "which-jobs", "not-completed");
    }
    for (i, w) in wanted.iter().enumerate() {
        add(0x44, if i == 0 { "requested-attributes" } else { "" }, w);
    }
    b.push(3);
    b
}

fn read(b: &[u8]) -> Option<Vec<Attributes>> {
    let mut at = 8;
    let mut groups: Vec<Attributes> = vec![];
    let (mut operation, mut last) = (true, String::new());
    loop {
        let tag = *b.get(at)?;
        at += 1;
        if tag == 3 {
            return Some(groups);
        }
        if tag < 0x10 {
            operation = tag == 1;
            if !operation {
                groups.push(Attributes::new());
            }
            continue;
        }
        let mut next = || {
            let n = u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?]) as usize;
            let part = b.get(at + 2..at + 2 + n)?;
            at += 2 + n;
            Some(part)
        };
        let (name, value) = (next()?, next()?);
        if !name.is_empty() {
            last = String::from_utf8_lossy(name).into_owned();
        }
        if operation {
            continue;
        }
        let text = match (tag, value) {
            (0x21 | 0x23, [a, b, c, d]) => i32::from_be_bytes([*a, *b, *c, *d]).to_string(),
            (0x22, [v]) => (*v != 0).to_string(),
            // Unknown, without value and the like
            (0x10..=0x1f, _) => continue,
            _ => String::from_utf8_lossy(value).into_owned(),
        };
        groups.last_mut()?.entry(last.clone()).or_default().push(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_answer() {
        let mut b = vec![2, 0, 0, 0, 0, 0, 0, 1, 1];
        let add = |b: &mut Vec<u8>, tag: u8, name: &str, value: &[u8]| {
            b.push(tag);
            b.extend((name.len() as u16).to_be_bytes());
            b.extend(name.as_bytes());
            b.extend((value.len() as u16).to_be_bytes());
            b.extend(value);
        };
        add(&mut b, 0x47, "attributes-charset", b"utf-8");
        b.push(4);
        add(&mut b, 0x42, "printer-name", "Salón".as_bytes());
        add(&mut b, 0x21, "marker-levels", &[0, 0, 0, 80]);
        add(&mut b, 0x21, "", &[0xff, 0xff, 0xff, 0xff]);
        add(&mut b, 0x22, "printer-is-accepting-jobs", &[1]);
        b.push(4);
        add(&mut b, 0x13, "printer-name", &[]);
        b.push(3);
        let all_groups = read(&b).unwrap();
        assert_eq!(all_groups.len(), 2);
        assert_eq!(
            (first(&all_groups[0], "printer-name"), all(&all_groups[0], "marker-levels")),
            ("Salón", &["80".into(), "-1".into()][..])
        );
        assert_eq!((first(&all_groups[0], "printer-is-accepting-jobs"), first(&all_groups[1], "printer-name")), ("true", ""));
        assert!(read(&b[..b.len() - 5]).is_none() && read(&[]).is_none());
        assert!(read(&request(GET_JOBS, &["job-id", "job-name"])).unwrap().is_empty());
    }
}
