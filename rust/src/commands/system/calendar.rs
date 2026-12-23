//! Local calendar: one iCalendar file (RFC 5545) that other programs can read. What this program
//! does not understand of an event is kept as it was.
use super::alarm;
use crate::{
    cli::{Args, Command, flag, opt},
    util::*,
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "system calendar",
        args: "<desde> <hasta>",
        about: "Eventos entre dos días, ambos incluidos, en JSON",
        run: |a| {
            let (from, to) = (Wall::parse(&a.rest[0])?.day(), Wall::parse(&a.rest[1])?.day());
            if to - from > 800 {
                return Err("como mucho, dos años a la vez".into());
            }
            answer(&list(&load()?, from, to))
        },
        ..Command::BASE
    },
    Command {
        name: "system calendar save",
        args: "<título>",
        about: "Crea un evento, o cambia el que se indique con --uid",
        options: &[
            opt(&["--uid"], "<uid>", "evento que se cambia"),
            opt(&["--start"], "<fecha>", "2026-12-24T15:30, o 2026-12-24 si dura todo el día"),
            opt(&["--end"], "<fecha>", "final; si dura todo el día, el último día"),
            opt(&["--repeat"], "<cada>", "none, daily, weekly, monthly o yearly"),
            opt(&["--reminder"], "<minutos>", "avisa antes; vacío, no avisa"),
            opt(&["--place"], "<texto>", "lugar"),
            opt(&["--notes"], "<texto>", "notas"),
        ],
        run: save,
        ..Command::BASE
    },
    Command {
        name: "system calendar remove",
        args: "<uid>",
        about: "Borra un evento",
        options: &[opt(&["--only"], "<fecha>", "solo la repetición de ese día")],
        run: remove,
        ..Command::BASE
    },
    Command {
        name: "system calendar import",
        args: "<archivo>",
        about: "Añade los eventos de un archivo .ics",
        run: import,
        ..Command::BASE
    },
    Command {
        name: "system calendar export",
        args: "<archivo>",
        about: "Copia el calendario a un archivo .ics",
        options: &[flag(&["--force"], "sustituye el archivo si existe")],
        run: |a| {
            let to = expand(&a.rest[0]);
            if to.exists() && !a.flag("--force") {
                return Err(format!("ya existe {}", to.display()));
            }
            write(&to, print(&load()?))?;
            Ok(0)
        },
        ..Command::BASE
    },
];

fn file() -> PathBuf {
    data().join("liminal/calendar.ics")
}

/// One property as it is written: `DTSTART;VALUE=DATE:20261224`.
#[derive(Clone, PartialEq, Debug)]
struct Line {
    name: String,
    params: String,
    value: String,
}

/// The lines of a VEVENT, with those of the blocks inside (reminders).
type Event = Vec<Line>;

fn load() -> Res<Vec<Event>> {
    let f = file();
    match fs::read_to_string(&f) {
        Ok(t) => Ok(parse(&t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(fail(&f, e)),
    }
}

fn parse(text: &str) -> Vec<Event> {
    // A long line continues in the next one, which starts with a space.
    let text = text.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let (mut all, mut event): (Vec<Event>, Option<Event>) = (vec![], None);
    for l in text.lines() {
        let Some(line) = Line::parse(l) else { continue };
        match (&mut event, line.name.as_str(), line.value.to_ascii_uppercase().as_str()) {
            (None, "BEGIN", "VEVENT") => event = Some(vec![]),
            (Some(_), "END", "VEVENT") => all.extend(event.take()),
            (Some(e), _, _) => e.push(line),
            _ => {}
        }
    }
    all.retain(|e| Times::of(e).is_some());
    all
}

fn print(all: &[Event]) -> String {
    let mut out = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Liminal OS//Umbra//ES\r\n");
    for e in all {
        out += "BEGIN:VEVENT\r\n";
        for l in e {
            // Up to 75 bytes in a line, without cutting a character.
            let (mut text, mut used) = (String::new(), 0);
            for c in format!("{}{}:{}", l.name, l.params, l.value).chars() {
                if used + c.len_utf8() > 74 {
                    text += "\r\n ";
                    used = 1;
                }
                text.push(c);
                used += c.len_utf8();
            }
            out += &text;
            out += "\r\n";
        }
        out += "END:VEVENT\r\n";
    }
    out + "END:VCALENDAR\r\n"
}

impl Line {
    fn new(name: &str, params: &str, value: impl Into<String>) -> Self {
        Self { name: name.into(), params: params.into(), value: value.into() }
    }

    fn parse(l: &str) -> Option<Self> {
        let mut quoted = false;
        let colon = l.char_indices().find(|(_, c)| {
            quoted ^= *c == '"';
            *c == ':' && !quoted
        });
        let (head, value) = (&l[..colon?.0], &l[colon?.0 + 1..]);
        let (name, params) = head.split_at(head.find(';').unwrap_or(head.len()));
        Some(Self::new(&name.trim().to_ascii_uppercase(), params, value))
    }

    fn param(&self, name: &str) -> Option<&str> {
        self.params
            .split(';')
            .filter_map(|p| p.split_once('='))
            .find(|p| p.0.eq_ignore_ascii_case(name))
            .map(|p| p.1.trim_matches('"'))
    }

    /// The date here, and whether it has no time.
    fn when(&self) -> Option<(Wall, bool)> {
        let v = self.value.trim();
        let digits = v.trim_end_matches('Z').replace('T', "");
        if !digits.is_ascii() || !digits.bytes().all(|b| b.is_ascii_digit()) || ![8, 12, 14].contains(&digits.len()) {
            return None;
        }
        let day = format!("{}-{}-{}", &digits[..4], &digits[4..6], &digits[6..8]);
        if digits.len() == 8 {
            return Some((Wall::parse(&day).ok()?, true));
        }
        let wall = Wall::parse(&format!("{day}T{}:{}", &digits[8..10], &digits[10..12])).ok()?;
        if v.ends_with('Z') {
            return Some((Wall::at(wall.0 * 60), false));
        }
        // Another zone: through the moment it names there.
        let zone = self.param("TZID").and_then(|z| super::time::moment_in(z, wall));
        Some((zone.map_or(wall, Wall::at), false))
    }
}

fn line<'a>(e: &'a Event, name: &str) -> Option<&'a Line> {
    // The ones of a reminder are not of the event.
    let mut depth = 0;
    e.iter().find(|l| {
        match l.name.as_str() {
            "BEGIN" => depth += 1,
            "END" => depth -= 1,
            _ => return depth == 0 && l.name == name,
        }
        false
    })
}

fn text(e: &Event, name: &str) -> String {
    let raw = line(e, name).map(|l| l.value.as_str()).unwrap_or_default();
    let mut out = String::new();
    let mut it = raw.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(c) => out.push(c),
                None => {}
            },
            c => out.push(c),
        }
    }
    out
}

fn escaped(t: &str) -> String {
    let t = t.trim().replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,");
    t.replace("\r\n", "\\n").replace(['\n', '\r'], "\\n")
}

struct Times {
    start: Wall,
    /// Minutes; of whole days if it has no time.
    length: i64,
    whole: bool,
}

impl Times {
    fn of(e: &Event) -> Option<Self> {
        let (start, whole) = line(e, "DTSTART")?.when()?;
        let end = line(e, "DTEND").and_then(Line::when).map(|w| w.0.0 - start.0);
        let length = end.or_else(|| minutes(&line(e, "DURATION")?.value)).unwrap_or(if whole { 1440 } else { 0 });
        Some(Self { start, length: length.max(if whole { 1440 } else { 0 }), whole })
    }
}

/// Minutes of a duration such as `-PT15M` or `P1DT2H`.
fn minutes(text: &str) -> Option<i64> {
    let (sign, t) = match text.trim().strip_prefix('-') {
        Some(t) => (-1, t),
        None => (1, text.trim().trim_start_matches('+')),
    };
    let (mut total, mut n) = (0, 0);
    for c in t.strip_prefix('P')?.chars() {
        let unit = match c {
            '0'..='9' => {
                n = (n * 10 + i64::from(c as u8 - b'0')).min(10_000_000);
                continue;
            }
            'T' => continue,
            'W' => 10_080,
            'D' => 1440,
            'H' => 60,
            'M' => 1,
            'S' => 0,
            _ => return None,
        };
        total += n * unit;
        n = 0;
    }
    Some(sign * total)
}

struct Rule {
    kind: String,
    every: i64,
    count: Option<i64>,
    until: Option<Wall>,
    /// Days of the week of a weekly event.
    days: Vec<i64>,
    /// Those of a monthly one, as «the second Tuesday» (2, 2) or «the last Friday» (-1, 5); 0, all of them.
    places: Vec<(i64, i64)>,
}

impl Rule {
    fn of(e: &Event) -> Option<Self> {
        let value = line(e, "RRULE")?.value.to_ascii_uppercase();
        let part = |n: &str| value.split(';').filter_map(|p| p.split_once('=')).find(|p| p.0 == n).map(|p| p.1.to_owned());
        let names = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
        let mut days: Vec<i64> = part("BYDAY")
            .iter()
            .flat_map(|d| d.split(','))
            .filter_map(|d| names.iter().position(|n| *n == d))
            .map(|i| i as i64 + 1)
            .collect();
        days.sort_unstable();
        let place = |d: &str| {
            let (n, name) = d.split_at_checked(d.len().checked_sub(2)?)?;
            let day = names.iter().position(|x| *x == name)? as i64 + 1;
            let nth = if n.is_empty() { part("BYSETPOS").map_or(Some(0), |p| p.parse().ok()) } else { n.parse().ok() };
            Some((nth?, day))
        };
        let places = part("BYDAY").iter().flat_map(|d| d.split(',')).filter_map(place).collect();
        let until = part("UNTIL").and_then(|u| Line::new("UNTIL", "", u).when());
        Some(Self {
            kind: part("FREQ")?,
            every: part("INTERVAL").and_then(|i| i.parse().ok()).unwrap_or(1).max(1),
            count: part("COUNT").and_then(|c| c.parse().ok()),
            until: until.map(|(w, whole)| if whole { Wall::new(w.day(), 1439) } else { w }),
            days,
            places,
        })
    }
}

/// The days of a month that a monthly rule names by their place in it.
fn placed(places: &[(i64, i64)], y: i64, m: i64) -> Vec<i64> {
    let (first, length) = (days(y, m, 1), month_days(y, m));
    let mut out: Vec<i64> = places
        .iter()
        .flat_map(|(nth, day)| {
            let all: Vec<i64> = (first..first + length).filter(|d| weekday(*d) == *day).collect();
            match *nth {
                0 => all,
                n if n > 0 => all.get(n as usize - 1).copied().into_iter().collect(),
                n => all.iter().rev().nth(n.unsigned_abs() as usize - 1).copied().into_iter().collect(),
            }
        })
        .collect();
    out.sort_unstable();
    out
}

/// Starts of an event that touch the days asked for.
fn occurrences(e: &Event, from: i64, to: i64) -> Vec<Wall> {
    let Some(t) = Times::of(e) else { return vec![] };
    let (first, last) = (Wall::new(from, 0), Wall::new(to, 1439));
    let touches = |s: Wall| s <= last && (s.0 + t.length > first.0 || s >= first);
    let removed: Vec<Wall> = e
        .iter()
        .filter(|l| l.name == "EXDATE")
        .flat_map(|l| l.value.split(',').filter_map(|v| Line { value: v.into(), ..l.clone() }.when()).map(|w| w.0))
        .collect();
    let Some(rule) = Rule::of(e) else {
        return if touches(t.start) && !removed.contains(&t.start) { vec![t.start] } else { vec![] };
    };
    let (y, m, d) = civil(t.start.day());
    let monday = t.start.day() - weekday(t.start.day()) + 1;
    let week = if rule.days.is_empty() { vec![weekday(t.start.day())] } else { rule.days.clone() };
    let (mut out, mut count) = (vec![], 0);
    // With a limit of turns: a rule with an odd date must not loop forever.
    for i in (0..20_000).map(|i| i * rule.every) {
        let days: Vec<i64> = match rule.kind.as_str() {
            "DAILY" => vec![t.start.day() + i],
            "WEEKLY" => week.iter().map(|w| monday + i * 7 + w - 1).collect(),
            "MONTHLY" => {
                let (yy, mm) = (y + (m - 1 + i).div_euclid(12), (m - 1 + i).rem_euclid(12) + 1);
                // A month without that day is skipped, as the standard says.
                if !rule.places.is_empty() {
                    placed(&rule.places, yy, mm)
                } else if d <= month_days(yy, mm) {
                    vec![days(yy, mm, d)]
                } else {
                    vec![]
                }
            }
            "YEARLY" if d <= month_days(y + i, m) => vec![days(y + i, m, d)],
            "YEARLY" => vec![],
            _ => vec![t.start.day()],
        };
        for s in days.into_iter().map(|d| Wall::new(d, t.start.minute())).filter(|s| *s >= t.start) {
            count += 1;
            if s > last || rule.until.is_some_and(|u| s > u) || rule.count.is_some_and(|c| count > c) {
                return out;
            }
            if touches(s) && !removed.contains(&s) {
                out.push(s);
            }
        }
        if !["DAILY", "WEEKLY", "MONTHLY", "YEARLY"].contains(&rule.kind.as_str()) {
            break;
        }
    }
    out
}

/// Minutes before the start of its first reminder.
fn reminder(e: &Event) -> Option<i64> {
    let alarm = e.iter().position(|l| l.name == "BEGIN" && l.value.eq_ignore_ascii_case("VALARM"))?;
    let trigger = e[alarm..].iter().find(|l| l.name == "TRIGGER")?;
    minutes(&trigger.value).map(|m| -m)
}

fn list(all: &[Event], from: i64, to: i64) -> Value {
    let mut out = vec![];
    for e in all {
        let Some(t) = Times::of(e) else { continue };
        let repeat = Rule::of(e).map_or("none".into(), |r| r.kind.to_lowercase());
        for s in occurrences(e, from, to) {
            let end = Wall(s.0 + t.length);
            // The end of a whole day is the next one: here, the last day it takes.
            let shown = if t.whole { Wall(end.0 - 1440).date() } else { end.to_string() };
            out.push(json!({
                "uid": text(e, "UID"),
                "title": text(e, "SUMMARY"),
                "start": if t.whole { s.date() } else { s.to_string() },
                "end": shown,
                "firstDay": s.date(),
                "lastDay": Wall(end.0 - i64::from(end > s)).date(),
                "origin": if t.whole { t.start.date() } else { t.start.to_string() },
                "wholeDay": t.whole,
                "repeat": repeat,
                "reminder": reminder(e),
                "place": text(e, "LOCATION"),
                "notes": text(e, "DESCRIPTION"),
            }));
        }
    }
    // Those of the whole day go first: a date is shorter than a date with its time.
    out.sort_by_key(|e| format!("{} {}", e["start"].as_str().unwrap_or_default(), e["title"].as_str().unwrap_or_default()));
    Value::Array(out)
}

pub struct Reminder {
    pub at: i64,
    pub title: String,
    pub when: String,
}

/// Reminders after a moment and up to another.
pub fn reminders(after: i64, until: i64) -> Vec<Reminder> {
    let Ok(all) = load() else { return vec![] };
    let mut out = vec![];
    for e in &all {
        let (Some(t), Some(before)) = (Times::of(e), reminder(e)) else { continue };
        let days = |at: i64| Wall::at(at + before * 60).day();
        for s in occurrences(e, days(after) - 1, days(until) + 1) {
            // Whole days are announced from nine in the morning.
            let base = if t.whole { Wall::new(s.day(), 9 * 60) } else { s };
            let at = base.epoch() - before * 60;
            if s.day() < days(after) - 1 || at <= after || at > until {
                continue;
            }
            let (day, hour) = (s.weekday_name(), s.to_string()[11..].to_owned());
            let when = match t.whole {
                true => day,
                false if s.day() == Wall::now().day() => hour,
                false => format!("{day}, {hour}"),
            };
            let place = text(e, "LOCATION");
            let when = if place.is_empty() { when } else { format!("{when} · {place}") };
            out.push(Reminder { at, title: text(e, "SUMMARY"), when });
        }
    }
    out
}

fn store(all: &[Event]) -> Res<i32> {
    write(&file(), print(all))?;
    alarm::schedule()?;
    Ok(0)
}

fn save(a: Args) -> Res<i32> {
    let title = a.rest[0].trim();
    let start = a.value("--start").ok_or("falta el comienzo: --start")?;
    let whole = !start.contains(['T', ' ']);
    let start = Wall::parse(start)?;
    let end = a.value("--end").filter(|e| !e.is_empty()).map(Wall::parse).transpose()?.unwrap_or(start);
    if end < start {
        return Err("el final es anterior al comienzo".into());
    }
    let stamp = |w: Wall| w.to_string().replace(['-', ':'], "") + "00";
    let date = |name: &str, w: Wall| match whole {
        true => Line::new(name, ";VALUE=DATE", w.date().replace('-', "")),
        false => Line::new(name, "", stamp(w)),
    };
    let rule = match a.value("--repeat").unwrap_or("none") {
        "none" => None,
        r @ ("daily" | "weekly" | "monthly" | "yearly") => Some(r.to_uppercase()),
        r => return Err(format!("repetición no válida: {r}")),
    };
    let before = a.value("--reminder").filter(|r| !r.is_empty());
    let before = before.map(|r| r.parse::<u32>().map_err(|_| format!("minutos no válidos: {r}"))).transpose()?;

    let _turn = lock("calendar");
    let mut all = load()?;
    let old = match a.value("--uid") {
        Some(uid) => Some(all.iter().position(|e| text(e, "UID") == uid).ok_or("ese evento ya no existe")?),
        None => None,
    };
    let mut e = old.map(|i| all[i].clone()).unwrap_or_default();
    let same_rule = rule.as_ref().is_some_and(|r| Rule::of(&e).is_some_and(|o| o.kind == *r));
    let moved = Times::of(&e).is_none_or(|t| t.start != start || t.whole != whole);
    let keep_alarm = before.map(i64::from) == reminder(&e) && before.is_some();
    let mut depth = 0;
    e.retain(|l| {
        let inside = depth > 0 || l.name == "BEGIN";
        depth += i32::from(l.name == "BEGIN") - i32::from(l.name == "END");
        match l.name.as_str() {
            _ if inside => keep_alarm,
            // A rule of another program may say more than its frequency; it stays if nothing of it changes.
            "RRULE" => same_rule && !moved,
            "EXDATE" => same_rule && !moved,
            n => !["DTSTART", "DTEND", "DURATION", "SUMMARY", "LOCATION", "DESCRIPTION", "DTSTAMP", "LAST-MODIFIED"].contains(&n),
        }
    });
    let had_rule = line(&e, "RRULE").is_some();
    let mut new = vec![];
    if line(&e, "UID").is_none() {
        new.push(Line::new("UID", "", format!("{:x}-{:x}@liminal", epoch(), random(usize::MAX))));
    }
    let now = Wall(epoch() / 60);
    new.push(Line::new("DTSTAMP", "", stamp(now) + "Z"));
    new.push(date("DTSTART", start));
    new.push(date("DTEND", if whole { Wall(end.0 + 1440) } else { end }));
    new.push(Line::new("SUMMARY", "", escaped(title)));
    for (name, option) in [("LOCATION", "--place"), ("DESCRIPTION", "--notes")] {
        if let Some(t) = a.value(option).filter(|t| !t.trim().is_empty()) {
            new.push(Line::new(name, "", escaped(t)));
        }
    }
    if let Some(r) = rule.filter(|_| !had_rule) {
        new.push(Line::new("RRULE", "", format!("FREQ={r}")));
    }
    new.extend(e);
    if let Some(m) = before.filter(|_| !keep_alarm) {
        new.extend([
            Line::new("BEGIN", "", "VALARM"),
            Line::new("ACTION", "", "DISPLAY"),
            Line::new("DESCRIPTION", "", escaped(title)),
            Line::new("TRIGGER", "", format!("-PT{m}M")),
            Line::new("END", "", "VALARM"),
        ]);
    }
    match old {
        Some(i) => all[i] = new,
        None => all.push(new),
    }
    store(&all)
}

fn remove(a: Args) -> Res<i32> {
    let _turn = lock("calendar");
    let mut all = load()?;
    let i = all.iter().position(|e| text(e, "UID") == a.rest[0]).ok_or("ese evento ya no existe")?;
    match a.value("--only") {
        None => drop(all.remove(i)),
        Some(day) => {
            let (day, t) = (Wall::parse(day)?.day(), Times::of(&all[i]).ok_or("evento sin fecha")?);
            let skipped = Wall::new(day, t.start.minute());
            // In the same form as the start, as the standard asks. The time is the one here.
            all[i].insert(
                0,
                match t.whole {
                    true => Line::new("EXDATE", ";VALUE=DATE", skipped.date().replace('-', "")),
                    false => Line::new("EXDATE", "", skipped.to_string().replace(['-', ':'], "") + "00"),
                },
            );
        }
    }
    store(&all)
}

/// A repetition that was moved comes as another event with the same name (UID) and the date it had. It becomes an event of
/// its own, and that date is taken out of the series: otherwise it would be seen twice.
fn apart(all: &mut Vec<Event>) {
    let mut gone: Vec<(String, Line)> = vec![];
    for e in all.iter_mut() {
        let Some(date) = line(e, "RECURRENCE-ID").cloned() else { continue };
        let uid = text(e, "UID");
        e.retain(|l| *l != date);
        if let Some(l) = e.iter_mut().find(|l| l.name == "UID") {
            l.value = format!("{}-{}", l.value, date.value);
        }
        gone.push((uid, Line { name: "EXDATE".into(), ..date }));
    }
    for e in all.iter_mut().filter(|e| line(e, "RRULE").is_some()) {
        let uid = text(e, "UID");
        let dates: Vec<Line> = gone.iter().filter(|g| g.0 == uid).map(|g| g.1.clone()).collect();
        e.splice(0..0, dates);
    }
    // One that was only cancelled leaves nothing in its place.
    all.retain(|e| !text(e, "STATUS").eq_ignore_ascii_case("CANCELLED"));
}

fn import(a: Args) -> Res<i32> {
    let from = expand(&a.rest[0]);
    if fs::metadata(&from).map_err(|e| fail(&from, e))?.len() > 20 << 20 {
        return Err("el archivo es demasiado grande para ser un calendario".into());
    }
    let bytes = fs::read(&from).map_err(|e| fail(&from, e))?;
    let mut new = parse(&String::from_utf8_lossy(&bytes));
    if new.is_empty() {
        return Err("el archivo no contiene eventos de calendario".into());
    }
    let _turn = lock("calendar");
    let mut all = load()?;
    for (i, e) in new.iter_mut().enumerate() {
        if line(e, "UID").is_none() {
            e.insert(0, Line::new("UID", "", format!("{:x}-{i}-{:x}@liminal", epoch(), random(usize::MAX))));
        }
    }
    apart(&mut new);
    let count = new.len();
    // The same file twice does not repeat its events.
    let key = |e: &Event| (text(e, "UID"), line(e, "RECURRENCE-ID").map(|l| l.value.clone()));
    all.retain(|old| !new.iter().any(|n| key(n) == key(old)));
    all.extend(new);
    store(&all)?;
    answer(&json!({"imported": count}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(lines: &str) -> Event {
        parse(&format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\n{lines}\nEND:VEVENT\nEND:VCALENDAR")).remove(0)
    }

    fn starts(lines: &str, from: &str, to: &str) -> Vec<String> {
        let day = |d: &str| Wall::parse(d).unwrap().day();
        occurrences(&event(lines), day(from), day(to)).iter().map(ToString::to_string).collect()
    }

    #[test]
    fn repetitions() {
        let weekly = "DTSTART:20261221T100000\nDTEND:20261221T110000\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=3";
        assert_eq!(starts(weekly, "2026-12-01", "2027-02-01"), ["2026-12-21T10:00", "2026-12-23T10:00", "2026-12-28T10:00"]);
        let monthly = "DTSTART;VALUE=DATE:20261031\nRRULE:FREQ=MONTHLY";
        assert_eq!(starts(monthly, "2026-10-01", "2027-01-31"), ["2026-10-31T00:00", "2026-12-31T00:00", "2027-01-31T00:00"]);
        let second = "DTSTART:20261208T100000\nRRULE:FREQ=MONTHLY;BYDAY=2TU";
        assert_eq!(starts(second, "2026-12-01", "2027-02-28"), ["2026-12-08T10:00", "2027-01-12T10:00", "2027-02-09T10:00"]);
        let last = "DTSTART:20261225T100000\nRRULE:FREQ=MONTHLY;BYDAY=FR;BYSETPOS=-1";
        assert_eq!(starts(last, "2026-12-01", "2027-01-31"), ["2026-12-25T10:00", "2027-01-29T10:00"]);
        let leap = "DTSTART;VALUE=DATE:20240229\nRRULE:FREQ=YEARLY";
        assert_eq!(starts(leap, "2025-01-01", "2028-12-31"), ["2028-02-29T00:00"]);
        let daily = "DTSTART:20261224T090000\nRRULE:FREQ=DAILY;INTERVAL=2;UNTIL=20261230\nEXDATE:20261226T090000";
        assert_eq!(starts(daily, "2026-12-01", "2027-02-01"), ["2026-12-24T09:00", "2026-12-28T09:00", "2026-12-30T09:00"]);
        assert_eq!(starts("DTSTART:20261224T090000\nRRULE:FREQ=RARO", "2026-12-01", "2027-02-01").len(), 1);
    }

    #[test]
    fn a_repetition_that_was_moved_is_seen_once() {
        let mut all = vec![
            event("UID:a\nDTSTART:20261221T100000\nRRULE:FREQ=DAILY;COUNT=3"),
            event("UID:a\nRECURRENCE-ID:20261222T100000\nDTSTART:20261222T170000"),
            event("UID:a\nRECURRENCE-ID:20261223T100000\nDTSTART:20261223T100000\nSTATUS:CANCELLED"),
        ];
        apart(&mut all);
        let l = list(&all, days(2026, 12, 1), days(2026, 12, 31));
        assert_eq!(items(&l).map(|e| &e["start"]).collect::<Vec<_>>(), ["2026-12-21T10:00", "2026-12-22T17:00"]);
        assert_ne!(l[0]["uid"], l[1]["uid"]);
    }

    #[test]
    fn long_events_touch_every_day() {
        let trip = "DTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:20261227";
        assert_eq!(starts(trip, "2026-12-26", "2026-12-26").len(), 1);
        assert!(starts(trip, "2026-12-27", "2026-12-30").is_empty());
        let l = list(&[event(trip)], days(2026, 12, 25), days(2026, 12, 25));
        assert_eq!(
            (&l[0]["start"], &l[0]["end"], &l[0]["lastDay"]),
            (&json!("2026-12-24"), &json!("2026-12-26"), &json!("2026-12-26"))
        );
    }

    #[test]
    fn text_survives_a_round_trip() {
        let odd = "Cena; año nuevo, «Pérez» \\ $HOME 'x'\nsegunda línea con ñandúes y una cola bastante larga para doblarla";
        let e = vec![
            Line::new("DTSTART", "", "20261231T210000"),
            Line::new("SUMMARY", "", escaped(odd)),
            Line::new("X-RARO", ";A=\"b:c\"", "1:2"),
        ];
        let printed = print(std::slice::from_ref(&e));
        assert!(printed.split("\r\n").all(|l| l.len() <= 75));
        let back = parse(&printed);
        assert_eq!((back.len(), text(&back[0], "SUMMARY").as_str(), &back[0][2]), (1, odd, &e[2]));
    }

    #[test]
    fn durations_and_reminders() {
        assert_eq!(
            (minutes("-PT15M"), minutes("P1DT2H"), minutes("P1W"), minutes("x")),
            (Some(-15), Some(1560), Some(10_080), None)
        );
        let e = event(
            "DTSTART:20261224T090000\nDESCRIPTION:de fuera\nBEGIN:VALARM\nTRIGGER:-PT30M\nDESCRIPTION:de dentro\nEND:VALARM",
        );
        assert_eq!((reminder(&e), text(&e, "DESCRIPTION").as_str()), (Some(30), "de fuera"));
        assert!(parse("BEGIN:VEVENT\nSUMMARY:sin fecha\nEND:VEVENT\nbasura").is_empty());
    }
}
