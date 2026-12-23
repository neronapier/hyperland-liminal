//! What the interface brings from the web: covers, icons, pictures and the weather.
use crate::{
    cli::{Args, Command, flag, opt},
    graphics::image_ops,
    util::*,
};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "fetch",
        args: "<url> <archivo>",
        about: "Descarga una imagen, si no está ya",
        options: &[
            opt(&["--agent"], "<texto>", "con qué nombre de navegador se pide"),
            opt(&["--max"], "<MB>", "tamaño máximo (50)"),
            flag(&["--local"], "admite también file://, y lo copia"),
            flag(&["--size"], "imprime sus medidas, ANCHOxALTO"),
            flag(&["--notify"], "avisa al terminar"),
        ],
        run: fetch,
        ..Command::BASE
    },
    Command {
        name: "weather",
        args: "[lugar]",
        about: "El tiempo ahora en una ciudad o en «latitud,longitud», en JSON; sin lugar, donde esté la conexión",
        run: |a| {
            let url = format!("https://wttr.in/{}?format=j1", place(a.arg(0).unwrap_or_default()));
            answer(&today(&get_json(&url, "")?))
        },
        ..Command::BASE
    },
];

fn fetch(a: Args) -> Res<i32> {
    let (url, to) = (a.rest[0].as_str(), Path::new(&a.rest[1]));
    if !to.is_file() {
        let limit = a.number::<u64>("--max", 50)? << 20;
        let web = ["http://", "https://"].iter().any(|s| url.get(..s.len()).is_some_and(|u| u.eq_ignore_ascii_case(s)));
        match super::files::uri::path(url) {
            _ if web => download_small(url, to, a.value("--agent").unwrap_or_default(), limit)?,
            Some(from) if a.flag("--local") => {
                let file = fs::metadata(&from).map_err(|e| fail(&from, e))?;
                if !file.is_file() || file.len() > limit {
                    return Err(fail(&from, "no es una imagen"));
                }
                write(to, fs::read(&from).map_err(|e| fail(&from, e))?)?;
            }
            _ => return Err("solo se descargan direcciones http y https".into()),
        }
    }
    if a.flag("--size") {
        let (w, h) = image_ops::size(to)?;
        println!("{w}x{h}");
    }
    if a.flag("--notify") {
        notify("Umbra", &tr("Download complete"), &to.to_string_lossy());
    }
    Ok(0)
}

/// As a part of an address. wttr.in reads `+` as a space.
fn place(text: &str) -> String {
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"-_.~,".contains(&b);
    let word = |w: &str| w.bytes().map(|b| if safe(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect();
    text.split_whitespace().map(word).collect::<Vec<String>>().join("+")
}

/// Only what is shown of a long answer.
fn today(all: &Value) -> Value {
    json!({
        "current": all["current_condition"][0],
        "location": all["nearest_area"][0],
        "astronomy": all["weather"][0]["astronomy"][0],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_in_an_address() {
        assert_eq!(place("  Cerro de  Pasco "), "Cerro+de+Pasco");
        assert_eq!(place("-12.05,-77.04"), "-12.05,-77.04");
        assert_eq!(place("Ñaña/../x?a=1&b"), "%C3%91a%C3%B1a%2F..%2Fx%3Fa%3D1%26b");
    }

    #[test]
    fn the_weather_of_now() {
        let all =
            json!({ "current_condition": [{ "temp_C": "18" }], "weather": [{ "astronomy": [{ "sunset": "18:20" }] }], "x": 1 });
        assert_eq!(today(&all), json!({ "current": { "temp_C": "18" }, "location": null, "astronomy": { "sunset": "18:20" } }));
    }

    #[test]
    fn only_pictures_of_the_web() {
        let dir = std::env::temp_dir().join(format!("liminal-fetch-{}", std::process::id()));
        let to = dir.join("b.png");
        let run = |url: &str, more: &[&str]| {
            let line = ["fetch", url, &to.to_string_lossy()].iter().chain(more).map(|w| (*w).to_owned()).collect();
            crate::cli::run(line)
        };
        write(&dir.join("a ñ.png"), "x").unwrap();
        let local = format!("file://{}/a%20%C3%B1.png", dir.display());
        assert_eq!((run(&local, &[]), run("ftp://a/b", &[]), run("file:///dev/zero", &["--local"])), (1, 1, 1));
        assert!(!to.exists());
        assert_eq!(run(&local, &["--local"]), 0);
        assert_eq!(fs::read_to_string(&to).unwrap(), "x");
        fs::remove_dir_all(&dir).unwrap();
    }
}
