//! Errors are written in Spanish where they happen, and here they are put in the language of the interface,
//! right before the user sees them. Who does not read Spanish gets them in English.
use super::settings::language;

/// `español = English`, with %1 for what changes. The most precise that fits wins.
const ENGLISH: &str = include_str!("errors_en.txt");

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
    let error = plain(error);
    if language().starts_with("es") { error } else { english(&error) }
}

/// `/a/b: No such file or directory (os error 2)` → `/a/b: no existe`.
fn plain(error: &str) -> String {
    let Some((end, words)) = SYSTEM.iter().find(|(end, _)| error.ends_with(end)) else { return error.to_owned() };
    let start = error[..error.len() - end.len()].rfind(": ").map_or(0, |i| i + 2);
    format!("{}{words}", &error[..start])
}

fn english(error: &str) -> String {
    let fits = ENGLISH.lines().filter_map(|line| {
        let (spanish, words) = line.split_once(" = ")?;
        Some((spanish, words, fit(spanish, error)?))
    });
    let Some((spanish, words, parts)) = fits.max_by_key(|(spanish, ..)| spanish.len()) else { return error.to_owned() };
    parts.iter().enumerate().fold(words.to_owned(), |text, (i, part)| {
        // «Where: what went wrong»: what went wrong may be one of these too.
        let part = if spanish == "%1: %2" && i == 1 { english(part) } else { (*part).to_owned() };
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

    #[test]
    fn every_line_is_complete() {
        for line in ENGLISH.lines() {
            let (spanish, words) = line.split_once(" = ").unwrap_or_else(|| panic!("{line}"));
            assert!(!words.is_empty() && spanish.matches('%').count() == words.matches('%').count(), "{line}");
        }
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
