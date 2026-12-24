//! Tables of Unicode, taken from `regex-syntax`, as sorted ranges of code points.
use crate::heap::FxMap;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;

pub type Ranges = Vec<(u32, u32)>;

pub fn contains(r: &[(u32, u32)], c: u32) -> bool {
    r.binary_search_by(|&(a, b)| {
        if c < a {
            std::cmp::Ordering::Greater
        } else if c > b {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Equal
        }
    })
    .is_ok()
}

fn class(pattern: &str) -> Option<Ranges> {
    let hir = regex_syntax::ParserBuilder::new()
        .unicode(true)
        .utf8(false)
        .build()
        .parse(pattern)
        .ok()?;
    match hir.into_kind() {
        regex_syntax::hir::HirKind::Class(regex_syntax::hir::Class::Unicode(c)) => Some(
            c.iter()
                .map(|r| (r.start() as u32, r.end() as u32))
                .collect(),
        ),
        regex_syntax::hir::HirKind::Literal(l) => {
            let c = std::str::from_utf8(&l.0).ok()?.chars().next()? as u32;
            Some(vec![(c, c)])
        }
        _ => None,
    }
}

fn is(table: &'static OnceLock<Ranges>, name: &str, c: u32) -> bool {
    contains(
        table.get_or_init(|| class(&format!("\\p{{{name}}}")).unwrap_or_default()),
        c,
    )
}
pub fn is_id_start(c: u32) -> bool {
    static T: OnceLock<Ranges> = OnceLock::new();
    if c < 128 {
        let b = c as u8;
        return b.is_ascii_alphabetic() || b == b'$' || b == b'_';
    }
    is(&T, "ID_Start", c)
}
pub fn is_id_continue(c: u32) -> bool {
    static T: OnceLock<Ranges> = OnceLock::new();
    if c < 128 {
        let b = c as u8;
        return b.is_ascii_alphanumeric() || b == b'$' || b == b'_';
    }
    c == 0x200C || c == 0x200D || is(&T, "ID_Continue", c)
}

/// What a simple case folding joins with `c`: itself not included.
pub fn fold_class(c: u32) -> Rc<Vec<u32>> {
    thread_local!(static SEEN: RefCell<FxMap<u32, Rc<Vec<u32>>>> = RefCell::default());
    if let Some(r) = SEEN.with(|s| s.borrow().get(&c).cloned()) {
        return r;
    }
    let mut out = vec![];
    if let Some(ch) = char::from_u32(c) {
        let mut k =
            regex_syntax::hir::ClassUnicode::new([regex_syntax::hir::ClassUnicodeRange::new(
                ch, ch,
            )]);
        if k.try_case_fold_simple().is_ok() {
            for r in k.iter() {
                out.extend((r.start() as u32..=r.end() as u32).filter(|&x| x != c));
            }
        }
    }
    let out = Rc::new(out);
    SEEN.with(|s| s.borrow_mut().insert(c, out.clone()));
    out
}
/// The representative of `c` under simple case folding: any fixed member of its class will do.
pub fn fold(c: u32) -> u32 {
    if c < 128 {
        return (c as u8).to_ascii_lowercase() as u32;
    }
    let m = fold_class(c).iter().copied().chain([c]).min().unwrap_or(c);
    if m < 128 {
        (m as u8).to_ascii_lowercase() as u32
    } else {
        m
    }
}

/// The set of `\p{name}` or `\p{name=value}`; `None` if ECMAScript does not know it.
pub fn property(name: &str, value: Option<&str>) -> Option<Ranges> {
    if let Some(v) = value {
        let key = match name {
            "General_Category" | "gc" => return category(v),
            "Script" | "sc" => "sc",
            "Script_Extensions" | "scx" => "scx",
            _ => return None,
        };
        return SCRIPTS
            .iter()
            .any(|(a, b)| *a == v || *b == v)
            .then(|| class(&format!("\\p{{{key}={v}}}")))?;
    }
    match name {
        "Any" => return Some(vec![(0, 0x10FFFF)]),
        "ASCII" => return Some(vec![(0, 127)]),
        "Assigned" => return category("Cn").map(|r| invert(&r)),
        _ => {}
    }
    if let Some(r) = category(name) {
        return Some(r);
    }
    BINARY
        .iter()
        .any(|(a, b)| *a == name || *b == name)
        .then(|| class(&format!("\\p{{{name}}}")))?
}
fn category(v: &str) -> Option<Ranges> {
    let (long, _) = CATEGORIES.iter().find(|(a, b)| *a == v || *b == v)?;
    if *long == "Surrogate" {
        return Some(vec![(0xD800, 0xDFFF)]);
    }
    let mut r = class(&format!("\\p{{gc={long}}}"))?;
    if matches!(*long, "Other") {
        // The tables speak of characters, and surrogates are not.
        r.push((0xD800, 0xDFFF));
        r = normalize(r);
    }
    if *long == "Unassigned" {
        r = r
            .into_iter()
            .flat_map(|(a, b)| cut_surrogates(a, b))
            .collect();
    }
    Some(r)
}
fn cut_surrogates(a: u32, b: u32) -> Vec<(u32, u32)> {
    if b < 0xD800 || a > 0xDFFF {
        return vec![(a, b)];
    }
    [(a, 0xD7FF), (0xE000, b)]
        .into_iter()
        .filter(|r| r.0 <= r.1)
        .collect()
}
pub fn normalize(mut r: Ranges) -> Ranges {
    r.sort_unstable();
    let mut out: Ranges = Vec::with_capacity(r.len());
    for (a, b) in r {
        match out.last_mut() {
            Some(l) if a <= l.1.saturating_add(1) => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}
/// Everything else. `r` has to be normalised.
pub fn invert(r: &[(u32, u32)]) -> Ranges {
    let mut out = vec![];
    let mut from = 0;
    for &(a, b) in r {
        if a > from {
            out.push((from, a - 1));
        }
        from = b + 1;
    }
    if from <= 0x10FFFF {
        out.push((from, 0x10FFFF));
    }
    out
}

const CATEGORIES: &[(&str, &str)] = &[
    ("Cased_Letter", "LC"),
    ("Close_Punctuation", "Pe"),
    ("Connector_Punctuation", "Pc"),
    ("Control", "Cc"),
    ("Control", "cntrl"),
    ("Currency_Symbol", "Sc"),
    ("Dash_Punctuation", "Pd"),
    ("Decimal_Number", "Nd"),
    ("Decimal_Number", "digit"),
    ("Enclosing_Mark", "Me"),
    ("Final_Punctuation", "Pf"),
    ("Format", "Cf"),
    ("Initial_Punctuation", "Pi"),
    ("Letter", "L"),
    ("Letter_Number", "Nl"),
    ("Line_Separator", "Zl"),
    ("Lowercase_Letter", "Ll"),
    ("Mark", "M"),
    ("Mark", "Combining_Mark"),
    ("Math_Symbol", "Sm"),
    ("Modifier_Letter", "Lm"),
    ("Modifier_Symbol", "Sk"),
    ("Nonspacing_Mark", "Mn"),
    ("Number", "N"),
    ("Open_Punctuation", "Ps"),
    ("Other", "C"),
    ("Other_Letter", "Lo"),
    ("Other_Number", "No"),
    ("Other_Punctuation", "Po"),
    ("Other_Symbol", "So"),
    ("Paragraph_Separator", "Zp"),
    ("Private_Use", "Co"),
    ("Punctuation", "P"),
    ("Punctuation", "punct"),
    ("Separator", "Z"),
    ("Space_Separator", "Zs"),
    ("Spacing_Mark", "Mc"),
    ("Surrogate", "Cs"),
    ("Symbol", "S"),
    ("Titlecase_Letter", "Lt"),
    ("Unassigned", "Cn"),
    ("Uppercase_Letter", "Lu"),
];
const BINARY: &[(&str, &str)] = &[
    ("ASCII_Hex_Digit", "AHex"),
    ("Alphabetic", "Alpha"),
    ("Bidi_Control", "Bidi_C"),
    ("Bidi_Mirrored", "Bidi_M"),
    ("Case_Ignorable", "CI"),
    ("Cased", "Cased"),
    ("Changes_When_Casefolded", "CWCF"),
    ("Changes_When_Casemapped", "CWCM"),
    ("Changes_When_Lowercased", "CWL"),
    ("Changes_When_NFKC_Casefolded", "CWKCF"),
    ("Changes_When_Titlecased", "CWT"),
    ("Changes_When_Uppercased", "CWU"),
    ("Dash", "Dash"),
    ("Default_Ignorable_Code_Point", "DI"),
    ("Deprecated", "Dep"),
    ("Diacritic", "Dia"),
    ("Emoji", "Emoji"),
    ("Emoji_Component", "EComp"),
    ("Emoji_Modifier", "EMod"),
    ("Emoji_Modifier_Base", "EBase"),
    ("Emoji_Presentation", "EPres"),
    ("Extended_Pictographic", "ExtPict"),
    ("Extender", "Ext"),
    ("Grapheme_Base", "Gr_Base"),
    ("Grapheme_Extend", "Gr_Ext"),
    ("Hex_Digit", "Hex"),
    ("IDS_Binary_Operator", "IDSB"),
    ("IDS_Trinary_Operator", "IDST"),
    ("ID_Continue", "IDC"),
    ("ID_Start", "IDS"),
    ("Ideographic", "Ideo"),
    ("Join_Control", "Join_C"),
    ("Logical_Order_Exception", "LOE"),
    ("Lowercase", "Lower"),
    ("Math", "Math"),
    ("Noncharacter_Code_Point", "NChar"),
    ("Pattern_Syntax", "Pat_Syn"),
    ("Pattern_White_Space", "Pat_WS"),
    ("Quotation_Mark", "QMark"),
    ("Radical", "Radical"),
    ("Regional_Indicator", "RI"),
    ("Sentence_Terminal", "STerm"),
    ("Soft_Dotted", "SD"),
    ("Terminal_Punctuation", "Term"),
    ("Unified_Ideograph", "UIdeo"),
    ("Uppercase", "Upper"),
    ("Variation_Selector", "VS"),
    ("White_Space", "space"),
    ("XID_Continue", "XIDC"),
    ("XID_Start", "XIDS"),
];
include!("scripts.rs");

/// Characters, and sequences of several of them.
pub type Strings = (Ranges, Vec<Vec<u32>>);
/// The properties that sequences have, and not only characters: those of the emoji.
pub fn strings(name: &str) -> Option<Rc<Strings>> {
    const DATA: &str = include_str!("emoji.txt");
    thread_local! {
        static KNOWN: RefCell<FxMap<String, Rc<Strings>>> = RefCell::default();
    }
    if let Some(x) = KNOWN.with(|k| k.borrow().get(name).cloned()) {
        return Some(x);
    }
    let all = name == "RGI_Emoji";
    let (mut ranges, mut out) = (vec![], vec![]);
    let hex = |s: &str| u32::from_str_radix(s, 16).ok();
    for l in DATA.lines().filter(|l| !l.starts_with('#')) {
        let mut words = l.split(' ');
        if !words.next().is_some_and(|n| all || n == name) {
            continue;
        }
        for w in words {
            if let Some((a, b)) = w.split_once('-') {
                ranges.push((hex(a)?, hex(b)?));
                continue;
            }
            let w = w.replace('v', "_FE0F").replace('z', "_200D_");
            let s = w.split('_').map(hex).collect::<Option<Vec<u32>>>()?;
            match s[..] {
                [c] => ranges.push((c, c)),
                _ => out.push(s),
            }
        }
    }
    if ranges.is_empty() && out.is_empty() {
        return None;
    }
    ranges.sort();
    let x = Rc::new((ranges, out));
    KNOWN.with(|k| k.borrow_mut().insert(name.into(), x.clone()));
    Some(x)
}
