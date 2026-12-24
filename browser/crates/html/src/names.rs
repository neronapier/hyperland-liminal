//! The names of elements the parser knows, as numbers: comparing them is comparing integers.
use std::collections::HashMap;
use std::sync::LazyLock;

/// The known ones are the constants below; the rest get the next numbers as they turn up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Name(pub(crate) u32);

macro_rules! names {
    ($($constant:ident $text:literal)*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[repr(u32)]
        enum Order { $($constant),* }
        impl Name {
            $(pub(crate) const $constant: Name = Name(Order::$constant as u32);)*
        }
        const KNOWN: &[&str] = &[$($text),*];
    };
}

names! {
    A "a" ADDRESS "address" ANNOTATION_XML "annotation-xml" APPLET "applet" AREA "area" ARTICLE "article"
    ASIDE "aside" B "b" BASE "base" BASEFONT "basefont" BGSOUND "bgsound" BIG "big" BLOCKQUOTE "blockquote"
    BODY "body" BR "br" BUTTON "button" CAPTION "caption" CENTER "center" CODE "code" COL "col"
    COLGROUP "colgroup" DD "dd" DESC "desc" DETAILS "details" DIALOG "dialog" DIR "dir"
    DIV "div" DL "dl" DT "dt" EM "em" EMBED "embed" FIELDSET "fieldset" FIGCAPTION "figcaption" FIGURE "figure"
    FONT "font" FOOTER "footer" FOREIGNOBJECT "foreignobject" FORM "form" FRAME "frame" FRAMESET "frameset"
    H1 "h1" H2 "h2" H3 "h3" H4 "h4" H5 "h5" H6 "h6" HEAD "head" HEADER "header" HGROUP "hgroup" HR "hr"
    HTML "html" I "i" IFRAME "iframe" IMAGE "image" IMG "img" INPUT "input" KEYGEN "keygen" LI "li" LINK "link"
    LISTING "listing" MAIN "main" MALIGNMARK "malignmark" MARQUEE "marquee" MATH "math" MENU "menu" META "meta"
    MGLYPH "mglyph" MI "mi" MN "mn" MO "mo" MS "ms" MTEXT "mtext" NAV "nav" NOBR "nobr" NOEMBED "noembed"
    NOFRAMES "noframes" NOSCRIPT "noscript" OBJECT "object" OL "ol" OPTGROUP "optgroup" OPTION "option"
    OUTPUT "output" P "p" PARAM "param" PLAINTEXT "plaintext" PRE "pre" RB "rb" RP "rp" RT "rt" RTC "rtc"
    RUBY "ruby" S "s" SCRIPT "script" SEARCH "search" SECTION "section" SELECT "select"
    SELECTEDCONTENT "selectedcontent" SMALL "small" SOURCE "source" SPAN "span" STRIKE "strike" STRONG "strong"
    STYLE "style" SUB "sub" SUMMARY "summary" SUP "sup" SVG "svg" TABLE "table" TBODY "tbody" TD "td"
    TEMPLATE "template" TEXTAREA "textarea" TFOOT "tfoot" TH "th" THEAD "thead" TITLE "title" TR "tr"
    TRACK "track" TT "tt" U "u" UL "ul" VAR "var" WBR "wbr" XMP "xmp"
}

const SLOTS: usize = 1024;

fn slot(name: &str) -> usize {
    let mut h = 0x811C_9DC5_u32;
    for b in name.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    (h ^ (h >> 15)) as usize % SLOTS
}

static TABLE: LazyLock<Vec<u16>> = LazyLock::new(|| {
    let mut table = vec![0; SLOTS];
    for (n, name) in (1u16..).zip(KNOWN) {
        let mut at = slot(name);
        while table[at] != 0 {
            at = (at + 1) % SLOTS;
        }
        table[at] = n;
    }
    table
});

/// The names of one parser.
#[derive(Default)]
pub(crate) struct Names {
    other: HashMap<String, u32>,
}

impl Names {
    pub(crate) fn get(&mut self, name: &str) -> Name {
        // None of the known ones is longer.
        if name.len() <= 15 {
            let mut at = slot(name);
            while let Some(n) = TABLE[at].checked_sub(1) {
                if KNOWN[usize::from(n)] == name {
                    return Name(n.into());
                }
                at = (at + 1) % SLOTS;
            }
        }
        if let Some(n) = self.other.get(name) {
            return Name(*n);
        }
        let n = (KNOWN.len() + self.other.len()) as u32;
        self.other.insert(name.into(), n);
        Name(n)
    }
}

/// SVG is the only one with capitals in its names, and the tokenizer has taken them away.
pub(crate) fn svg_element(name: &str) -> Option<&'static str> {
    const NAMES: [&str; 37] = [
        "altGlyph",
        "altGlyphDef",
        "altGlyphItem",
        "animateColor",
        "animateMotion",
        "animateTransform",
        "clipPath",
        "feBlend",
        "feColorMatrix",
        "feComponentTransfer",
        "feComposite",
        "feConvolveMatrix",
        "feDiffuseLighting",
        "feDisplacementMap",
        "feDistantLight",
        "feDropShadow",
        "feFlood",
        "feFuncA",
        "feFuncB",
        "feFuncG",
        "feFuncR",
        "feGaussianBlur",
        "feImage",
        "feMerge",
        "feMergeNode",
        "feMorphology",
        "feOffset",
        "fePointLight",
        "feSpecularLighting",
        "feSpotLight",
        "feTile",
        "feTurbulence",
        "foreignObject",
        "glyphRef",
        "linearGradient",
        "radialGradient",
        "textPath",
    ];
    same_letters(&NAMES, name)
}

pub(crate) fn svg_attribute(name: &str) -> Option<&'static str> {
    const NAMES: [&str; 58] = [
        "attributeName",
        "attributeType",
        "baseFrequency",
        "baseProfile",
        "calcMode",
        "clipPathUnits",
        "diffuseConstant",
        "edgeMode",
        "filterUnits",
        "glyphRef",
        "gradientTransform",
        "gradientUnits",
        "kernelMatrix",
        "kernelUnitLength",
        "keyPoints",
        "keySplines",
        "keyTimes",
        "lengthAdjust",
        "limitingConeAngle",
        "markerHeight",
        "markerUnits",
        "markerWidth",
        "maskContentUnits",
        "maskUnits",
        "numOctaves",
        "pathLength",
        "patternContentUnits",
        "patternTransform",
        "patternUnits",
        "pointsAtX",
        "pointsAtY",
        "pointsAtZ",
        "preserveAlpha",
        "preserveAspectRatio",
        "primitiveUnits",
        "refX",
        "refY",
        "repeatCount",
        "repeatDur",
        "requiredExtensions",
        "requiredFeatures",
        "specularConstant",
        "specularExponent",
        "spreadMethod",
        "startOffset",
        "stdDeviation",
        "stitchTiles",
        "surfaceScale",
        "systemLanguage",
        "tableValues",
        "targetX",
        "targetY",
        "textLength",
        "viewBox",
        "viewTarget",
        "xChannelSelector",
        "yChannelSelector",
        "zoomAndPan",
    ];
    same_letters(&NAMES, name)
}

fn same_letters(names: &[&'static str], name: &str) -> Option<&'static str> {
    let same = |n: &&&str| n.eq_ignore_ascii_case(name);
    names.iter().find(same).copied()
}
