//! What the person reads, in the two languages.
use lb_net::{Blocked, CertificateProblem as Problem, Error};
use std::sync::OnceLock;

macro_rules! texts {
    ($($key:ident: $es:literal, $en:literal;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum T { $($key),* }
        impl T {
            pub const ALL: &[Self] = &[$(Self::$key),*];
            pub fn pair(self) -> (&'static str, &'static str) {
                match self { $(Self::$key => ($es, $en)),* }
            }
        }
    };
}

texts! {
    Usage:
        "Uso: liminal-browser [dirección o archivo]\n     liminal-browser --captura salida.png [--ancho N] [--alto N] [--escala N] [--oscuro] dirección o archivo",
        "Usage: liminal-browser [address or file]\n       liminal-browser --captura out.png [--ancho WIDTH] [--alto HEIGHT] [--escala SCALE] [--oscuro] address or file";
    BadOption: "Opción desconocida o sin su valor", "Unknown option, or its value is missing";
    BadAddress: "No es una dirección ni un archivo", "Not an address or a file";
    Blank: "La página no llegó a mostrarse", "The page was never shown";
    Slow: "La página no terminó de cargar a tiempo; la imagen es de lo que había", "The page did not finish loading in time; the image is of what there was";
}

/// `es` or `en`: Spanish if the system is, and English for the rest.
pub fn language() -> &'static str {
    static L: OnceLock<&str> = OnceLock::new();
    L.get_or_init(|| {
        let v = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|v| std::env::var(v).ok())
            .find(|v| !v.is_empty())
            .unwrap_or_default();
        if v.starts_with("es") { "es" } else { "en" }
    })
}

pub fn t(key: T) -> &'static str {
    pick(key.pair())
}

fn pick(pair: (&'static str, &'static str)) -> &'static str {
    if language() == "es" { pair.0 } else { pair.1 }
}

/// What has happened and what can be done about it.
pub fn error(e: &Error) -> (&'static str, &'static str) {
    let (title, help) = match e {
        Error::InvalidUrl => (
            ("Esta dirección no es válida", "This address is not valid"),
            (
                "Revisa que esté bien escrita.",
                "Check that it is spelled correctly.",
            ),
        ),
        Error::NameNotFound => (
            ("No se encuentra este sitio", "This site cannot be found"),
            (
                "Ningún servidor responde a ese nombre. Revisa que la dirección esté bien escrita.",
                "No server answers to that name. Check that the address is spelled correctly.",
            ),
        ),
        Error::Offline => (
            ("No hay conexión", "There is no connection"),
            (
                "Revisa la red y vuelve a intentarlo.",
                "Check the network and try again.",
            ),
        ),
        Error::Refused => (
            (
                "El sitio rechazó la conexión",
                "The site refused the connection",
            ),
            (
                "Puede estar apagado o en mantenimiento.",
                "It may be down or under maintenance.",
            ),
        ),
        Error::Timeout => (
            ("El sitio tarda demasiado", "The site is taking too long"),
            (
                "Vuelve a intentarlo dentro de un momento.",
                "Try again in a moment.",
            ),
        ),
        Error::ConnectionLost => (
            ("Se cortó la conexión", "The connection was lost"),
            (
                "La página no llegó entera. Vuelve a intentarlo.",
                "The page did not arrive whole. Try again.",
            ),
        ),
        Error::Certificate(p) => (
            ("La conexión no es segura", "The connection is not secure"),
            match p {
                Problem::Expired => (
                    "El certificado del sitio caducó. No se ha enviado nada.",
                    "The certificate of the site has expired. Nothing was sent.",
                ),
                Problem::NotYetValid => (
                    "El certificado aún no es válido. Revisa la fecha y la hora del equipo. No se ha enviado nada.",
                    "The certificate is not valid yet. Check the date and time of this computer. Nothing was sent.",
                ),
                Problem::WrongName => (
                    "El certificado es de otro sitio: puede que alguien se haga pasar por este. No se ha enviado nada.",
                    "The certificate belongs to another site: someone may be impersonating this one. Nothing was sent.",
                ),
                Problem::Revoked => (
                    "El certificado del sitio fue anulado. No se ha enviado nada.",
                    "The certificate of the site was revoked. Nothing was sent.",
                ),
                Problem::UnknownIssuer | Problem::Other => (
                    "No se puede comprobar quién es este sitio. No se ha enviado nada.",
                    "There is no way to verify who this site is. Nothing was sent.",
                ),
            },
        ),
        Error::Tls => (
            (
                "No se pudo cifrar la conexión",
                "The connection could not be encrypted",
            ),
            (
                "El sitio usa un cifrado antiguo o defectuoso. No se ha enviado nada.",
                "The site uses old or faulty encryption. Nothing was sent.",
            ),
        ),
        Error::Protocol => (
            (
                "El sitio respondió algo que no se entiende",
                "The site gave an answer that makes no sense",
            ),
            ("Es un fallo del sitio.", "It is a fault of the site."),
        ),
        Error::TooBig => (
            ("La página es demasiado grande", "The page is too big"),
            (
                "Puedes guardarla en lugar de abrirla.",
                "You can save it instead of opening it.",
            ),
        ),
        Error::TooManyRedirects => (
            ("El sitio da vueltas sin fin", "The site keeps redirecting"),
            (
                "Cada dirección lleva a otra. Borrar los datos del sitio puede ayudar.",
                "Each address leads to another. Clearing the data of the site may help.",
            ),
        ),
        Error::Blocked(b) => (
            ("Se bloqueó esta página", "This page was blocked"),
            match b {
                Blocked::BadPort => (
                    "El puerto está reservado para otros servicios.",
                    "The port is reserved for other services.",
                ),
                Blocked::FileAccess => (
                    "Una página de internet no puede abrir archivos del equipo.",
                    "A page from the internet cannot open files of this computer.",
                ),
                Blocked::Scheme => (
                    "Liminal Browser no sabe abrir este tipo de dirección.",
                    "Liminal Browser cannot open this kind of address.",
                ),
                Blocked::MixedContent | Blocked::Csp | Blocked::Cors => (
                    "Lo impiden las normas de seguridad.",
                    "Security rules do not allow it.",
                ),
            },
        ),
        Error::FileNotFound => (
            ("El archivo no existe", "The file does not exist"),
            (
                "Puede que se haya movido o borrado.",
                "It may have been moved or deleted.",
            ),
        ),
        Error::FileDenied => (
            (
                "No tienes permiso para leer este archivo",
                "You are not allowed to read this file",
            ),
            ("Pide permiso a su dueño.", "Ask its owner for permission."),
        ),
        Error::NotCached => (
            (
                "Esta página ya no está guardada",
                "This page is no longer stored",
            ),
            ("Vuelve a cargarla.", "Load it again."),
        ),
        Error::Cancelled => (
            ("Se detuvo la carga", "Loading was stopped"),
            (
                "Vuelve a cargar la página cuando quieras.",
                "Reload the page whenever you want.",
            ),
        ),
    };
    (pick(title), pick(help))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_texts_are_in_both_languages() {
        for k in T::ALL {
            let (es, en) = k.pair();
            assert!(!es.trim().is_empty() && !en.trim().is_empty(), "{k:?}");
            assert_eq!(es.matches("{}").count(), en.matches("{}").count(), "{k:?}");
        }
    }
}
