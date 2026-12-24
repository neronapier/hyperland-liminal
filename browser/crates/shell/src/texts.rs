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
        "Uso: liminal-browser [--consola] [dirección o archivo]\n     liminal-browser --captura salida.png [--ancho N] [--alto N] [--escala N] [--oscuro] dirección o archivo",
        "Usage: liminal-browser [--consola] [address or file]\n       liminal-browser --captura out.png [--ancho WIDTH] [--alto HEIGHT] [--escala SCALE] [--oscuro] address or file";
    Visible: "Se ve", "Visible";
    Loaded: "Cargada", "Loaded";
    BadOption: "Opción desconocida o sin su valor", "Unknown option, or its value is missing";
    BadAddress: "No es una dirección ni un archivo", "Not an address or a file";
    NewTab: "Pestaña nueva", "New tab";
    CloseTab: "Cerrar pestaña", "Close tab";
    ReopenTab: "Volver a abrir la pestaña cerrada", "Reopen closed tab";
    Back: "Atrás", "Back";
    Forward: "Adelante", "Forward";
    Reload: "Volver a cargar", "Reload";
    Stop: "Detener", "Stop";
    AddressHint: "Busca o escribe una dirección", "Search or enter an address";
    SearchFor: "Buscar «{}»", "Search for “{}”";
    GoTo: "Ir a {}", "Go to {}";
    Bookmark: "Guardar en marcadores", "Bookmark this page";
    Unbookmark: "Quitar de marcadores", "Remove bookmark";
    Bookmarks: "Marcadores", "Bookmarks";
    History: "Historial", "History";
    NotSent: "No se ha enviado nada", "Nothing was sent";
    PickFile: "Elegir un archivo para {}", "Choose a file for {}";
    PickFiles: "Elegir archivos para {}", "Choose files for {}";
    FilesAsked: "Los que pide la página", "Requested by the page";
    FilesAny: "Todos los archivos", "All files";
    NoFiles: "No se pudo leer lo que elegiste. Cada vez se pueden enviar hasta 100 MB.", "What you chose could not be read. Up to 100 MB can be sent at a time.";
    NoPicker: "No se pudo abrir la ventana para elegir archivos.", "The window to choose files could not be opened.";
    Downloads: "Descargas", "Downloads";
    Menu: "Menú", "Menu";
    FindInPage: "Buscar en la página", "Find in page";
    NoMatches: "Sin resultados", "No matches";
    MatchOf: "{} de {}", "{} of {}";
    Previous: "Anterior", "Previous";
    Next: "Siguiente", "Next";
    Close: "Cerrar", "Close";
    Zoom: "Tamaño", "Zoom";
    ZoomIn: "Aumentar", "Zoom in";
    ZoomOut: "Reducir", "Zoom out";
    ClearData: "Borrar datos de navegación…", "Clear browsing data…";
    ClearAsk: "¿Borrar el historial, las cookies y los archivos guardados?", "Clear history, cookies and stored files?";
    ClearHelp: "Se cerrarán tus sesiones en los sitios. Los marcadores y las descargas se quedan.", "You will be signed out of sites. Bookmarks and downloads stay.";
    Clear: "Borrar", "Clear";
    Cancel: "Cancelar", "Cancel";
    Accept: "Aceptar", "OK";
    Quit: "Salir", "Quit";
    Notice: "Versión en pruebas: no escribas contraseñas importantes. Tu navegador sigue siendo Firefox.", "Test version: do not type important passwords. Your browser is still Firefox.";
    Secure: "Conexión segura", "Secure connection";
    SecureHelp: "Nadie más puede leer lo que envías a {}.", "No one else can read what you send to {}.";
    NotSecure: "Conexión no segura", "Not secure";
    NotSecureShort: "No segura", "Not secure";
    NotSecureHelp: "Otras personas podrían leer lo que envías a {}. No escribas contraseñas ni datos de pago.", "Others could read what you send to {}. Do not type passwords or payment details.";
    LocalPage: "Página de este equipo", "Page of this computer";
    LocalHelp: "No viene de internet.", "It does not come from the internet.";
    OwnPage: "Página de Liminal Browser", "Liminal Browser page";
    Issuer: "Certificado de {}", "Certificate by {}";
    RevokedUntil: "No está entre los certificados anulados que se conocían el {}", "It is not among the certificates known to be revoked on {}";
    RevokedOld: "La lista de certificados anulados es del {}. Actualiza el sistema para tener la última", "The list of revoked certificates is from {}. Update the system to get the latest";
    RevokedNone: "No se sabe si lo han anulado: falta el paquete liminal-browser-datos", "It is not known whether it has been revoked: the package liminal-browser-datos is missing";
    ValidUntil: "Válido hasta el {}", "Valid until {}";
    SiteSays: "{} dice", "{} says";
    OpenLinkTab: "Abrir en una pestaña nueva", "Open in new tab";
    CopyLink: "Copiar la dirección del enlace", "Copy link address";
    SaveLink: "Guardar el enlace", "Save link";
    OpenImage: "Abrir la imagen en una pestaña", "Open image in new tab";
    SaveImage: "Guardar la imagen", "Save image";
    CopyImage: "Copiar la dirección de la imagen", "Copy image address";
    OpenPlayer: "Abrir en el reproductor", "Open in player";
    CopyVideo: "Copiar la dirección del vídeo", "Copy video address";
    Undo: "Deshacer", "Undo";
    Redo: "Rehacer", "Redo";
    Cut: "Cortar", "Cut";
    Copy: "Copiar", "Copy";
    Paste: "Pegar", "Paste";
    Delete: "Eliminar", "Delete";
    SelectAll: "Seleccionar todo", "Select all";
    SearchSelection: "Buscar «{}»", "Search for “{}”";
    Crashed: "Esta página se cerró", "This page closed";
    CrashedHelp: "Tuvo un fallo o usó demasiada memoria. Las demás pestañas siguen igual.", "It failed or used too much memory. The other tabs are fine.";
    NotFound: "El sitio no tiene esta página", "The site does not have this page";
    NotFoundHelp: "Puede que la hayan movido o borrado (error {}).", "It may have been moved or deleted (error {}).";
    Forbidden: "El sitio no te deja ver esta página", "The site does not let you see this page";
    ForbiddenHelp: "Quizá tengas que iniciar sesión (error {}).", "You may have to sign in (error {}).";
    SiteFailed: "El sitio tuvo un fallo", "The site had a failure";
    SiteFailedHelp: "Prueba dentro de un rato (error {}).", "Try again in a while (error {}).";
    TryAgain: "Volver a intentarlo", "Try again";
    CannotStart: "No se pudo abrir la página en su propio proceso aislado", "The page could not be opened in its own isolated process";
    NoDownloads: "Aquí verás lo que descargues.", "What you download will show here.";
    AllDownloads: "Ver todas", "See all";
    OpenFolder: "Abrir la carpeta", "Open folder";
    DownloadDone: "Descargado", "Downloaded";
    DownloadStopped: "Cancelado", "Cancelled";
    DownloadOf: "{} de {}", "{} of {}";
    HomeTitle: "Pestaña nueva", "New tab";
    Frequent: "Lo que más visitas", "Most visited";
    NoHistory: "Aquí verás las páginas que visites.", "The pages you visit will show here.";
    NoHistoryFound: "Nada coincide con «{}».", "Nothing matches “{}”.";
    SearchHistory: "Buscar en el historial", "Search history";
    Search: "Buscar", "Search";
    Forget: "Olvidar", "Forget";
    Remove: "Quitar", "Remove";
    NoBookmarks: "Aún no hay marcadores. Guarda una página con la estrella de la barra o con Ctrl+D.", "No bookmarks yet. Save a page with the star in the bar or with Ctrl+D.";
    Today: "Hoy", "Today";
    Yesterday: "Ayer", "Yesterday";
    Loading: "Cargando", "Loading";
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

/// With each `{}` changed for its value, in order.
pub fn with(key: T, values: &[&str]) -> String {
    let mut out = String::new();
    let mut values = values.iter();
    for (i, piece) in t(key).split("{}").enumerate() {
        if i > 0 {
            out += values.next().unwrap_or(&"");
        }
        out += piece;
    }
    out
}

const MONTHS: [(&str, &str); 12] = [
    ("enero", "January"),
    ("febrero", "February"),
    ("marzo", "March"),
    ("abril", "April"),
    ("mayo", "May"),
    ("junio", "June"),
    ("julio", "July"),
    ("agosto", "August"),
    ("septiembre", "September"),
    ("octubre", "October"),
    ("noviembre", "November"),
    ("diciembre", "December"),
];

/// Year, month and day of a number of days since 1970, by the algorithm of Howard Hinnant.
fn civil(days: i64) -> (i64, usize, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        yoe + era * 400 + i64::from(month <= 2),
        month as usize,
        doy - (153 * mp + 2) / 5 + 1,
    )
}

/// From seconds since 1970.
pub fn date(seconds: i64) -> String {
    let (y, m, d) = civil(seconds.div_euclid(86_400));
    let month = pick(MONTHS[m - 1]);
    if language() == "es" {
        format!("{d} de {month} de {y}")
    } else {
        format!("{month} {d}, {y}")
    }
}

pub fn size(bytes: u64) -> String {
    let units = ["B", "kB", "MB", "GB", "TB"];
    let (mut n, mut u) = (bytes as f64, 0);
    while n >= 999.5 && u + 1 < units.len() {
        n /= 1000.0;
        u += 1;
    }
    let text = if u == 0 || n >= 99.5 {
        format!("{n:.0}")
    } else {
        format!("{n:.1}")
    };
    let text = if language() == "es" {
        text.replace('.', ",")
    } else {
        text
    };
    format!("{text} {}", units[u])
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
        Error::NamesSilent => (
            ("No se encuentra el servidor", "The server cannot be found"),
            (
                "El servicio de nombres (DNS) de tu red no contesta, así que no se puede saber dónde está este sitio. Revisa la conexión o vuelve a intentarlo en un momento.",
                "The name service (DNS) of your network does not answer, so there is no way to know where this site is. Check the connection or try again in a moment.",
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
        Error::Unpack => (
            ("La página no se pudo leer", "The page could not be read"),
            (
                "Lo que se encarga de descomprimirla se cerró. Vuelve a intentarlo.",
                "The part that unpacks it closed. Try again.",
            ),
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
                Blocked::LocalNetwork
                | Blocked::Framing
                | Blocked::MixedContent
                | Blocked::Csp
                | Blocked::Cors => (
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
    fn dates_and_sizes() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_445), (2025, 12, 23));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(
            (size(999), size(1_250_000).replace(',', ".")),
            ("999 B".into(), "1.2 MB".into())
        );
        assert_eq!(with(T::MatchOf, &["1", "3"]).matches(['1', '3']).count(), 2);
    }

    #[test]
    fn all_texts_are_in_both_languages() {
        for k in T::ALL {
            let (es, en) = k.pair();
            assert!(!es.trim().is_empty() && !en.trim().is_empty(), "{k:?}");
            assert_eq!(es.matches("{}").count(), en.matches("{}").count(), "{k:?}");
        }
    }
}
