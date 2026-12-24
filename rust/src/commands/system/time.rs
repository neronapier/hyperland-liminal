//! Clock and time zones, through systemd-timedated.
use crate::{cli::Command, country, util::*};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    os::fd::{AsRawFd, FromRawFd},
    path::Path,
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "root-wifi-country",
        about: "Pone en la tarjeta Wi-Fi el país de la zona horaria (lo hace un servicio cuando cambia)",
        run: |_| wifi_country(),
        ..Command::BASE
    },
    Command { name: "system time", about: "Zona horaria y estado del reloj, en JSON", run: |_| status(), ..Command::BASE },
    Command {
        name: "system time zones",
        about: "Zonas horarias con su ciudad, país y diferencia con la hora universal, en JSON",
        run: |_| answer(&zones()?),
        ..Command::BASE
    },
    Command {
        name: "system time offsets",
        args: "[zona...]",
        about: "Minutos de diferencia de cada zona con la hora universal, ahora mismo, en JSON",
        run: |a| {
            let all = a.rest.iter().filter(|z| known(z)).map(|z| (z.clone(), json!(offset(z, epoch()))));
            answer(&Value::Object(all.collect()))
        },
        ..Command::BASE
    },
    Command {
        name: "system time watch",
        about: "Escribe una línea cada vez que cambia la zona horaria o alguien pone el reloj en otra hora",
        run: |_| watch(),
        ..Command::BASE
    },
    Command {
        name: "system time set-zone",
        args: "<zona>",
        about: "Cambia la zona horaria del equipo",
        run: |a| {
            if !known(&a.rest[0]) {
                return Err(format!("no existe la zona horaria {}", a.rest[0]));
            }
            change("SetTimezone", (a.rest[0].as_str(), true))?;
            // An alarm at 07:00 is at another moment now.
            super::alarm::schedule()?;
            Ok(0)
        },
        ..Command::BASE
    },
    Command {
        name: "system time ntp",
        args: "<on|off>",
        about: "Pone el reloj en hora por internet, o deja de hacerlo",
        run: |a| change("SetNTP", (on_off(&a.rest[0])?, true)),
        ..Command::BASE
    },
    Command {
        name: "system time set",
        args: "<fecha>",
        about: "Pone el reloj a mano: 2026-12-24T15:30",
        run: |a| change("SetTime", (Wall::parse(&a.rest[0])?.epoch() * 1_000_000, false, true)),
        ..Command::BASE
    },
];

const SERVICE: &str = "org.freedesktop.timedate1";
const DATABASE: &str = "/usr/share/zoneinfo";

fn change<A: dbus::arg::AppendAll>(method: &str, args: A) -> Res<i32> {
    Bus::system()?.object(SERVICE, "/org/freedesktop/timedate1").call::<_, ()>(SERVICE, method, args)?;
    Ok(0)
}

fn status() -> Res<i32> {
    let bus = Bus::system()?;
    let service = bus.object(SERVICE, "/org/freedesktop/timedate1");
    let zone: String = service.get(SERVICE, "Timezone").ok_or("no se puede leer la zona horaria")?;
    answer(&json!({
        "zone": zone,
        "offset": offset(&zone, epoch()),
        "automatic": service.get::<bool>(SERVICE, "NTP").unwrap_or(false),
        "canBeAutomatic": service.get::<bool>(SERVICE, "CanNTP").unwrap_or(false),
        "synchronized": service.get::<bool>(SERVICE, "NTPSynchronized").unwrap_or(false),
        "now": Wall::now().to_string(),
    }))
}

fn wifi_country() -> Res<i32> {
    let file = Path::new("/").join(country::FILE);
    let link = fs::read_link("/etc/localtime").unwrap_or_default();
    let zone = link.to_string_lossy().split_once("zoneinfo/").map(|z| z.1.to_owned()).unwrap_or_default();
    // UTC is not a country, and whoever has not wireless-regdb has nothing to say it to.
    let (Some(code), Ok(old)) = (country::of_zone(Path::new("/"), &zone), fs::read_to_string(&file)) else { return Ok(0) };
    let new = country::with(&old, &code);
    if new != old {
        write(&file, new.as_str())?;
    }
    // The next start does it by itself; without a card, nobody listens.
    quiet("iw", &["reg", "set", country::chosen(&new).unwrap_or("00")]);
    Ok(0)
}

/// Without asking every so often: the kernel says when the clock jumps, and when `/etc/localtime` is another one.
fn watch() -> Res<i32> {
    let last_error = |what: &str| format!("{what}: {}", std::io::Error::last_os_error());
    // SAFETY: both only create a descriptor, whose owner is the `File` from here on.
    let mut folder = match unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) } {
        n if n < 0 => return Err(last_error("inotify")),
        n => unsafe { fs::File::from_raw_fd(n) },
    };
    // The folder: the link is replaced, not written.
    let events = libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE;
    // SAFETY: the text ends in zero and the descriptor is ours.
    if unsafe { libc::inotify_add_watch(folder.as_raw_fd(), c"/etc".as_ptr(), events) } < 0 {
        return Err(last_error("/etc"));
    }
    // SAFETY: as above.
    let mut clock = match unsafe { libc::timerfd_create(libc::CLOCK_REALTIME, libc::TFD_CLOEXEC | libc::TFD_NONBLOCK) } {
        n if n < 0 => return Err(last_error("timerfd")),
        n => unsafe { fs::File::from_raw_fd(n) },
    };
    let arm = |clock: &fs::File| -> Res {
        // It never goes off by itself: it is only here to be cancelled when the clock is set.
        // SAFETY: all zeros is a valid value, and the structure outlives the call.
        let set = unsafe {
            let mut far: libc::itimerspec = std::mem::zeroed();
            far.it_value.tv_sec = epoch() + 100 * 365 * 86400;
            libc::timerfd_settime(
                clock.as_raw_fd(),
                libc::TFD_TIMER_ABSTIME | libc::TFD_TIMER_CANCEL_ON_SET,
                &far,
                std::ptr::null_mut(),
            )
        };
        if set < 0 { Err(last_error("timerfd")) } else { Ok(()) }
    };
    arm(&clock)?;
    let mut out = std::io::stdout();
    let mut zone = fs::read_link("/etc/localtime").ok();
    loop {
        let wait = |fd, events| libc::pollfd { fd, events, revents: 0 };
        let mut all = [wait(folder.as_raw_fd(), libc::POLLIN), wait(clock.as_raw_fd(), libc::POLLIN), wait(out.as_raw_fd(), 0)];
        // SAFETY: the list is given with its length.
        if unsafe { libc::poll(all.as_mut_ptr(), all.len() as libc::nfds_t, -1) } < 0 {
            match std::io::Error::last_os_error() {
                e if e.kind() == std::io::ErrorKind::Interrupted => continue,
                e => return Err(format!("poll: {e}")),
            }
        }
        if all[2].revents != 0 {
            return Ok(0); // Nobody is reading any more.
        }
        let mut news = false;
        if all[0].revents != 0 {
            let _ = folder.read(&mut [0u8; 8192]);
            let now = fs::read_link("/etc/localtime").ok();
            news = now != zone;
            zone = now;
        }
        if all[1].revents != 0 {
            // It fails with ECANCELED, which is the news.
            let _ = clock.read(&mut [0u8; 8]);
            arm(&clock)?;
            news = true;
        }
        if news && writeln!(out, "{}", json!({"zone": zone})).and_then(|()| out.flush()).is_err() {
            return Ok(0);
        }
    }
}

fn known(zone: &str) -> bool {
    let sane = !zone.is_empty() && !zone.starts_with('/') && zone.split('/').all(|p| !p.is_empty() && !p.starts_with('.'));
    sane && fs::read(Path::new(DATABASE).join(zone)).is_ok_and(|f| f.starts_with(b"TZif"))
}

/// The moment when the clocks of a zone show something; None if the zone is unknown.
pub fn moment_in(zone: &str, wall: Wall) -> Option<i64> {
    // Twice: the first guess may fall on the other side of a change of season.
    let guess = known(zone).then(|| wall.0 * 60 - offset(zone, wall.0 * 60) * 60)?;
    Some(wall.0 * 60 - offset(zone, guess) * 60)
}

/// Minutes that a zone is ahead of UTC at a moment.
fn offset(zone: &str, when: i64) -> i64 {
    unsafe extern "C" {
        fn tzset();
    }
    let _turn = zone_turn();
    let before = std::env::var_os("TZ");
    // SAFETY: this program has a single thread; in the tests, whoever reads the zone takes turns.
    unsafe {
        std::env::set_var("TZ", format!(":{zone}"));
        tzset();
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&when, &mut t);
        match before {
            Some(v) => std::env::set_var("TZ", v),
            None => std::env::remove_var("TZ"),
        }
        tzset();
        t.tm_gmtoff / 60
    }
}

/// Cities whose Spanish name is not the one of the zone database, which is in English and without accents.
const SPANISH: &[(&str, &str)] = &[
    ("Addis Ababa", "Adís Abeba"),
    ("Aden", "Adén"),
    ("Algiers", "Argel"),
    ("Amman", "Amán"),
    ("Andorra", "Andorra la Vieja"),
    ("Araguaina", "Araguaína"),
    ("Ashgabat", "Asjabad"),
    ("Asuncion", "Asunción"),
    ("Athens", "Atenas"),
    ("Baghdad", "Bagdad"),
    ("Bahia", "Bahía"),
    ("Bahrain", "Baréin"),
    ("Baku", "Bakú"),
    ("Belem", "Belém"),
    ("Belgrade", "Belgrado"),
    ("Berlin", "Berlín"),
    ("Bermuda", "Bermudas"),
    ("Bishkek", "Biskek"),
    ("Bissau", "Bisáu"),
    ("Bogota", "Bogotá"),
    ("Brunei", "Brunéi"),
    ("Brussels", "Bruselas"),
    ("Bucharest", "Bucarest"),
    ("Cairo", "El Cairo"),
    ("Canary", "Canarias"),
    ("Cancun", "Cancún"),
    ("Cape Verde", "Cabo Verde"),
    ("Cayenne", "Cayena"),
    ("Copenhagen", "Copenhague"),
    ("Cordoba", "Córdoba"),
    ("Cuiaba", "Cuiabá"),
    ("Curacao", "Curazao"),
    ("Damascus", "Damasco"),
    ("Dhaka", "Daca"),
    ("Djibouti", "Yibuti"),
    ("Dushanbe", "Dusambé"),
    ("Easter", "Isla de Pascua"),
    ("El Aaiun", "El Aaiún"),
    ("Faroe", "Islas Feroe"),
    ("Havana", "La Habana"),
    ("Istanbul", "Estambul"),
    ("Jakarta", "Yakarta"),
    ("Jerusalem", "Jerusalén"),
    ("Johannesburg", "Johannesburgo"),
    ("Kathmandu", "Katmandú"),
    ("Khartoum", "Jartum"),
    ("Kolkata", "Calcuta"),
    ("Kyiv", "Kiev"),
    ("Lisbon", "Lisboa"),
    ("Ljubljana", "Liubliana"),
    ("Lome", "Lomé"),
    ("London", "Londres"),
    ("Los Angeles", "Los Ángeles"),
    ("Luxembourg", "Luxemburgo"),
    ("Macau", "Macao"),
    ("Maceio", "Maceió"),
    ("Merida", "Mérida"),
    ("Mexico City", "Ciudad de México"),
    ("Mogadishu", "Mogadiscio"),
    ("Monaco", "Mónaco"),
    ("Moscow", "Moscú"),
    ("Muscat", "Mascate"),
    ("Ndjamena", "Yamena"),
    ("New York", "Nueva York"),
    ("Noumea", "Numea"),
    ("Panama", "Panamá"),
    ("Paris", "París"),
    ("Phnom Penh", "Nom Pen"),
    ("Port of Spain", "Puerto España"),
    ("Port-au-Prince", "Puerto Príncipe"),
    ("Prague", "Praga"),
    ("Pyongyang", "Pionyang"),
    ("Qatar", "Catar"),
    ("Reykjavik", "Reikiavik"),
    ("Riyadh", "Riad"),
    ("Rome", "Roma"),
    ("Samarkand", "Samarcanda"),
    ("Sao Paulo", "São Paulo"),
    ("Sao Tome", "Santo Tomé"),
    ("Seoul", "Seúl"),
    ("Shanghai", "Shanghái"),
    ("Singapore", "Singapur"),
    ("Sofia", "Sofía"),
    ("Stockholm", "Estocolmo"),
    ("Tashkent", "Taskent"),
    ("Tbilisi", "Tiflis"),
    ("Tehran", "Teherán"),
    ("Thimphu", "Timbu"),
    ("Tokyo", "Tokio"),
    ("Tripoli", "Trípoli"),
    ("Tucuman", "Tucumán"),
    ("Tunis", "Túnez"),
    ("Ulaanbaatar", "Ulán Bator"),
    ("Vatican", "Ciudad del Vaticano"),
    ("Vienna", "Viena"),
    ("Vilnius", "Vilna"),
    ("Warsaw", "Varsovia"),
    ("Yerevan", "Ereván"),
    ("Zurich", "Zúrich"),
];

/// One entry for each city of the database, with every country that uses its time.
fn zones() -> Res<Value> {
    let read = |f: &str| {
        let p = Path::new(DATABASE).join(f);
        fs::read_to_string(&p).map_err(|e| fail(&p, e))
    };
    let countries: HashMap<String, String> = read("iso3166.tab")?
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('\t'))
        .map(|(code, name)| (code.to_owned(), country(code, name)))
        .collect();
    let now = epoch();
    let spanish = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|v| !v.is_empty()))
        .is_some_and(|l| l.starts_with("es"));
    let mut all: Vec<Value> = read("zone.tab")?
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let (code, zone) = (*f.first()?, *f.get(2)?);
            let mut city = zone.rsplit('/').next()?.replace('_', " ");
            if spanish && let Some((_, name)) = SPANISH.iter().find(|(english, _)| *english == city) {
                city = (*name).to_owned();
            }
            Some(json!({"zone": zone, "city": city, "country": countries.get(code)?, "offset": offset(zone, now)}))
        })
        .collect();
    all.push(json!({"zone": "UTC", "city": "UTC", "country": "", "offset": 0}));
    all.sort_by_key(|z| z["city"].as_str().map(str::to_lowercase));
    Ok(Value::Array(all))
}

/// Name of a country in the language of the session; the one of the zone database if there is no translation.
pub(super) fn country(code: &str, fallback: &str) -> String {
    static NAMES: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| read_json(Path::new("/usr/share/iso-codes/json/iso_3166-1.json")).unwrap_or_default());
    let entry = items(&names["3166-1"]).find(|c| c["alpha_2"] == code);
    let name = entry.and_then(|c| c["common_name"].as_str().or(c["name"].as_str())).unwrap_or(fallback);
    translated("iso_3166-1", name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_follow_the_season() {
        let (january, july) = (1_768_000_000, 1_784_000_000);
        assert_eq!((offset("America/Lima", january), offset("America/Lima", july)), (-300, -300));
        assert_eq!((offset("Europe/Madrid", january), offset("Europe/Madrid", july)), (60, 120));
        assert_eq!(offset("Asia/Kathmandu", january), 345);
    }

    #[test]
    fn only_real_zones() {
        assert!(known("America/Lima") && known("UTC"));
        for bad in ["", "/etc/passwd", "../zoneinfo/UTC", "America", "America//Lima", "Marte/Base", "zone.tab"] {
            assert!(!known(bad), "{bad}");
        }
    }
}
