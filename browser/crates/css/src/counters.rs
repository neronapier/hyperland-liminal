//! Counter styles: numbers as text, for lists and `counter()`.
use crate::parser::Parser;
use crate::sheet::descriptors;
use crate::style::{Atom, ListStyleType};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum System {
    Cyclic,
    Numeric,
    Alphabetic,
    Symbolic,
    Additive,
    /// From which number its symbols start.
    Fixed(i32),
}

/// `@counter-style`, or one of the known ones.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct CounterStyle {
    pub name: Atom,
    system: System,
    extends: Option<Atom>,
    symbols: Vec<Atom>,
    additive: Vec<(i32, Atom)>,
    negative: Option<(Atom, Atom)>,
    prefix: Option<Atom>,
    suffix: Option<Atom>,
    range: Option<Vec<(i32, i32)>>,
    pad: Option<(usize, Atom)>,
    fallback: Option<Atom>,
}

const LOWER: &str = "a b c d e f g h i j k l m n o p q r s t u v w x y z";
const UPPER: &str = "A B C D E F G H I J K L M N O P Q R S T U V W X Y Z";

/// Name, system and symbols. In the additive ones, each with its weight.
#[rustfmt::skip]
const KNOWN: &[(&str, System, &str)] = &[
    ("disc", System::Cyclic, "•"), ("circle", System::Cyclic, "◦"), ("square", System::Cyclic, "▪"),
    ("disclosure-open", System::Cyclic, "▾"), ("disclosure-closed", System::Cyclic, "▸"),
    ("decimal", System::Numeric, "0 1 2 3 4 5 6 7 8 9"),
    ("decimal-leading-zero", System::Numeric, "0 1 2 3 4 5 6 7 8 9"),
    ("lower-alpha", System::Alphabetic, LOWER), ("lower-latin", System::Alphabetic, LOWER),
    ("upper-alpha", System::Alphabetic, UPPER), ("upper-latin", System::Alphabetic, UPPER),
    ("lower-greek", System::Alphabetic, "α β γ δ ε ζ η θ ι κ λ μ ν ξ ο π ρ σ τ υ φ χ ψ ω"),
    ("lower-roman", System::Additive, "1000 m 900 cm 500 d 400 cd 100 c 90 xc 50 l 40 xl 10 x 9 ix 5 v 4 iv 1 i"),
    ("upper-roman", System::Additive, "1000 M 900 CM 500 D 400 CD 100 C 90 XC 50 L 40 XL 10 X 9 IX 5 V 4 IV 1 I"),
    ("arabic-indic", System::Numeric, "٠ ١ ٢ ٣ ٤ ٥ ٦ ٧ ٨ ٩"), ("persian", System::Numeric, "۰ ۱ ۲ ۳ ۴ ۵ ۶ ۷ ۸ ۹"),
    ("bengali", System::Numeric, "০ ১ ২ ৩ ৪ ৫ ৬ ৭ ৮ ৯"), ("devanagari", System::Numeric, "० १ २ ३ ४ ५ ६ ७ ८ ९"),
    ("gujarati", System::Numeric, "૦ ૧ ૨ ૩ ૪ ૫ ૬ ૭ ૮ ૯"), ("gurmukhi", System::Numeric, "੦ ੧ ੨ ੩ ੪ ੫ ੬ ੭ ੮ ੯"),
    ("kannada", System::Numeric, "೦ ೧ ೨ ೩ ೪ ೫ ೬ ೭ ೮ ೯"), ("khmer", System::Numeric, "០ ១ ២ ៣ ៤ ៥ ៦ ៧ ៨ ៩"),
    ("lao", System::Numeric, "໐ ໑ ໒ ໓ ໔ ໕ ໖ ໗ ໘ ໙"), ("malayalam", System::Numeric, "൦ ൧ ൨ ൩ ൪ ൫ ൬ ൭ ൮ ൯"),
    ("mongolian", System::Numeric, "᠐ ᠑ ᠒ ᠓ ᠔ ᠕ ᠖ ᠗ ᠘ ᠙"), ("myanmar", System::Numeric, "၀ ၁ ၂ ၃ ၄ ၅ ၆ ၇ ၈ ၉"),
    ("oriya", System::Numeric, "୦ ୧ ୨ ୩ ୪ ୫ ୬ ୭ ୮ ୯"), ("tamil", System::Numeric, "௦ ௧ ௨ ௩ ௪ ௫ ௬ ௭ ௮ ௯"),
    ("telugu", System::Numeric, "౦ ౧ ౨ ౩ ౪ ౫ ౬ ౭ ౮ ౯"), ("thai", System::Numeric, "๐ ๑ ๒ ๓ ๔ ๕ ๖ ๗ ๘ ๙"),
    ("tibetan", System::Numeric, "༠ ༡ ༢ ༣ ༤ ༥ ༦ ༧ ༨ ༩"),
    ("cjk-decimal", System::Numeric, "〇 一 二 三 四 五 六 七 八 九"),
    ("cjk-earthly-branch", System::Alphabetic, "子 丑 寅 卯 辰 巳 午 未 申 酉 戌 亥"),
    ("cjk-heavenly-stem", System::Alphabetic, "甲 乙 丙 丁 戊 己 庚 辛 壬 癸"),
    ("hiragana", System::Alphabetic, "あ い う え お か き く け こ さ し す せ そ た ち つ て と な に ぬ ね の は ひ ふ へ ほ ま み む め も や ゆ よ ら り る れ ろ わ ゐ ゑ を ん"),
    ("katakana", System::Alphabetic, "ア イ ウ エ オ カ キ ク ケ コ サ シ ス セ ソ タ チ ツ テ ト ナ ニ ヌ ネ ノ ハ ヒ フ ヘ ホ マ ミ ム メ モ ヤ ユ ヨ ラ リ ル レ ロ ワ ヰ ヱ ヲ ン"),
    ("hiragana-iroha", System::Alphabetic, "い ろ は に ほ へ と ち り ぬ る を わ か よ た れ そ つ ね な ら む う ゐ の お く や ま け ふ こ え て あ さ き ゆ め み し ゑ ひ も せ す"),
    ("katakana-iroha", System::Alphabetic, "イ ロ ハ ニ ホ ヘ ト チ リ ヌ ル ヲ ワ カ ヨ タ レ ソ ツ ネ ナ ラ ム ウ ヰ ノ オ ク ヤ マ ケ フ コ エ テ ア サ キ ユ メ ミ シ ヱ ヒ モ セ ス"),
    ("hebrew", System::Additive, "400 ת 300 ש 200 ר 100 ק 90 צ 80 פ 70 ע 60 ס 50 נ 40 מ 30 ל 20 כ 19 יט 18 יח 17 יז 16 טז 15 טו 10 י 9 ט 8 ח 7 ז 6 ו 5 ה 4 ד 3 ג 2 ב 1 א"),
    ("georgian", System::Additive, "10000 ჵ 9000 ჰ 8000 ჯ 7000 ჴ 6000 ხ 5000 ჭ 4000 წ 3000 ძ 2000 ც 1000 ჩ 900 შ 800 ყ 700 ღ 600 ქ 500 ფ 400 ჳ 300 ტ 200 ს 100 რ 90 ჟ 80 პ 70 ო 60 ჲ 50 ნ 40 მ 30 ლ 20 კ 10 ი 9 თ 8 ჱ 7 ზ 6 ვ 5 ე 4 დ 3 გ 2 ბ 1 ა"),
    ("armenian", System::Additive, "9000 Ք 8000 Փ 7000 Ւ 6000 Ց 5000 Ր 4000 Տ 3000 Վ 2000 Ս 1000 Ռ 900 Ջ 800 Պ 700 Չ 600 Ո 500 Շ 400 Ն 300 Յ 200 Մ 100 Ճ 90 Ղ 80 Ձ 70 Հ 60 Կ 50 Ծ 40 Խ 30 Լ 20 Ի 10 Ժ 9 Թ 8 Ը 7 Է 6 Զ 5 Ե 4 Դ 3 Գ 2 Բ 1 Ա"),
    ("upper-armenian", System::Additive, "9000 Ք 8000 Փ 7000 Ւ 6000 Ց 5000 Ր 4000 Տ 3000 Վ 2000 Ս 1000 Ռ 900 Ջ 800 Պ 700 Չ 600 Ո 500 Շ 400 Ն 300 Յ 200 Մ 100 Ճ 90 Ղ 80 Ձ 70 Հ 60 Կ 50 Ծ 40 Խ 30 Լ 20 Ի 10 Ժ 9 Թ 8 Ը 7 Է 6 Զ 5 Ե 4 Դ 3 Գ 2 Բ 1 Ա"),
];

pub(crate) fn is_known(name: &str) -> bool {
    KNOWN.iter().any(|k| k.0 == name)
}

/// Longer than this, `decimal` is used, as the specification allows.
const MAX_LENGTH: usize = 120;

impl CounterStyle {
    fn named(name: &str, system: System) -> Self {
        Self {
            name: name.into(),
            system,
            extends: None,
            symbols: vec![],
            additive: vec![],
            negative: None,
            prefix: None,
            suffix: None,
            range: None,
            pad: None,
            fallback: None,
        }
    }

    fn known(name: &str) -> Option<Self> {
        let k = KNOWN.iter().find(|k| k.0 == name)?;
        let mut s = Self::named(name, k.1);
        let mut words = k.2.split(' ');
        if k.1 == System::Additive {
            while let (Some(w), Some(t)) = (words.next(), words.next()) {
                s.additive.push((w.parse().ok()?, t.into()));
            }
            let top = match name {
                "lower-roman" | "upper-roman" => 3999,
                "hebrew" => 10_999,
                "georgian" => 19_999,
                _ => 9999,
            };
            s.range = Some(vec![(1, top)]);
        } else {
            s.symbols = words.map(Atom::from).collect();
        }
        if k.1 == System::Cyclic {
            s.suffix = Some(" ".into());
        }
        if name.starts_with("cjk") || name.starts_with("hiragana") || name.starts_with("katakana") {
            s.suffix = Some("、".into());
        }
        if name == "decimal-leading-zero" {
            s.pad = Some((2, "0".into()));
        }
        Some(s)
    }

    pub fn read(prelude: Parser, block: Parser) -> Option<Self> {
        let name =
            prelude.whole(|p| p.custom_ident(&["none", "decimal", "disc", "square", "circle"]))?;
        let all = descriptors(block);
        let find = |n: &'static str| all.iter().filter(move |d| d.0 == n).map(|d| d.1);
        let symbol = |p: &mut Parser| p.string().map(Atom::from).or_else(|| p.custom_ident(&[]));
        let mut s = Self::named(&name, System::Symbolic);
        for p in find("system").take(1) {
            let mut p = p;
            match p.one_of(&[
                "cyclic",
                "numeric",
                "alphabetic",
                "symbolic",
                "additive",
                "fixed",
                "extends",
            ]) {
                Some(5) => s.system = System::Fixed(p.integer(i32::MIN).unwrap_or(1)),
                Some(6) => s.extends = Some(p.custom_ident(&["none"])?),
                Some(n) => {
                    s.system = [
                        System::Cyclic,
                        System::Numeric,
                        System::Alphabetic,
                        System::Symbolic,
                        System::Additive,
                    ][n];
                }
                None => return None,
            }
        }
        s.symbols = find("symbols")
            .find_map(|p| p.whole(|p| p.many(symbol)))
            .unwrap_or_default();
        let additive = find("additive-symbols").find_map(|p| {
            p.whole(|p| {
                p.list(|p| {
                    let before = p.integer(0);
                    let t = symbol(p)?;
                    Some((before.or_else(|| p.integer(0))?, t))
                })
            })
        });
        s.additive = additive.unwrap_or_default();
        s.additive.sort_by_key(|a| std::cmp::Reverse(a.0));
        s.negative = find("negative").find_map(|p| {
            p.whole(|p| {
                let a = symbol(p)?;
                Some((a, symbol(p).unwrap_or_else(|| "".into())))
            })
        });
        s.prefix = find("prefix").find_map(|p| p.whole(symbol));
        s.suffix = find("suffix").find_map(|p| p.whole(symbol));
        s.pad = find("pad").find_map(|p| {
            p.whole(|p| {
                let before = p.integer(0);
                let t = symbol(p)?;
                Some((before.or_else(|| p.integer(0))? as usize, t))
            })
        });
        s.fallback = find("fallback").find_map(|p| p.whole(|p| p.custom_ident(&["none"])));
        s.range = find("range").find_map(|p| {
            p.whole(|p| {
                if p.ident("auto") {
                    return None;
                }
                let end = |p: &mut Parser, infinite| {
                    if p.ident("infinite") {
                        Some(infinite)
                    } else {
                        p.integer(i32::MIN)
                    }
                };
                p.list(|p| Some((end(p, i32::MIN)?, end(p, i32::MAX)?)))
            })
        });
        let enough = match s.system {
            _ if s.extends.is_some() => s.symbols.is_empty() && s.additive.is_empty(),
            System::Additive => !s.additive.is_empty(),
            System::Numeric | System::Alphabetic => s.symbols.len() >= 2,
            _ => !s.symbols.is_empty(),
        };
        enough.then_some(s)
    }

    /// Without prefix or suffix. `None` if this style cannot say this number.
    fn text(&self, value: i32) -> Option<String> {
        let covers = match &self.range {
            Some(r) => r.iter().any(|r| (r.0..=r.1).contains(&value)),
            None => match self.system {
                System::Alphabetic | System::Symbolic => value >= 1,
                System::Additive => value >= 0,
                _ => true,
            },
        };
        if !covers {
            return None;
        }
        let signed = matches!(
            self.system,
            System::Numeric | System::Alphabetic | System::Symbolic | System::Additive
        );
        let n = if signed {
            i64::from(value).unsigned_abs()
        } else {
            0
        };
        let count = self.symbols.len() as u64;
        let mut out = String::new();
        match self.system {
            System::Cyclic => {
                let at = (i64::from(value) - 1).rem_euclid(count.max(1) as i64);
                out.push_str(self.symbols.get(at as usize)?);
            }
            System::Fixed(first) => {
                let at = i64::from(value) - i64::from(first);
                out.push_str(self.symbols.get(usize::try_from(at).ok()?)?);
            }
            System::Symbolic => {
                let times = n.checked_sub(1)? / count + 1;
                if times as usize > MAX_LENGTH {
                    return None;
                }
                out = self.symbols[((n - 1) % count) as usize].repeat(times as usize);
            }
            System::Numeric | System::Alphabetic => {
                let mut digits = vec![];
                let mut n = n;
                if self.system == System::Numeric {
                    loop {
                        digits.push((n % count) as usize);
                        n /= count;
                        if n == 0 {
                            break;
                        }
                    }
                } else {
                    while n > 0 {
                        n -= 1;
                        digits.push((n % count) as usize);
                        n /= count;
                    }
                }
                digits
                    .iter()
                    .rev()
                    .for_each(|d| out.push_str(&self.symbols[*d]));
            }
            System::Additive => {
                let mut left = n;
                if n == 0 {
                    out.push_str(&self.additive.iter().find(|a| a.0 == 0)?.1);
                }
                for (weight, t) in self.additive.iter().filter(|a| a.0 > 0) {
                    let times = left / *weight as u64;
                    if times as usize > MAX_LENGTH {
                        return None;
                    }
                    out.push_str(&t.repeat(times as usize));
                    left %= *weight as u64;
                }
                if left > 0 {
                    return None;
                }
            }
        }
        let negative = signed && value < 0;
        if let Some((width, with)) = &self.pad {
            let sign = match &self.negative {
                Some((a, b)) if negative => a.chars().count() + b.chars().count(),
                None if negative => 1,
                _ => 0,
            };
            let missing = width.saturating_sub(out.chars().count() + sign);
            if missing > MAX_LENGTH {
                return None;
            }
            out = with.repeat(missing) + &out;
        }
        if negative {
            out = match &self.negative {
                Some((a, b)) => format!("{a}{out}{b}"),
                None => format!("-{out}"),
            };
        }
        Some(out)
    }
}

/// The styles of a document.
#[derive(Clone, Default, Debug)]
pub(crate) struct CounterStyles {
    pub own: HashMap<Atom, Arc<CounterStyle>>,
}

impl CounterStyles {
    fn find(&self, name: &str) -> Option<CounterStyle> {
        let mut s = match self.own.get(name) {
            Some(s) => (**s).clone(),
            None => return CounterStyle::known(name),
        };
        // Each one may add to another. In a circle, they end up in `decimal`.
        let mut steps = 0;
        while let Some(base) = s.extends.take() {
            steps += 1;
            let b = if steps > 32 {
                None
            } else {
                self.own.get(&base).map(|b| (**b).clone())
            };
            let b = b.or_else(|| CounterStyle::known(if steps > 32 { "decimal" } else { &base }));
            let b = b.or_else(|| CounterStyle::known("decimal"))?;
            s = CounterStyle {
                name: s.name,
                system: b.system,
                extends: b.extends,
                symbols: b.symbols,
                additive: b.additive,
                negative: s.negative.or(b.negative),
                prefix: s.prefix.or(b.prefix),
                suffix: s.suffix.or(b.suffix),
                range: s.range.or(b.range),
                pad: s.pad.or(b.pad),
                fallback: s.fallback.or(b.fallback),
            };
        }
        Some(s)
    }

    /// As `counter()` writes it.
    pub fn text(&self, value: i32, style: &ListStyleType) -> String {
        match style {
            ListStyleType::None => String::new(),
            ListStyleType::Text(t) => t.to_string(),
            ListStyleType::Symbols(s) => {
                let mut all = CounterStyle::named("", System::Symbolic);
                all.symbols = s.to_vec();
                all.text(value).unwrap_or_else(|| value.to_string())
            }
            ListStyleType::Name(name) => {
                let mut at = self.find(name);
                for _ in 0..16 {
                    let Some(s) = at else { break };
                    if let Some(t) = s.text(value) {
                        return t;
                    }
                    at = self.find(s.fallback.as_deref().unwrap_or("decimal"));
                }
                value.to_string()
            }
        }
    }

    /// As the marker of a list shows it.
    pub fn marker(&self, value: i32, style: &ListStyleType) -> String {
        let text = self.text(value, style);
        match style {
            ListStyleType::None | ListStyleType::Text(_) => text,
            ListStyleType::Symbols(_) => text + " ",
            ListStyleType::Name(name) => {
                let s = self.find(name);
                let part = |f: fn(CounterStyle) -> Option<Atom>| s.clone().and_then(f);
                let (prefix, suffix) = (part(|s| s.prefix), part(|s| s.suffix));
                format!(
                    "{}{text}{}",
                    prefix.as_deref().unwrap_or(""),
                    suffix.as_deref().unwrap_or(". ")
                )
            }
        }
    }
}
