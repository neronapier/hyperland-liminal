//! Pages, pictures and fonts that nobody wrote: pieces of real ones joined, repeated and broken at random. Nothing may take
//! the program down nor make it think for long. `SEGUNDOS=600 SEMILLA=1000000` looks for longer and in another place.
use lb_page::{images, protocol::ToPage, wire::Blob};
use lb_shell::{
    capture::{Options, Session},
    service::{Service, own_page},
};
use lb_text::{FaceInfo, Fonts, Generic, Query};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

/// SplitMix64: the same seed gives the same page in any computer.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn word<'a>(&mut self, all: &'a str) -> &'a str {
        let n = self.below(all.split(' ').count());
        all.split(' ').nth(n).unwrap_or_default()
    }
    fn of<'a, T: ?Sized>(&mut self, all: &[&'a T]) -> &'a T {
        all[self.below(all.len())]
    }
}

/// Far from what they take, for the computers of GitHub: a cost that shoots up does not stop at this either.
const LIMIT: Duration = Duration::from_secs(30);
const NUMBERS: &str = "0 1 -1 0.5 3 7 50 100 -100 1000 65536 1e9 -1e9 1e30 -1e38 1e-30 2147483647 4294967296 99999999999999999999 \
    NaN .";
const UNITS: &str = "px % em rem vw vh ch fr deg s ms cqw pt";
const NAMES: &str = "div p span table tr td tbody caption colgroup col ul li button input select option textarea fieldset legend \
    details summary img svg g path rect circle use symbol defs clipPath mask pattern linearGradient stop text \
    tspan foreignObject filter feGaussianBlur marker canvas iframe template slot b i a ruby rt math video \
    marquee dialog progress meter br hr wbr pre h1 form label center frameset body html image";
const ATTRIBUTES: &str = "id class style width height viewBox d transform href xlink:href fill stroke stroke-width stroke-dasharray x \
    y r rx cx points offset colspan rowspan span size rows cols value type dir lang hidden clip-path \
    patternUnits gradientTransform preserveAspectRatio marker-end border cellpadding src srcset sizes media \
    start open slot font-size text-anchor stdDeviation";
const PROPERTIES: &str = "display position float clear width height min-width max-width min-height max-height margin padding border \
    border-width border-radius border-image outline grid-template-columns grid-template-rows grid-area \
    grid-column grid-auto-flow grid flex flex-flow flex-basis gap order columns column-width column-count \
    column-span font font-size line-height letter-spacing word-spacing text-indent white-space writing-mode \
    direction vertical-align text-align text-overflow text-decoration text-shadow box-shadow background \
    background-size background-position transform transform-origin perspective filter backdrop-filter clip-path \
    mask opacity overflow contain container-type content counter-increment counter-reset animation transition \
    z-index aspect-ratio object-fit inset top left zoom --a --b color aspect-ratio tab-size hyphens \
    shape-outside stroke-dasharray";
const WORDS: &str = "none block inline inline-block flex inline-flex grid inline-grid table table-cell table-row contents \
    list-item flow-root absolute relative fixed sticky left right both auto inherit initial unset revert \
    min-content max-content fit-content hidden scroll visible nowrap wrap column row vertical-rl rtl pre-wrap \
    break-spaces center stretch baseline space-between solid dashed double red currentColor transparent size \
    inline-size strict dense subgrid all infinite a b var(--a) var(--b) \"x\" counter(a) attr(id) url(#a) #f0f8 \
    / , !important";
const FUNCTIONS: &str = "calc min max clamp repeat minmax fit-content translate scale rotate matrix matrix3d perspective skew blur \
    drop-shadow brightness linear-gradient radial-gradient conic-gradient repeating-linear-gradient \
    repeating-radial-gradient polygon circle inset path rgb hsl oklch color-mix var steps cubic-bezier env sin \
    pow mod round";
const SELECTORS: &[&str] = &[
    "*",
    "#a",
    ".a",
    "div",
    "p",
    "span",
    ":hover",
    ":not(",
    ":is(",
    ":has(",
    ":where(",
    ":nth-child(2n+1",
    ":nth-last-of-type(-n+3",
    ")",
    ")",
    ">",
    "+",
    "~",
    " ",
    ",",
    "::before",
    "::after",
    "::first-line",
    "::first-letter",
    "::marker",
    ":root",
    ":host",
    "[id]",
    "[class~=a i]",
    ":empty",
    "&",
    "||",
];
const SCRIPTS: &[&str] = &[
    "const d = document, b = d.body || d.documentElement;",
    "let e = [...d.querySelectorAll('*')];",
    "e.forEach((x, i) => i % 3 || b.append(x));",
    "e.reverse().forEach(x => { try { b.prepend(x) } catch {} });",
    "for (const x of e) x.style.cssText = e[0].getAttribute('style');",
    "b.innerHTML += b.innerHTML;",
    "for (const x of e.slice(0, 9)) x.replaceWith(...x.childNodes);",
    "const c = d.createElement('canvas'); c.width = 99; c.height = 1e9; b.append(c); const g = c.getContext('2d');",
    "const k = d.createElement('canvas').getContext('2d'); k.scale(1e9, -1e-9); k.arc(1, 1, 1e30, 0, 1e30); k.fill(); k.stroke();",
    "k.setLineDash([1e-9, 1e9]); k.lineWidth = 1e30; k.bezierCurveTo(1e38, NaN, -1e38, 1, 1, 1); k.stroke(); k.getImageData(-5, -5, 9, 9);",
    "e.map(x => [x.offsetWidth, x.getBoundingClientRect().x, x.scrollHeight, getComputedStyle(x).width]);",
    "const r = d.createRange(); r.selectNodeContents(b); r.extractContents();",
    "getSelection().selectAllChildren(b); d.execCommand && d.execCommand('delete');",
    "for (const s of d.styleSheets) while (s.cssRules.length) s.deleteRule(0);",
    "e.forEach(x => { try { x.attachShadow({mode: 'open'}).innerHTML = '<slot></slot><style>:host{display:grid}</style>' } catch {} });",
    "b.normalize(); d.write('<p>x<table>y'); scrollTo(1e30, -1e30);",
    "e.forEach(x => { try { x.innerText = 'a\\u202eb\\u0301\\ud800' } catch {} });",
];

fn value(d: &mut Dice, depth: usize) -> String {
    match d.below(8) {
        0..=2 => format!("{}{}", d.word(NUMBERS), d.word(UNITS)),
        3..=5 => d.word(WORDS).into(),
        _ if depth > 3 => "0".into(),
        6 => {
            let n = 1 + d.below(4);
            let sign = d.of(&[", ", " ", " + ", " * ", " / ", " - "]);
            let all: Vec<String> = (0..n).map(|_| value(d, depth + 1)).collect();
            format!("{}({})", d.word(FUNCTIONS), all.join(sign))
        }
        _ => format!("{} {}", value(d, depth + 1), value(d, depth + 1)),
    }
}

fn declarations(d: &mut Dice) -> String {
    (0..1 + d.below(6))
        .map(|_| format!("{}:{};", d.word(PROPERTIES), value(d, 0)))
        .collect()
}

fn sheet(d: &mut Dice) -> String {
    (0..d.below(14))
        .map(|_| {
            let s: String = (0..1 + d.below(4)).map(|_| d.of(SELECTORS)).collect();
            let r = format!("{s}{{{}}}", declarations(d));
            match d.below(9) {
                0 => format!("@media (min-width:{}px){{{r}}}", d.word(NUMBERS)),
                1 => format!("@container (width > {}px){{{r}}}", d.word(NUMBERS)),
                2 => format!(
                    "@keyframes a{{from{{{}}}{}%{{{}}}}}",
                    declarations(d),
                    d.word(NUMBERS),
                    declarations(d)
                ),
                3 => format!("@supports ({}){{@layer a.b{{{r}}}", declarations(d)),
                _ => r,
            }
        })
        .collect()
}

fn path(d: &mut Dice) -> String {
    (0..d.below(12))
        .map(|_| {
            let c = d.of(&["M", "L", "C", "s", "q", "T", "A", "a", "Z", "h", "V", "m"]);
            let n: Vec<&str> = (0..d.below(8)).map(|_| d.word(NUMBERS)).collect();
            format!("{c}{}", n.join(" "))
        })
        .collect()
}

fn tree(d: &mut Dice) -> String {
    let mut out = String::new();
    for _ in 0..d.below(60) {
        match d.below(6) {
            0 => out += &format!("</{}>", d.word(NAMES)),
            1 => {
                out += d.of(&[
                    "hola ",
                    "a\u{301}\u{202e}b",
                    "&#x1F468;&zwj;",
                    "\u{ad}\u{200b}",
                    "x ",
                    "العربية",
                    "漢字、",
                ])
            }
            _ => {
                out += &format!("<{}", d.word(NAMES));
                for _ in 0..d.below(4) {
                    let a = d.word(ATTRIBUTES);
                    let v = match a {
                        "style" => declarations(d),
                        "d" | "points" => path(d),
                        "id" | "class" => d.of(&["a", "b", "c"]).into(),
                        "href" | "xlink:href" | "clip-path" | "marker-end" | "fill" => {
                            d.of(&["#a", "#b", "url(#a)", "url(#b)", "url(#c)"]).into()
                        }
                        "src" => {
                            "data:image/svg+xml,<svg viewBox='0 0 1 1'><rect width='1e9'/></svg>"
                                .into()
                        }
                        _ => value(d, 2),
                    };
                    out += &format!(" {a}=\"{}\"", v.replace('"', "'"));
                }
                out.push('>');
            }
        }
    }
    out
}

/// Changes, repeats, cuts or moves some bytes.
fn break_it(d: &mut Dice, b: &mut Vec<u8>) {
    for _ in 0..1 + d.below(12) {
        if b.is_empty() {
            return;
        }
        let at = d.below(b.len());
        let to = (at + 1 + d.below(40)).min(b.len());
        match d.below(6) {
            0 => b[at] ^= 1 << d.below(8),
            1 => b[at] = *d.of(&[&0u8, &0xff, &0x7f, &0x80, &1]),
            2 => drop(b.drain(at..to)),
            3 => {
                let part = b[at..to].repeat(1 + d.below(20));
                b.splice(at..at, part);
            }
            4 => {
                let part = b[at..to].to_vec();
                let there = d.below(b.len());
                b.splice(there..there, part);
            }
            _ if d.below(8) == 0 => b.truncate(at),
            _ => {}
        }
    }
}

fn setting(name: &str, usual: u64) -> u64 {
    let set = std::env::var(name).ok();
    set.and_then(|v| v.parse().ok()).unwrap_or(usual)
}

/// Tries seeds for a while. What breaks it is left in a file, also if it never ends.
fn try_all(
    name: &str,
    seconds: u64,
    make: fn(&mut Dice) -> Vec<u8>,
    run: impl Fn(&[u8]) + Send + Sync + 'static,
) {
    let (name, run) = (name.to_string(), Arc::new(run));
    // The stack that the main thread of a page has.
    let thread = std::thread::Builder::new().stack_size(8 << 20);
    let all = thread.spawn(move || {
        let end = Instant::now() + Duration::from_secs(setting("SEGUNDOS", seconds));
        let first = setting("SEMILLA", 0);
        let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("azar-{name}"));
        let (mut bad, mut worst, mut seed) = (vec![], (Duration::ZERO, 0), first);
        while Instant::now() < end && bad.len() < 5 {
            let input = make(&mut Dice(seed));
            std::fs::write(&file, &input).unwrap();
            let start = Instant::now();
            let ok = catch_unwind(AssertUnwindSafe(|| run(&input))).is_ok();
            let time = start.elapsed();
            worst = worst.max((time, seed));
            if !ok || time > LIMIT {
                std::fs::write(file.with_extension(seed.to_string()), &input).unwrap();
                bad.push((seed, ok, time));
            }
            seed += 1;
        }
        println!("{name}: {} casos; el más lento, {worst:?}", seed - first);
        assert!(
            bad.is_empty(),
            "{name}: semilla, sin fallo, tiempo: {bad:?}"
        );
    });
    all.unwrap().join().unwrap();
}

/// As the process of a page would, without network: nothing that it asks for arrives.
fn show(html: &[u8], limit: Duration) -> bool {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
    let fonts = Fonts::only(&[folder], &[(Generic::Serif, "Ahem")]);
    let service = Service::new(lb_net::Config::default()).unwrap();
    let options = Options {
        width: 640,
        height: 480,
        whole: false,
        ..Options::default()
    };
    let mut s = Session::new(service, fonts, &options);
    let mut page = own_page("http://web.example/".parse().unwrap(), String::new());
    page.head.headers.remove("content-security-policy");
    s.send(ToPage::Open {
        document: 1,
        head: page.head,
        body: Blob(Arc::new(html.to_vec())),
        state: None,
        scroll: (0.0, 0.0),
        scripts: true,
    });
    let end = Instant::now() + limit;
    for _ in 0..20 {
        s.page.turn(true);
        s.page.paint();
        if s.page.is_complete() || Instant::now() > end {
            break;
        }
    }
    s.page.turn(true);
    s.page.paint();
    s.grow();
    let drawn = |p: &lb_gfx::Pixmap| p.pixels.iter().any(|c| *c != 0xffff_ffff);
    s.page.with_pixels(drawn).unwrap_or_default()
}

/// Otherwise, not breaking would mean nothing.
#[test]
fn these_pages_are_drawn() {
    let page = b"<!doctype html><p id=p>x<script>p.textContent = 'Hola'</script>";
    assert!(show(page, Duration::from_secs(5)));
    assert!(!show(
        b"<!doctype html><p id=p>x<script>p.remove()</script>",
        Duration::from_secs(5)
    ));
}

#[test]
fn pages() {
    let make = |d: &mut Dice| {
        let mut p = format!("<!doctype html><style>{}</style>{}", sheet(d), tree(d));
        // Without the program: one that doubles the page, many times, has no end.
        if d.below(12) == 0 {
            p = p.repeat(1 + d.below(30));
        }
        if d.below(2) == 0 {
            p += "<script>";
            for _ in 0..1 + d.below(5) {
                p += &format!(
                    "try {{ {} }} catch (e) {{}}\n",
                    d.of(SCRIPTS)
                        .replace("const ", "var ")
                        .replace("let ", "var ")
                );
            }
            p += "</script>";
        }
        let mut p = p.into_bytes();
        if d.below(3) == 0 {
            break_it(d, &mut p);
        }
        p
    };
    try_all("paginas", 15, make, |p| {
        show(p, Duration::from_secs(5));
    });
}

const TOKENS: &str = "a b c 0 1n 0x1f 1e400 .5 'x' \"\\u{1F468}\" `t${ }` ${ /a/g /[/]/ { } ( ) [ ] ; , . ?. ... => = == === ! ~ + ++ - \
    -- * ** / % & && | || ? ?? : < << > >> >>> += &&= ??= \n var let const function function* async await yield \
    class extends super static get set #p new.target import.meta import export default from as if else for while do \
    switch case break continue return throw try catch finally with in of instanceof typeof void delete this null \
    true debugger /* */ // <!-- 'use\\x20strict' label: enum accessor using \\u0061";
const PIECES: &str = "a b . \\d \\w+ \\b [a-z] [^] [^a&&b] [\\p{L}--[a]] ( ) (?: (?= (?! (?<= (?<n> \\k<n> \\1 | * + ? {2} {1,} {0,99999} *? $ ^ \\u{61} \\cA \
    \\x4 [ ] { } (?i: \\P{Script=Greek} é 👨";

/// The three languages that a script brings inside: itself, regular expressions and JSON.
#[test]
fn scripts() {
    let make = |d: &mut Dice| {
        let quoted = |d: &mut Dice, all: &str, n: usize, space: &str| {
            let v: Vec<&str> = (0..1 + d.below(n)).map(|_| d.word(all)).collect();
            let nested = if d.below(40) == 0 { 3000 } else { 1 };
            let text = v.join(space).repeat(nested);
            lb_net::url::encode_component(&text).replace('\'', "%27")
        };
        let mut out = "<!doctype html><script>const l = decodeURIComponent;".to_string();
        for _ in 0..6 {
            let (code, exp) = (quoted(d, TOKENS, 30, " "), quoted(d, PIECES, 9, ""));
            let json = quoted(
                d,
                "{ } [ ] , : \"a\" 1 -0 1e999 true null \"\\u12\" \\",
                20,
                "",
            );
            out += &format!(
                "try{{Function(l('{code}'))}}catch{{}}try{{for(const f of['','u','v'])RegExp(l('{exp}'),f).exec('aab a1 aB')}}catch{{}}\
                 try{{JSON.parse(l('{json}'))}}catch{{}}"
            );
        }
        (out + "</script>").into_bytes()
    };
    try_all("programas", 8, make, |p| {
        show(p, Duration::from_secs(5));
    });
}

#[test]
fn pictures() {
    use image::{DynamicImage, ImageFormat as F};
    let make = |d: &mut Dice| {
        if d.below(3) == 0 {
            let s = format!(
                "<svg viewBox=\"0 0 {} 9\"><style>{}</style>{}</svg>",
                d.word(NUMBERS),
                sheet(d),
                tree(d)
            );
            return s.into_bytes();
        }
        let f = *d.of(&[&F::Png, &F::Jpeg, &F::Gif, &F::WebP, &F::Bmp, &F::Ico]);
        let mut p = DynamicImage::new_rgba8(17, 9);
        if let Some(p) = p.as_mut_rgba8() {
            p.iter_mut().for_each(|v| *v = d.next() as u8);
        }
        let p = if f == F::Jpeg {
            p.into_rgb8().into()
        } else {
            p
        };
        let mut out = std::io::Cursor::new(vec![]);
        p.write_to(&mut out, f).expect("se puede escribir");
        let mut out = out.into_inner();
        break_it(d, &mut out);
        out
    };
    let fonts = Fonts::only(&[], &[]);
    try_all("imagenes", 10, make, move |b| {
        let mime = if b.starts_with(b"<svg") {
            "image/svg+xml"
        } else {
            ""
        };
        images::decode(b, mime, 1.0, &fonts);
    });
}

const AHEM: &[u8] = include_bytes!("../../../tests/fonts/Ahem.ttf");

/// The same font as WOFF 1, without compressing.
fn woff(font: &[u8]) -> Vec<u8> {
    let n = u16::from_be_bytes([font[4], font[5]]);
    let mut out = [b"wOFF", &font[..4], &[0; 4], &n.to_be_bytes(), &[0; 30]].concat();
    let start = 44 + u32::from(n) * 20;
    for t in font[12..].chunks(16).take(n.into()) {
        let at = u32::from_be_bytes(t[8..12].try_into().unwrap()) + start;
        out.extend([&t[..4], &at.to_be_bytes(), &t[12..], &t[12..], &t[4..8]].concat());
    }
    out.extend(font);
    out
}

fn use_font(b: &[u8]) {
    let info = FaceInfo::new("a");
    let fonts = Fonts::only(&[], &[]);
    if lb_text::unwrap_font(b.to_vec()).is_some_and(|b| fonts.add(info, b)) {
        let q = Query {
            families: vec![lb_text::Family::Name("a".into())],
            ..Query::default()
        };
        let s = fonts.select(&q);
        assert!(!s.width("Hola ÉX p\u{301}").is_nan());
    }
}

#[test]
fn fonts() {
    let make = |d: &mut Dice| {
        let mut b = if d.below(2) == 0 {
            AHEM.to_vec()
        } else {
            woff(AHEM)
        };
        // The directory and the short tables are at the beginning.
        let mut head = b.drain(..700).collect();
        let first = d.below(2) == 0;
        break_it(d, if first { &mut head } else { &mut b });
        [head, b].concat()
    };
    try_all("fuentes", 6, make, use_font);
}

/// `ENTRADA=file`: one that failed, by itself.
#[test]
#[ignore = "para mirar una página concreta"]
fn one_page() {
    let path = std::env::var("ENTRADA").unwrap();
    let html = std::fs::read(path).unwrap();
    let thread = std::thread::Builder::new().stack_size(8 << 20);
    let start = Instant::now();
    let shown = thread.spawn(move || show(&html, Duration::from_secs(5)));
    shown.unwrap().join().unwrap();
    println!("{:?}", start.elapsed());
}

/// Each level uses the one before ten times.
fn uses(first: &str, level: impl Fn(usize) -> String) -> String {
    (1..12).map(level).fold(first.into(), |a, b| a + &b)
}

/// Small pages whose cost would grow much faster than they do.
#[test]
fn small_pages_that_ask_for_too_much() {
    let nested = |style: &str, n: usize| {
        let open = format!("<div style='{style}'>a ");
        format!("{}{}", open.repeat(n), "</div>".repeat(n))
    };
    let ten = |i: usize, tag: &str, how: &str| {
        let one = format!("<{tag} {how}='#n{}'/>", i - 1);
        format!("<g id=n{i}>{}</g>", one.repeat(10))
    };
    let painted = |kind: &str, attribute: &str| {
        let list = uses("", |i| {
            let r = format!("<rect width=9 height=9 {attribute}='url(#n{})'/>", i - 1);
            format!("<{kind} id=n{i} width=1 height=1>{}</{kind}>", r.repeat(10))
        });
        format!("<svg>{list}<rect width=99 height=99 {attribute}='url(#n11)'/></svg>")
    };
    let svg =
        |inside: &str| format!("<svg width=400 height=400 viewBox='0 0 100 100'>{inside}</svg>");
    let pages: Vec<(&str, String)> = vec![
        ("flex dentro de flex", nested("display:flex", 400)),
        ("flex en columna", nested("display:flex;flex-direction:column", 400)),
        ("cuadrículas", nested("display:grid;grid-template-columns:auto 1fr", 400)),
        ("cajas en línea", nested("display:inline-block", 400)),
        ("flotantes", nested("float:left", 400)),
        ("tablas", nested("display:table-cell", 400)),
        ("columnas", nested("columns:2", 60)),
        ("absolutos", nested("position:absolute;right:1px;min-width:min-content", 400)),
        ("contenedores", format!("<style>@container (width > 1px){{div{{color:red}}}}</style>{}", nested("container-type:inline-size", 300))),
        ("filtros", nested("filter:blur(1e9px) drop-shadow(1e9px 1e9px 1e9px red);opacity:.9", 100)),
        ("sombras", format!("<p style='box-shadow:{}'>x", vec!["1px 1px 1e6px 1e6px red"; 500].join(","))),
        ("recortes", nested("clip-path:circle(50%);overflow:hidden;border-radius:9px;transform:rotate(1deg)", 200)),
        ("miles de millones de copias", svg(&uses("<g id=n0><rect width=9 height=9/></g>", |i| ten(i, "use", "href")))),
        ("copia de sí misma", svg("<g id=a><use href='#b'/></g><g id=b><use href='#a'/><use href='#a'/></g>")),
        ("tramas", painted("pattern", "fill")),
        ("máscaras", painted("mask", "mask")),
        ("recortes de dibujos", painted("clipPath", "clip-path")),
        ("rayas", svg("<path d='M0 0L1e9 1e9' stroke=red stroke-width=1e9 stroke-dasharray='1e-6 1e-6'/>")),
        ("arcos", svg(&format!("<path stroke=red d='M0 0{}'/>", "A1e30 1e-30 7 1 0 1e9 1".repeat(20_000)))),
        ("degradado", "<p style='height:400px;background:repeating-linear-gradient(red 0,blue 1e-9px)'>".into()),
        ("fondo repetido", "<p style='height:400px;background:linear-gradient(red,blue) 0 0/1e-3px 1e-3px'>".into()),
        ("filas sin fin", "<style>b{grid-row:1e9;grid-column:1e9/span 1e9}</style><div style='display:grid;grid-template-columns:repeat(1e9,1px);grid-template-rows:repeat(auto-fill,1e-9px)'><b>x</b><b>y</b></div>".into()),
        ("celdas sin fin", format!("<table>{}</table>", "<tr><td colspan=1000 rowspan=65534>x".repeat(300))),
        ("columnas sin fin", "<div style='column-width:1e-9px;height:1px'>a b c d e</div>".into()),
        ("lista enorme", "<ol start=2147483647><li>a<li>b</ol><ol style='list-style:upper-roman' start=999999999><li>a</ol>".into()),
        ("selectores", format!("<style>{}</style>{}", "div:has(div:not(p div ~ div) > b) div div div div span{color:red}".repeat(50), nested("", 400).repeat(4))),
        ("hermanos", format!("<style>i ~ i ~ i ~ i ~ b{{color:red}} i:nth-last-child(3n+1 of i:not(b)){{color:red}}</style>{}", "<i></i>".repeat(6000))),
        ("variables", format!("<style>p{{--v0:aaaaaaaaaa;{}content:var(--v29)}}</style><p>x", (1..30).map(|i| format!("--v{i}:{};", format!("var(--v{}) ", i - 1).repeat(10))).collect::<String>())),
        ("cálculos", format!("<p style='width:{}1px{}'>x", "calc(1px + ".repeat(20_000), ")".repeat(20_000))),
        ("una línea larga", format!("<p style='width:10px'>{}", "a\u{301}\u{202e}b ".repeat(20_000))),
        ("una palabra larga", format!("<p style='width:10px;overflow-wrap:anywhere;hyphens:auto' lang=es>{}", "palabra".repeat(20_000))),
        ("contadores", format!("<style>b{{counter-increment:{}}}b::before{{content:counters(a,\"{}\")}}</style>{}", "a 1 ".repeat(100), "x".repeat(100), "<b>".repeat(300))),
        ("lienzo", "<canvas id=c width=16384 height=16384></canvas><script>const g = c.getContext('2d'); g.setLineDash([1e-6]); g.lineWidth = 1e6; g.beginPath(); g.arc(0, 0, 1e6, 0, 7); g.stroke(); g.filter = 'blur(1e6px)'; g.shadowBlur = 1e9; g.shadowColor = 'red'; g.fillRect(0, 0, 1e9, 1e9)</script>".into()),
    ];
    let only = std::env::var("SOLO").unwrap_or_default();
    let mut slow = vec![];
    for (name, p) in pages.into_iter().filter(|p| p.0.contains(&only)) {
        let p = format!("<!doctype html>{p}");
        let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("azar-mucho");
        std::fs::write(file, &p).unwrap();
        eprintln!("{name}…");
        let start = Instant::now();
        let thread = std::thread::Builder::new().stack_size(8 << 20);
        let shown = thread.spawn(move || show(p.as_bytes(), Duration::from_secs(5)));
        let ok = shown.unwrap().join().is_ok();
        let time = start.elapsed();
        eprintln!("{name}: {time:?}");
        if !ok || time > LIMIT {
            slow.push((name, ok, time));
        }
    }
    assert!(slow.is_empty(), "{slow:?}");
}
