//! Errors are written in Spanish where they happen, and here they are put in the language of the interface,
//! right before the user sees them. English has them all; the other languages, the
//! most frequent ones, and the rest in English.
use super::settings::language;

/// `español = English`, with %1 for what changes. The most precise that fits wins.
const ENGLISH: &str = include_str!("errors/en.txt");

/// The same for other languages, each line with the Spanish of one of `ENGLISH`.
const OTHERS: [(&str, &str); 12] = [
    ("de", include_str!("errors/de.txt")),
    ("fr", include_str!("errors/fr.txt")),
    ("he", include_str!("errors/he.txt")),
    ("id", include_str!("errors/id.txt")),
    ("it", include_str!("errors/it.txt")),
    ("ja", include_str!("errors/ja.txt")),
    ("pt", include_str!("errors/pt.txt")),
    ("ru", include_str!("errors/ru.txt")),
    ("tr", include_str!("errors/tr.txt")),
    ("uk", include_str!("errors/uk.txt")),
    ("vi", include_str!("errors/vi.txt")),
    ("zh", include_str!("errors/zh.txt")),
];

/// What the system answers, which comes in English and with a number.
const SYSTEM: [(&str, &str); 8] = [
    ("(os error 1)", "el sistema no lo ha permitido"),
    ("(os error 2)", "no existe"),
    ("(os error 5)", "el disco no responde"),
    ("(os error 13)", "no tienes permiso"),
    ("(os error 16)", "está en uso"),
    ("(os error 17)", "ya existe"),
    ("(os error 28)", "no queda espacio en el disco"),
    ("(os error 30)", "el disco es de solo lectura"),
];

/// The error as the user should read it.
pub fn readable(error: &str) -> String {
    let (error, language) = (plain(error), language());
    match language.split('_').next() {
        Some("es") => error,
        code => translate(&error, OTHERS.iter().find(|(l, _)| Some(*l) == code).map_or("", |(_, words)| words)),
    }
}

/// `/a/b: No such file or directory (os error 2)` → `/a/b: no existe`.
fn plain(error: &str) -> String {
    let Some((end, words)) = SYSTEM.iter().find(|(end, _)| error.ends_with(end)) else { return error.to_owned() };
    let start = error[..error.len() - end.len()].rfind(": ").map_or(0, |i| i + 2);
    format!("{}{words}", &error[..start])
}

/// In the language of `others`, and in English if it is not there.
fn translate(error: &str, others: &str) -> String {
    let fits = ENGLISH
        .lines()
        .filter_map(|l| l.split_once(" = "))
        .filter_map(|(spanish, words)| Some((spanish, words, fit(spanish, error)?)));
    let Some((spanish, words, parts)) = fits.max_by_key(|(spanish, ..)| spanish.len()) else { return error.to_owned() };
    let words = others.lines().filter_map(|l| l.split_once(" = ")).find(|l| l.0 == spanish).map_or(words, |l| l.1);
    parts.iter().enumerate().fold(words.to_owned(), |text, (i, part)| {
        // «Where: what went wrong»: what went wrong may be one of these too.
        let last = spanish.ends_with(&format!(": %{}", i + 1)) && part.len() < error.len();
        let part = if last { translate(part, others) } else { (*part).to_owned() };
        text.replace(&format!("%{}", i + 1), &part)
    })
}

/// What is in the place of each %1, %2… if the text has that shape.
fn fit<'a>(shape: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let mut fixed = shape.split('%').enumerate().map(|(i, s)| if i == 0 { s } else { &s[1..] });
    let mut rest = text.strip_prefix(fixed.next()?)?;
    let mut parts = vec![];
    let mut fixed = fixed.peekable();
    while let Some(next) = fixed.next() {
        let at = if fixed.peek().is_none() { rest.ends_with(next).then(|| rest.len() - next.len())? } else { rest.find(next)? };
        parts.push(&rest[..at]);
        rest = &rest[at + next.len()..];
    }
    rest.is_empty().then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn english(error: &str) -> String {
        translate(error, "")
    }

    #[test]
    fn every_line_is_complete() {
        for (lang, table) in [("en", ENGLISH)].into_iter().chain(OTHERS) {
            for line in table.lines() {
                let (spanish, words) = line.split_once(" = ").unwrap_or_else(|| panic!("{lang}: {line}"));
                let marks = |t: &str| (1..=9).map(|n| t.matches(&format!("%{n}")).count()).collect::<Vec<_>>();
                assert!(!words.is_empty() && marks(spanish) == marks(words), "{lang}: {line}");
                let known = ENGLISH.lines().any(|l| l.split_once(" = ").is_some_and(|l| l.0 == spanish));
                assert!(known, "{lang}: «{spanish}» ya no está en errors/en.txt");
            }
        }
    }

    #[test]
    fn errors_in_other_languages() {
        let de = OTHERS[0].1;
        assert_eq!(
            translate("no se pudo crear «a»: no tienes permiso", de),
            "„a“ konnte nicht erstellt werden: du hast keine Berechtigung"
        );
        assert_eq!(translate("falta la clave de Gemini", de), "the Gemini key is missing");
        assert_eq!(translate("Something else", de), "Something else");
    }

    #[test]
    fn errors_in_english() {
        assert_eq!(english("no se ha dado permiso para hacer el cambio"), "permission to make the change was not given");
        assert_eq!(english("ya existe la cuenta perez"), "the account perez already exists");
        assert_eq!(english("Virtual-1 no admite 800×600 a 60 Hz"), "Virtual-1 does not support 800×600 at 60 Hz");
        assert_eq!(english("/tmp/a: b: no tienes permiso"), "/tmp/a: b: you do not have permission");
        assert_eq!(english("ya existe algo llamado «fotos»"), "there is already something called “fotos”");
        assert_eq!(english("Something else"), "Something else");
    }

    #[test]
    fn system_errors_without_numbers() {
        assert_eq!(plain("/a/b: No such file or directory (os error 2)"), "/a/b: no existe");
        assert_eq!(plain("Permission denied (os error 13)"), "no tienes permiso");
        assert_eq!(plain("no existe (os error 99)"), "no existe (os error 99)");
    }
}
