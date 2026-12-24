//! The pages of the browser itself. They are HTML like any other, without scripts, in their own closed process.
use crate::{
    downloads::{Download, Status},
    profile::{Profile, Visit, now, plain, short},
    service::text as e,
    texts::{self, T, t, with},
    theme::Theme,
};
use lb_gfx::Color;
use lb_net::{Error, Url, url::encode_component};

pub const HOME: &str = "liminal:nueva";
pub const HISTORY: &str = "liminal:historial";
pub const BOOKMARKS: &str = "liminal:marcadores";
pub const DOWNLOADS: &str = "liminal:descargas";

fn hex(c: Color) -> String {
    let b = |v: f32| (v * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
}

fn page(theme: &Theme, title: &str, body: &str) -> String {
    let (ink, soft, edge, bar, field) = (
        hex(theme.ink),
        hex(theme.soft),
        hex(theme.edge),
        hex(theme.bar),
        hex(theme.field),
    );
    let (accent, on_accent) = (hex(theme.accent), hex(theme.on_accent));
    let scheme = if theme.dark { "dark" } else { "light" };
    let lang = texts::language();
    format!(
        "<!doctype html><html lang={lang}><meta charset=utf-8><title>{title}</title><style>\
         :root{{color-scheme:{scheme}}}\
         body{{margin:0;background:{bar};color:{ink};font:15px/1.5 \"Google Sans Flex\",system-ui,sans-serif}}\
         main{{max-width:720px;margin:0 auto;padding:48px 24px 64px}}\
         h1{{font-size:28px;line-height:1.25;font-weight:600;margin:0 0 8px}}\
         h2{{font-size:16px;font-weight:600;margin:36px 0 8px}}\
         p{{margin:0 0 16px;max-width:65ch}}.soft{{color:{soft}}}\
         a{{color:{ink};text-decoration:none}}a:hover b{{text-decoration:underline}}\
         a:focus-visible,button:focus-visible,input:focus-visible{{outline:2px solid {accent};outline-offset:2px}}\
         ul{{list-style:none;margin:0;padding:0}}li{{display:flex;align-items:center;gap:12px;border-top:1px solid {edge}}}\
         li>a:first-child{{flex:1;min-width:0;padding:10px 0}}li b{{font-weight:500}}\
         li b,li small{{display:block;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}}\
         small{{font-size:13px;color:{soft}}}\
         .do{{padding:6px 10px;border-radius:8px;color:{soft};font-size:13px}}.do:hover{{background:{field};color:{ink}}}\
         .main,button{{display:inline-block;background:{accent};color:{on_accent};border:0;border-radius:10px;padding:9px 16px;\
         font:inherit;font-weight:500}}\
         form{{display:flex;gap:8px;margin:16px 0 0}}\
         input{{flex:1;min-width:0;font:inherit;color:{ink};background:{field};border:1px solid {edge};border-radius:10px;padding:8px 12px}}\
         </style><main>{body}</main></html>",
        title = e(title),
    )
}

fn item(url: &str, title: &str, action: Option<(T, &str)>) -> String {
    let title = if title.trim().is_empty() {
        short(url)
    } else {
        title
    };
    let action = action.map_or(String::new(), |(text, name)| {
        format!(
            "<a class=do href=\"liminal:{name}?u={}\" aria-label=\"{} {}\">{}</a>",
            encode_component(url),
            t(text),
            e(title),
            t(text)
        )
    });
    format!(
        "<li><a href=\"{}\"><b>{}</b><small>{}</small></a>{action}</li>",
        e(url),
        e(title),
        e(short(url))
    )
}

pub fn home(theme: &Theme, p: &Profile) -> String {
    let mut body = format!("<h1>Liminal Browser</h1><p class=soft>{}</p>", t(T::Notice));
    if !p.bookmarks.is_empty() {
        body += &format!("<h2>{}</h2><ul>", t(T::Bookmarks));
        body.extend(p.bookmarks.iter().take(8).map(|(u, t)| item(u, t, None)));
        body += "</ul>";
    }
    let often = p.frequent(8);
    if !often.is_empty() {
        body += &format!("<h2>{}</h2><ul>", t(T::Frequent));
        body.extend(often.iter().map(|v| item(&v.url, &v.title, None)));
        body += "</ul>";
    }
    page(theme, t(T::HomeTitle), &body)
}

pub fn bookmarks(theme: &Theme, p: &Profile) -> String {
    let list: String = p
        .bookmarks
        .iter()
        .map(|(u, t)| item(u, t, Some((T::Remove, "quitar-marcador"))))
        .collect();
    let body = if list.is_empty() {
        format!("<p class=soft>{}</p>", t(T::NoBookmarks))
    } else {
        format!("<ul>{list}</ul>")
    };
    page(
        theme,
        t(T::Bookmarks),
        &format!("<h1>{}</h1>{body}", t(T::Bookmarks)),
    )
}

pub fn history(theme: &Theme, p: &Profile, search: &str) -> String {
    let words: Vec<String> = plain(search).split_whitespace().map(Into::into).collect();
    let found: Vec<&Visit> = p
        .visits
        .iter()
        .rev()
        .filter(|v| {
            let all = plain(&format!("{} {}", v.url, v.title));
            words.iter().all(|w| all.contains(w.as_str()))
        })
        .take(500)
        .collect();
    let mut body = format!("<h1>{}</h1>", t(T::History));
    if !p.visits.is_empty() {
        body += &format!(
            "<form action=\"{HISTORY}\"><input name=q aria-label=\"{0}\" placeholder=\"{0}\" value=\"{1}\">\
             <button>{2}</button></form>",
            t(T::SearchHistory),
            e(search),
            t(T::Search)
        );
    }
    if found.is_empty() {
        let text = if words.is_empty() {
            t(T::NoHistory).into()
        } else {
            with(T::NoHistoryFound, &[search])
        };
        body += &format!("<p class=soft style=\"margin-top:24px\">{}</p>", e(&text));
    }
    let today = now() / 86_400;
    let mut last = None;
    for v in found {
        let day = v.time / 86_400;
        if last != Some(day) {
            let name = match today - day {
                0 => t(T::Today).into(),
                1 => t(T::Yesterday).into(),
                _ => texts::date(v.time),
            };
            body += &format!(
                "{}<h2>{name}</h2><ul>",
                if last.is_some() { "</ul>" } else { "" }
            );
            last = Some(day);
        }
        body += &item(&v.url, &v.title, Some((T::Forget, "olvidar")));
    }
    page(theme, t(T::History), &body)
}

pub fn status(d: &Download) -> String {
    match (&d.status, d.total) {
        (Status::Running, Some(total)) => {
            with(T::DownloadOf, &[&texts::size(d.got), &texts::size(total)])
        }
        (Status::Running, None) => texts::size(d.got),
        (Status::Done, _) => format!("{}, {}", t(T::DownloadDone), texts::size(d.got)),
        (Status::Stopped, _) => t(T::DownloadStopped).into(),
        (Status::Failed(e), _) => e.clone(),
    }
}

pub fn downloads(theme: &Theme, all: &[Download]) -> String {
    let list: String = all
        .iter()
        .rev()
        .map(|d| {
            format!(
                "<li><a><b>{}</b><small>{}</small></a></li>",
                e(&d.name),
                e(&status(d))
            )
        })
        .collect();
    let body = if list.is_empty() {
        format!("<p class=soft>{}</p>", t(T::NoDownloads))
    } else {
        format!(
            "<p><a class=main href=\"liminal:carpeta\">{}</a></p><ul>{list}</ul>",
            t(T::OpenFolder)
        )
    };
    page(
        theme,
        t(T::Downloads),
        &format!("<h1>{}</h1>{body}", t(T::Downloads)),
    )
}

pub fn failure(theme: &Theme, url: &Url, error: &Error) -> String {
    let (title, help) = texts::error(error);
    notice(theme, url, title, help)
}

/// An error of the site without a page that explains it.
pub fn refused(theme: &Theme, url: &Url, status: u16) -> String {
    let (title, help) = match status {
        404 | 410 => (T::NotFound, T::NotFoundHelp),
        401 | 403 => (T::Forbidden, T::ForbiddenHelp),
        _ => (T::SiteFailed, T::SiteFailedHelp),
    };
    notice(theme, url, t(title), &with(help, &[&status.to_string()]))
}

fn notice(theme: &Theme, url: &Url, title: &str, help: &str) -> String {
    let again = match url.scheme() {
        "http" | "https" | "file" => {
            format!(
                "<p><a class=main href=\"{}\">{}</a></p>",
                e(&url.to_string()),
                t(T::TryAgain)
            )
        }
        _ => String::new(),
    };
    let body = format!(
        "<h1>{title}</h1><p>{help}</p><p class=soft style=\"overflow-wrap:anywhere\">{}</p>{again}",
        e(short(&url.without_credentials().to_string()))
    );
    page(theme, title, &body)
}
