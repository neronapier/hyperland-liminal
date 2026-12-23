//! The small programs of Umbra: Imágenes (`visor.qml`), Calculadora, Cámara and Grabadora. The windows only
//! present; what they need from the system is here.
use super::files;
use crate::{
    cli::{Args, Command, flag, opt},
    util::*,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "view",
        args: "[archivo...]",
        about: "Abre imágenes o tipografías en el visor",
        needs: &["qs"],
        notify: true,
        run: |a| {
            let files: Vec<String> = a.rest.iter().map(|f| files::uri::of(&real(f))).collect();
            files::open_window("visor.qml", "visor", "Imágenes", &json!({ "files": files }))
        },
        ..Command::BASE
    },
    Command {
        name: "view list",
        args: "[archivo...]",
        about: "Archivos que recorre el visor: con uno solo, los de su carpeta; sin ninguno, los de Imágenes; en JSON",
        run: |a| list(&a.rest),
        ..Command::BASE
    },
    Command {
        name: "view size",
        args: "<archivo>",
        about: "Ancho y alto con que se ve una imagen, en JSON",
        needs: &["magick"],
        run: |a| size(&real(&a.rest[0])),
        ..Command::BASE
    },
    Command {
        name: "view save",
        args: "<archivo>",
        about: "Guarda una imagen girada, reflejada o recortada, y escribe dónde",
        options: &[
            opt(&["--rotate"], "<0|90|180|270>", "hacia la derecha"),
            flag(&["--mirror"], "la refleja de izquierda a derecha, después de girarla"),
            opt(&["--crop"], "<x,y,ancho,alto>", "en píxeles de la imagen ya girada"),
            flag(&["--copy"], "en otro archivo, sin tocar el original"),
        ],
        needs: &["magick"],
        run: save,
        ..Command::BASE
    },
    Command {
        name: "view trash",
        args: "<archivo>",
        about: "Envía un archivo a la papelera",
        run: |a| files::trash_one(&real(&a.rest[0])).map(|()| 0),
        ..Command::BASE
    },
    Command {
        name: "view copy",
        args: "<archivo>",
        about: "Copia el archivo al portapapeles, para pegarlo en una carpeta o en otro programa",
        run: |a| files::copy_one(&real(&a.rest[0])).map(|()| 0),
        ..Command::BASE
    },
    Command {
        name: "view font",
        args: "<archivo>",
        about: "Nombre de una tipografía y si ya está instalada, en JSON",
        needs: &["fc-scan"],
        run: |a| font(&real(&a.rest[0])),
        ..Command::BASE
    },
    Command {
        name: "view font install",
        args: "<archivo>",
        about: "Instala una tipografía para este usuario",
        needs: &["fc-cache"],
        run: |a| install_font(&real(&a.rest[0])),
        ..Command::BASE
    },
    Command {
        name: "calc",
        args: "<cuenta>",
        about: "Resuelve una cuenta. El punto y la coma valen como decimal",
        options: &[
            flag(&["--degrees"], "los ángulos, en grados"),
            flag(&["--strict"], "solo cuentas: falla con cualquier otro texto"),
        ],
        needs: &["qalc"],
        run: calc,
        ..Command::BASE
    },
    Command {
        name: "calculator",
        about: "Abre la calculadora",
        needs: &["qs"],
        notify: true,
        run: |_| files::open_window("calculadora.qml", "calculadora", "Calculadora", &json!({})),
        ..Command::BASE
    },
    Command {
        name: "camera",
        about: "Abre la cámara",
        needs: &["qs"],
        notify: true,
        run: |_| files::open_window("camara.qml", "camara", "Cámara", &json!({})),
        ..Command::BASE
    },
    Command {
        name: "recorder",
        about: "Abre la grabadora de sonido",
        needs: &["qs"],
        notify: true,
        run: |_| files::open_window("grabadora.qml", "grabadora", "Grabadora", &json!({})),
        ..Command::BASE
    },
    Command {
        name: "recorder list",
        args: "<photos|videos|sounds>",
        about: "Lo que han guardado la cámara y la grabadora, lo último primero, y dónde va lo siguiente; en JSON",
        run: |a| takes(&a.rest[0]),
        ..Command::BASE
    },
    Command {
        name: "recorder rename",
        args: "<archivo> <nombre>",
        about: "Cambia el nombre de una grabación, sin su extensión",
        run: |a| rename(&real(&a.rest[0]), &a.rest[1]),
        ..Command::BASE
    },
];

/// Addresses and paths, as programs give either.
fn real(f: &str) -> PathBuf {
    files::uri::path(f).unwrap_or_else(|| files::uri::clean(&std::path::absolute(expand(f)).unwrap_or_default()))
}

// ---------------------------------------------------------------- viewer

fn list(all: &[String]) -> Res<i32> {
    let mut given: Vec<PathBuf> = all.iter().map(|f| real(f)).collect();
    if given.is_empty() {
        given.extend(newest_picture());
    }
    let Some(first) = given.first() else {
        return answer(&json!({ "kind": "image", "index": 0, "files": [] }));
    };
    if !first.exists() {
        return Err(format!("no existe «{}»", files::uri::name(first)));
    }
    let kind = files::kind_of(first);
    let shown = if given.len() > 1 { given.clone() } else { files::same_kind(first, kind) };
    let at = shown.iter().position(|f| f == first).unwrap_or(0);
    let row = |f: &PathBuf| {
        let size = fs::metadata(f).map_or(0, |m| m.len());
        json!({ "uri": files::uri::of(f), "path": f.to_string_lossy(), "name": files::uri::name(f), "size": size })
    };
    answer(&json!({ "kind": kind, "index": at, "files": shown.iter().map(row).collect::<Vec<_>>() }))
}

/// The viewer opened by itself starts with the last one of the folder of images.
fn newest_picture() -> Option<PathBuf> {
    let files = fs::read_dir(pictures()).ok()?.flatten().map(|f| f.path());
    files.filter(|f| files::kind_of(f) == "image").max_by_key(|f| fs::metadata(f).and_then(|m| m.modified()).ok())
}

fn size(file: &Path) -> Res<i32> {
    let mut first = file.as_os_str().to_owned();
    first.push("[0]");
    let mut c = std::process::Command::new("magick");
    c.args(["identify", "-ping", "-format", "%w %h %[orientation]"]).arg(first);
    c.stdout(Stdio::piped()).stderr(Stdio::null());
    let out = run_for(Duration::from_secs(20), &mut c)?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut words = text.split_whitespace();
    let mut number = || words.next()?.parse::<u32>().ok();
    let (Some(w), Some(h)) = (number(), number()) else { return Err("este archivo no es una imagen".into()) };
    // Taken with the phone on its side.
    let side = ["LeftTop", "RightTop", "RightBottom", "LeftBottom"].contains(&words.next().unwrap_or_default());
    let (w, h) = if side { (h, w) } else { (w, h) };
    answer(&json!({ "width": w, "height": h }))
}

/// The ones that can be written again without losing what makes them special (vectors, movement, layers).
const EDITABLE: [&str; 9] = ["png", "jpg", "jpeg", "webp", "avif", "heic", "heif", "bmp", "tiff"];

fn save(a: Args) -> Res<i32> {
    let file = real(&a.rest[0]);
    let extension = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if !EDITABLE.contains(&extension.as_str()) {
        return Err("este tipo de imagen se puede ver, pero no modificar".into());
    }
    // Only the first page would be left. A photo of a phone may also have several inside, but those are not pages.
    if ["tiff", "webp"].contains(&extension.as_str()) && pages(&file)? > 1 {
        return Err("tiene varias páginas o movimiento, y se perderían: se puede ver, pero no modificar".into());
    }
    let turn: u32 = a.number("--rotate", 0)?;
    if !turn.is_multiple_of(90) || turn >= 360 {
        return Err("el giro tiene que ser de 0, 90, 180 o 270 grados".into());
    }
    let crop = a.value("--crop").map(rectangle).transpose()?;
    let to = if a.flag("--copy") { files::free_name(&file) } else { file.clone() };
    let dir = file.parent().unwrap_or(Path::new("/"));
    let mut temp = files::temporary(dir).into_os_string();
    temp.push(format!(".{extension}"));
    let temp = PathBuf::from(temp);
    // ImageMagick says that the file does not exist when what is missing is permission.
    fs::File::create(&temp).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "no tienes permiso para escribir en esta carpeta".to_owned(),
        _ => fail(&to, e),
    })?;
    // All or nothing: the original is not touched until the new one is whole.
    let done = write_image(&file, &temp, turn, a.flag("--mirror"), crop).and_then(|()| {
        if let Ok(m) = fs::metadata(&file) {
            let _ = fs::set_permissions(&temp, m.permissions());
        }
        fs::rename(&temp, &to).map_err(|e| fail(&to, e))
    });
    if done.is_err() {
        let _ = fs::remove_file(&temp);
    }
    done?;
    println!("{}", files::uri::of(&to));
    Ok(0)
}

fn pages(file: &Path) -> Res<usize> {
    let mut c = std::process::Command::new("magick");
    c.args(["identify", "-ping", "-format", "%p\n"]).arg(file).stdout(Stdio::piped()).stderr(Stdio::null());
    let out = run_for(Duration::from_secs(20), &mut c)?;
    Ok(String::from_utf8_lossy(&out.stdout).lines().count())
}

fn rectangle(text: &str) -> Res<[u32; 4]> {
    let v: Vec<u32> = text.split(',').filter_map(|n| n.trim().parse().ok()).collect();
    match v[..] {
        [x, y, w, h] if w > 0 && h > 0 => Ok([x, y, w, h]),
        _ => Err("el recorte no es válido".into()),
    }
}

fn write_image(from: &Path, to: &Path, turn: u32, mirror: bool, crop: Option<[u32; 4]>) -> Res {
    let mut c = std::process::Command::new("magick");
    // `[0]`: a photo of a phone may bring more pictures inside. The orientation of the camera is applied first.
    let mut first = from.as_os_str().to_owned();
    first.push("[0]");
    c.arg(first).arg("-auto-orient");
    if turn > 0 {
        c.args(["-rotate", &turn.to_string()]);
    }
    if mirror {
        c.arg("-flop");
    }
    if let Some([x, y, w, h]) = crop {
        c.args(["-crop", &format!("{w}x{h}+{x}+{y}"), "+repage"]);
    }
    // So that why it fails can be recognised.
    c.env("LC_ALL", "C.UTF-8");
    c.args(["-quality", "94"]).arg(to).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let done = run_for(Duration::from_secs(120), &mut c)?;
    if done.status.success() && to.is_file() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&done.stderr).to_lowercase();
    Err(match () {
        () if why.contains("no space") => "no queda espacio en el disco".into(),
        () => "no se ha podido guardar la imagen".into(),
    })
}

// ---------------------------------------------------------------- fonts

fn fonts() -> PathBuf {
    data().join("fonts")
}

fn scan(file: &Path) -> Res<(String, String)> {
    let mut c = std::process::Command::new("fc-scan");
    c.args(["-f", "%{family[0]}\t%{style[0]}\n"]).arg(file).stdout(Stdio::piped()).stderr(Stdio::null());
    let out = run_for(Duration::from_secs(10), &mut c)?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let (family, style) = text.lines().next().and_then(|l| l.split_once('\t')).ok_or("este archivo no es una tipografía")?;
    Ok((family.to_owned(), style.to_owned()))
}

fn font(file: &Path) -> Res<i32> {
    let (family, style) = scan(file)?;
    let there = output("fc-list", &[":", "family", "style"]).unwrap_or_default();
    let installed = there.lines().any(|l| {
        let (f, s) = l.split_once(":style=").unwrap_or((l, ""));
        f.split(',').any(|x| x == family) && s.split(',').any(|x| x == style)
    });
    answer(&json!({ "family": family, "style": style, "installed": installed }))
}

fn install_font(file: &Path) -> Res<i32> {
    scan(file)?;
    let dir = fonts();
    fs::create_dir_all(&dir).map_err(|e| fail(&dir, e))?;
    let to = dir.join(file.file_name().ok_or("ese archivo no tiene nombre")?);
    let data = fs::read(file).map_err(|e| fail(file, e))?;
    write(&to, data)?;
    if !quiet_for(Duration::from_secs(60), "fc-cache", &[&dir.to_string_lossy()]) {
        return Err("la tipografía se ha copiado, pero no se ha podido actualizar la lista".into());
    }
    Ok(0)
}

// ---------------------------------------------------------------- calculator

fn calc(a: Args) -> Res<i32> {
    let text = prepare(&a.rest[0]);
    if a.flag("--strict") && !is_sum(&text) {
        return Err("la cuenta no está completa".into());
    }
    // Without the language of the session, or «3.5» would be 35 where the comma is used.
    let mut c = std::process::Command::new("qalc");
    let angle = if a.flag("--degrees") { "angle degrees" } else { "angle radians" };
    c.env("LC_ALL", "C.UTF-8").args(["-t", "-m", "3000", "-s", "precision 12", "-s", angle]);
    c.arg(if text.starts_with('-') { format!("0{text}") } else { text });
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let out = run_for(Duration::from_secs(5), &mut c)?;
    let result = String::from_utf8_lossy(&out.stdout).trim().replace('−', "-");
    let result = result.lines().last().unwrap_or_default().to_owned();
    if a.flag("--strict") && !is_number(&result) {
        return Err(if a.rest[0].contains(['/', '÷']) { "no se puede dividir entre cero" } else { "no tiene solución" }.into());
    }
    println!("{result}");
    Ok(0)
}

/// Signs of the keys, and both decimal marks, as qalc writes them.
fn prepare(text: &str) -> String {
    let mut out = String::new();
    let mut number = String::new();
    let close = |number: &mut String, out: &mut String| {
        let marks = number.matches(['.', ',']).count();
        let last = number.rfind(['.', ',']);
        // «1.234,5»: the last mark is the decimal one, unless the same one is repeated.
        let same = marks > 1 && !(number.contains('.') && number.contains(','));
        for (i, c) in number.char_indices() {
            match c {
                '.' | ',' if Some(i) == last && !same => out.push('.'),
                '.' | ',' => {}
                c => out.push(c),
            }
        }
        number.clear();
    };
    for c in text.trim().chars() {
        if c.is_ascii_digit() || matches!(c, '.' | ',') {
            number.push(c);
            continue;
        }
        close(&mut number, &mut out);
        match c {
            '×' | '·' => out.push('*'),
            '÷' => out.push('/'),
            '−' | '–' => out.push('-'),
            '√' => out.push_str("sqrt"),
            'π' => out.push_str("pi"),
            '²' => out.push_str("^2"),
            c => out.push(c),
        }
    }
    close(&mut number, &mut out);
    // A number after a root needs its parentheses.
    regex::Regex::new(r"sqrt\s*([0-9.]+)").map(|r| r.replace_all(&out, "sqrt($1)").into_owned()).unwrap_or(out)
}

/// Only numbers, operators and the functions of the keys.
fn is_sum(text: &str) -> bool {
    const WORDS: [&str; 13] = ["sqrt", "pi", "e", "sin", "cos", "tan", "asin", "acos", "atan", "ln", "log10", "abs", "mod"];
    let left = regex::Regex::new(r"[a-z]+(?:10)?").map(|r| {
        let known = r.find_iter(text).all(|w| WORDS.contains(&w.as_str()));
        known && text.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || " .+-*/^()!%E".contains(c))
    });
    let end = text.trim_end().chars().last();
    left.unwrap_or(false) && end.is_some_and(|c| c.is_ascii_alphanumeric() || ")!%.".contains(c))
}

fn is_number(text: &str) -> bool {
    let t = text.trim_start_matches('-');
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || ".eE+-".contains(c)) && t.starts_with(|c: char| c.is_ascii_digit())
}

// ---------------------------------------------------------------- camera and recorder

fn takes(what: &str) -> Res<i32> {
    let (dir, folder, name, ending) = match what {
        "photos" => ("pictures", tr("Camera"), tr("Photo"), "jpg"),
        "videos" => ("videos", tr("Camera"), tr("Video"), "mp4"),
        "sounds" => ("music", tr("Recordings"), tr("Recording"), "ogg"),
        _ => return Err(format!("no existe «{what}»")),
    };
    let dir = files::user_dir(dir).unwrap_or_else(home).join(folder);
    fs::create_dir_all(&dir).map_err(|e| fail(&dir, e))?;
    let mut all: Vec<(std::time::SystemTime, PathBuf, u64)> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == ending))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path(), e.metadata().ok()?.len())))
        .collect();
    all.sort_by_key(|x| std::cmp::Reverse(x.0));
    let next = files::free_name(&dir.join(format!("{} {}.{ending}", name, now("%Y-%m-%d %H.%M.%S"))));
    let row = |x: &(std::time::SystemTime, PathBuf, u64)| {
        let when = x.0.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let name = x.1.file_stem().unwrap_or_default().to_string_lossy();
        json!({ "uri": files::uri::of(&x.1), "path": x.1.to_string_lossy(), "name": name, "size": x.2, "when": when })
    };
    let all: Vec<Value> = all.iter().take(500).map(row).collect();
    answer(
        &json!({ "folder": dir.to_string_lossy(), "next": next.to_string_lossy(), "nextUri": files::uri::of(&next), "takes": all }),
    )
}

fn rename(file: &Path, name: &str) -> Res<i32> {
    let name = name.trim();
    let ending = file.extension().unwrap_or_default().to_string_lossy();
    let whole = format!("{name}.{ending}");
    files::check_name(&whole)?;
    let to = file.with_file_name(&whole);
    if name.is_empty() {
        return Err("escribe un nombre".into());
    }
    if to != file {
        files::rename_new(file, &to)?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_are_understood_in_both_ways_of_writing() {
        for (from, to) in [
            ("3,5×2", "3.5*2"),
            ("3.5 ÷ 2", "3.5 / 2"),
            ("1.234,56+1", "1234.56+1"),
            ("1,234,567", "1234567"),
            ("√9", "sqrt(9)"),
            ("√(9+7)", "sqrt(9+7)"),
            ("5²−π", "5^2-pi"),
        ] {
            assert_eq!(prepare(from), to, "{from}");
        }
    }

    #[test]
    fn only_finished_sums_are_solved() {
        for good in ["2+2", "sqrt(9)", "5!", "200*15%", "log10(100)", "pi"] {
            assert!(is_sum(good), "{good}");
        }
        for bad in ["", "2+", "hola", "load x", "2;3", "(", "10 km"] {
            assert!(!is_sum(bad), "{bad}");
        }
        assert!(is_number("-3.5") && is_number("1.2E30") && !is_number("1 / 0") && !is_number("10 B"));
    }

    #[test]
    fn crops() {
        assert_eq!(rectangle("1, 2,3,4"), Ok([1, 2, 3, 4]));
        assert!(rectangle("1,2,0,4").is_err() && rectangle("a").is_err() && rectangle("1,2,3").is_err());
    }
}
