//! The country of the time zone, for the Wi-Fi card: each one allows other channels and another power, and without
//! knowing it the card only uses what is allowed everywhere. Shared by `liminal` and the installer (os/setup).
use std::{fs, path::Path};

/// `wireless-regdb` applies what it says when the Wi-Fi is loaded.
pub const FILE: &str = "etc/conf.d/wireless-regdom";

/// None for those that are not of a place, such as UTC.
pub fn of_zone(root: &Path, zone: &str) -> Option<String> {
    let read = |f: &str| fs::read_to_string(root.join("usr/share/zoneinfo").join(f)).unwrap_or_default();
    let table = read("zone.tab");
    let find = |zone: &str| {
        let rows = table.lines().filter(|l| !l.starts_with('#')).map(|l| l.split('\t').collect::<Vec<_>>());
        rows.filter(|r| r.get(2) == Some(&zone)).find_map(|r| Some((*r.first()?).to_owned()))
    };
    // Old names, such as `America/Buenos_Aires`, are only in the list of links.
    find(zone).or_else(|| {
        let links = read("tzdata.zi");
        let target = links.lines().find_map(|l| match l.split(' ').collect::<Vec<_>>()[..] {
            ["L", target, name] if name == zone => Some(target.to_owned()),
            _ => None,
        });
        find(&target?)
    })
}

fn code(line: &str) -> Option<&str> {
    line.trim().trim_start_matches('#').trim_start().strip_prefix("WIRELESS_REGDOM=").map(|v| v.trim().trim_matches('"'))
}

/// The one that is chosen in the file.
pub fn chosen(text: &str) -> Option<&str> {
    text.lines().filter(|l| !l.trim_start().starts_with('#')).filter_map(code).next_back().filter(|c| !c.is_empty())
}

/// The file with that country and no other. If its list does not have it, there are no rules for it, and those that are valid
/// everywhere are left.
pub fn with(text: &str, country: &str) -> String {
    let mut done = false;
    let mut line = |l: &str| match code(l) {
        Some(c) if c == country && !done => {
            done = true;
            format!("WIRELESS_REGDOM=\"{c}\"\n")
        }
        Some(_) if !l.trim_start().starts_with('#') => format!("#{l}\n"),
        _ => format!("{l}\n"),
    };
    text.lines().map(&mut line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_have_a_country() {
        let root = std::env::temp_dir().join(format!("liminal-pais-{}", std::process::id()));
        let base = root.join("usr/share/zoneinfo");
        fs::create_dir_all(&base).unwrap();
        fs::write(
            base.join("zone.tab"),
            "# x\nPE\t-1203-07703\tAmerica/Lima\nAR\t-3436-05827\tAmerica/Argentina/Buenos_Aires\tBuenos Aires\n",
        )
        .unwrap();
        fs::write(base.join("tzdata.zi"), "# version\nL America/Argentina/Buenos_Aires America/Buenos_Aires\nL Etc/UTC UTC\n")
            .unwrap();
        let of = |z| of_zone(&root, z);
        assert_eq!(of("America/Lima").as_deref(), Some("PE"));
        assert_eq!(of("America/Buenos_Aires").as_deref(), Some("AR"));
        assert_eq!((of("UTC"), of("Marte/Base"), of("")), (None, None, None));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_one_country() {
        let text = "#\n# Wireless regulatory domain configuration\n#\n\n#WIRELESS_REGDOM=\"00\"\n#WIRELESS_REGDOM=\"AR\"\n#WIRELESS_REGDOM=\"PE\"\n";
        assert_eq!(chosen(text), None);
        let peru = with(text, "PE");
        assert_eq!(chosen(&peru), Some("PE"));
        assert_eq!(with(&peru, "PE"), peru);
        let argentina = with(&peru, "AR");
        assert_eq!(chosen(&argentina), Some("AR"));
        assert_eq!(argentina.matches("\nWIRELESS").count(), 1);
        assert_eq!(with(&argentina, "AQ"), text);
    }
}
