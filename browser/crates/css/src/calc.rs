//! Units and `calc()`.
use crate::context::Context;
use crate::parser::Parser;
use crate::tokens::Token;
use std::fmt::Write;

macro_rules! units {
    ($($v:ident $k:literal),+ $(,)?) => {
        /// Of length. The other kinds are converted to their basic one when parsing.
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub(crate) enum Unit { $($v),+ }
        impl Unit {
            pub fn from_name(name: &str) -> Option<Self> {
                $(if name.eq_ignore_ascii_case($k) { return Some(Self::$v); })+
                None
            }
            pub fn name(self) -> &'static str {
                match self { $(Self::$v => $k),+ }
            }
        }
    };
}
units! {
    Px "px", Em "em", Rem "rem", Vw "vw", Vh "vh", Pt "pt", Ch "ch", Ex "ex", Lh "lh", Rlh "rlh", Cm "cm", Mm "mm",
    Q "q", In "in", Pc "pc", Cap "cap", Ic "ic", Rex "rex", Rch "rch", Rcap "rcap", Ric "ric", Vmin "vmin",
    Vmax "vmax", Vi "vi", Vb "vb", Svw "svw", Svh "svh", Svmin "svmin", Svmax "svmax", Svi "svi", Svb "svb",
    Lvw "lvw", Lvh "lvh", Lvmin "lvmin", Lvmax "lvmax", Lvi "lvi", Lvb "lvb", Dvw "dvw", Dvh "dvh",
    Dvmin "dvmin", Dvmax "dvmax", Dvi "dvi", Dvb "dvb", Cqw "cqw", Cqh "cqh", Cqi "cqi", Cqb "cqb",
    Cqmin "cqmin", Cqmax "cqmax",
}

impl Unit {
    /// Pixels in one, if it is always the same.
    pub fn fixed(self) -> Option<f32> {
        Some(match self {
            Self::Px => 1.0,
            Self::Cm => 96.0 / 2.54,
            Self::Mm => 96.0 / 25.4,
            Self::Q => 96.0 / 101.6,
            Self::In => 96.0,
            Self::Pt => 96.0 / 72.0,
            Self::Pc => 16.0,
            _ => return None,
        })
    }
}

/// What a value measures, in the basic unit of its kind.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Kind {
    Number,
    /// 1 is 100%.
    Percent,
    Px,
    Degrees,
    Seconds,
    Hertz,
    /// Dots per pixel.
    Resolution,
    Flex,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Function {
    Min,
    Max,
    Clamp,
    Round(Rounding),
    Mod,
    Rem,
    Abs,
    Sign,
    Hypot,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Pow,
    Sqrt,
    Log,
    Exp,
    /// `true`, without `no-clamp`.
    Progress(bool),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Rounding {
    Nearest,
    Up,
    Down,
    ToZero,
}

/// The tree of a `calc()`. Its depth is limited when it is parsed, so going through it can be recursive.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Node {
    Value(f64, Kind),
    Unit(f64, Unit),
    Sum(Vec<Node>),
    Product(Vec<Node>),
    Invert(Box<Node>),
    Call(Function, Vec<Node>),
}

impl Node {
    pub fn has_percent(&self) -> bool {
        match self {
            Self::Value(_, k) => *k == Kind::Percent,
            Self::Unit(..) => false,
            Self::Sum(v) | Self::Product(v) | Self::Call(_, v) => v.iter().any(Self::has_percent),
            Self::Invert(n) => n.has_percent(),
        }
    }

    /// Almost everything that has one of these inside is one too.
    pub fn has_nan(&self) -> bool {
        match self {
            Self::Value(v, _) | Self::Unit(v, _) => v.is_nan(),
            Self::Sum(v) | Self::Product(v) | Self::Call(_, v) => v.iter().any(Self::has_nan),
            Self::Invert(n) => n.has_nan(),
        }
    }

    /// `base` is 100%. Relative units have to be gone already.
    pub fn resolve(&self, base: f64) -> f64 {
        self.eval(&|n| match n {
            Self::Value(v, Kind::Percent) => v * base,
            Self::Value(v, _) => *v,
            Self::Unit(v, u) => v * f64::from(u.fixed().unwrap_or(0.0)),
            _ => 0.0,
        })
    }

    pub fn eval(&self, leaf: &dyn Fn(&Node) -> f64) -> f64 {
        match self {
            Self::Value(..) | Self::Unit(..) => leaf(self),
            Self::Sum(v) => v.iter().map(|n| n.eval(leaf)).sum(),
            Self::Product(v) => v.iter().map(|n| n.eval(leaf)).product(),
            Self::Invert(n) => 1.0 / n.eval(leaf),
            Self::Call(f, v) => call(*f, &v.iter().map(|n| n.eval(leaf)).collect::<Vec<_>>()),
        }
    }
}

pub(crate) fn call(f: Function, v: &[f64]) -> f64 {
    let a = v.first().copied().unwrap_or(0.0);
    let b = v.get(1).copied();
    let nan_if_any = |pick: fn(f64, f64) -> f64| {
        v.iter()
            .copied()
            .reduce(|x, y| {
                if x.is_nan() || y.is_nan() {
                    f64::NAN
                } else {
                    pick(x, y)
                }
            })
            .unwrap_or(0.0)
    };
    match f {
        Function::Min => nan_if_any(f64::min),
        Function::Max => nan_if_any(f64::max),
        Function::Clamp => call(
            Function::Max,
            &[a, call(Function::Min, v.get(1..).unwrap_or(&[]))],
        ),
        Function::Round(how) => round(how, a, b.unwrap_or(1.0)),
        Function::Mod => {
            let b = b.unwrap_or(1.0);
            if b.is_infinite() && a.is_finite() {
                return if a.is_sign_negative() == b.is_sign_negative() {
                    a
                } else {
                    f64::NAN
                };
            }
            let r = a - b * (a / b).floor();
            if r == 0.0 { 0.0_f64.copysign(b) } else { r }
        }
        Function::Rem => a % b.unwrap_or(1.0),
        Function::Abs => a.abs(),
        Function::Sign => {
            if a == 0.0 || a.is_nan() {
                a
            } else {
                a.signum()
            }
        }
        Function::Hypot => {
            if v.iter().any(|x| x.is_infinite()) {
                f64::INFINITY
            } else if v.len() == 1 {
                a.abs()
            } else {
                v.iter().map(|x| x * x).sum::<f64>().sqrt()
            }
        }
        Function::Sin => tidy(a.sin()),
        Function::Cos => tidy(a.cos()),
        Function::Tan => {
            let turns = a / std::f64::consts::PI;
            if (turns * 2.0 - (turns * 2.0).round()).abs() < 1e-12
                && (turns * 2.0).round() % 2.0 != 0.0
            {
                if (turns * 2.0).round().rem_euclid(4.0) == 1.0 {
                    f64::INFINITY
                } else {
                    f64::NEG_INFINITY
                }
            } else {
                tidy(a.tan())
            }
        }
        Function::Asin => a.asin().to_degrees(),
        Function::Acos => a.acos().to_degrees(),
        Function::Atan => a.atan().to_degrees(),
        Function::Atan2 => a.atan2(b.unwrap_or(1.0)).to_degrees(),
        Function::Pow => a.powf(b.unwrap_or(1.0)),
        Function::Sqrt => a.sqrt(),
        Function::Log => b.map_or_else(|| a.ln(), |b| a.ln() / b.ln()),
        Function::Exp => a.exp(),
        Function::Progress(clamp) => {
            let start = b.unwrap_or(0.0);
            let far = v.get(2).copied().unwrap_or(1.0) - start;
            let done = if far != 0.0 {
                (a - start) / far
            } else if a == start || clamp {
                0.0
            } else {
                (a - start) * f64::INFINITY
            };
            if clamp { done.clamp(0.0, 1.0) } else { done }
        }
    }
}

/// `sin(180deg)` is 0, whatever the approximation of pi says.
fn tidy(v: f64) -> f64 {
    if v.abs() < 1e-15 { 0.0 } else { v }
}

fn round(how: Rounding, a: f64, b: f64) -> f64 {
    if b == 0.0 || a.is_nan() || b.is_nan() || (a.is_infinite() && b.is_infinite()) {
        return f64::NAN;
    }
    if a.is_infinite() {
        return a;
    }
    if b.is_infinite() {
        return match how {
            Rounding::Up if a > 0.0 => f64::INFINITY,
            Rounding::Down if a < 0.0 => f64::NEG_INFINITY,
            _ => 0.0_f64.copysign(a),
        };
    }
    let b = b.abs();
    let (low, high) = ((a / b).floor() * b, (a / b).ceil() * b);
    let r = match how {
        Rounding::Up => high,
        Rounding::Down => low,
        Rounding::ToZero => {
            if a < 0.0 {
                high
            } else {
                low
            }
        }
        Rounding::Nearest => {
            if a - low < high - a {
                low
            } else {
                high
            }
        }
    };
    if r == 0.0 { 0.0_f64.copysign(a) } else { r }
}

/// Up to six significant decimals, as browsers write numbers.
pub(crate) fn write_number(v: f64, out: &mut String) {
    if v.is_nan() {
        return out.push_str("NaN");
    }
    if v.is_infinite() {
        return out.push_str(if v > 0.0 { "infinity" } else { "-infinity" });
    }
    let start = out.len();
    // Six figures in all: what comes from an `f32` is noise from there on.
    let whole = if v.abs() < 1.0 {
        0
    } else {
        v.abs().log10() as usize + 1
    };
    let decimals = 6_usize.saturating_sub(whole);
    let _ = write!(out, "{v:.decimals$}");
    while decimals > 0 && out.ends_with('0') {
        out.pop();
    }
    if out.ends_with('.') {
        out.pop();
    }
    if &out[start..] == "-0" {
        out.truncate(start);
        out.push('0');
    }
}

/// Browsers do not go further, and layout can still add several of these without losing its mind.
pub(crate) const LIMIT: f64 = 33_554_400.0;

/// What a calculation gives when it goes out of what can be represented.
pub(crate) fn sane(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-LIMIT, LIMIT)
    }
}

fn make_sum(items: Vec<Node>) -> Node {
    let mut out: Vec<Node> = Vec::with_capacity(items.len());
    let mut add = |n: Node| {
        for o in out.iter_mut() {
            match (o, &n) {
                (Node::Value(a, k), Node::Value(b, l)) if k == l => return *a += b,
                (Node::Unit(a, u), Node::Unit(b, w)) if u == w => return *a += b,
                _ => {}
            }
        }
        out.push(n);
    };
    for n in items {
        match n {
            Node::Sum(inner) => inner.into_iter().for_each(&mut add),
            n => add(n),
        }
    }
    if out.len() == 1 {
        return out.remove(0);
    }
    out.sort_by_key(|n| match n {
        Node::Value(_, Kind::Number) => (0, ""),
        Node::Value(_, Kind::Percent) => (1, ""),
        Node::Value(_, k) => (2, k.unit()),
        Node::Unit(_, u) => (2, u.name()),
        _ => (3, ""),
    });
    Node::Sum(out)
}

fn make_product(items: Vec<Node>) -> Node {
    let (mut factor, mut rest) = (1.0, vec![]);
    let mut add = |n: Node| match n {
        Node::Value(v, Kind::Number) => factor *= v,
        n => rest.push(n),
    };
    for n in items {
        match n {
            Node::Product(inner) => inner.into_iter().for_each(&mut add),
            n => add(n),
        }
    }
    // `10% / 20%` is a half, of whatever they are.
    let mut n = 0;
    while let Some(Node::Value(v, k)) = rest.get(n) {
        let (v, k) = (*v, *k);
        let over = rest.iter().position(
            |o| matches!(o, Node::Invert(i) if matches!(**i, Node::Value(w, l) if l == k && w != 0.0)),
        );
        let Some(over) = over else {
            n += 1;
            continue;
        };
        if let Node::Invert(i) = &rest[over]
            && let Node::Value(w, _) = **i
        {
            factor *= v / w;
        }
        rest.remove(n.max(over));
        rest.remove(n.min(over));
        n = n.saturating_sub(usize::from(over < n));
    }
    if rest.is_empty() {
        return Node::Value(factor, Kind::Number);
    }
    if rest.len() == 1 {
        match &mut rest[0] {
            Node::Value(v, _) | Node::Unit(v, _) => {
                *v *= factor;
                return rest.remove(0);
            }
            Node::Sum(items) if factor != 1.0 => {
                let items = std::mem::take(items);
                return make_sum(
                    items
                        .into_iter()
                        .map(|n| make_product(vec![Node::Value(factor, Kind::Number), n]))
                        .collect(),
                );
            }
            _ if factor == 1.0 => return rest.remove(0),
            _ => {}
        }
    }
    if factor != 1.0 {
        rest.insert(0, Node::Value(factor, Kind::Number));
    }
    Node::Product(rest)
}

fn make_invert(n: Node) -> Node {
    match n {
        Node::Value(v, Kind::Number) => Node::Value(1.0 / v, Kind::Number),
        n => Node::Invert(Box::new(n)),
    }
}

fn make_call(f: Function, args: Vec<Node>) -> Node {
    // The larger percentage is the larger length: nobody has to know of what.
    let ordered = matches!(f, Function::Min | Function::Max | Function::Clamp);
    if args.len() == 1 && matches!(f, Function::Min | Function::Max) {
        return args
            .into_iter()
            .next()
            .unwrap_or(Node::Value(0.0, Kind::Number));
    }
    let kind = match args.first() {
        Some(Node::Value(_, k)) if *k != Kind::Percent || ordered => *k,
        _ => return Node::Call(f, args),
    };
    let mut values = Vec::with_capacity(args.len());
    for a in &args {
        match a {
            Node::Value(v, k) if *k == kind => values.push(*v),
            _ => return Node::Call(f, args),
        }
    }
    let out = match f {
        Function::Sign | Function::Progress(_) => Kind::Number,
        Function::Asin | Function::Acos | Function::Atan | Function::Atan2 => Kind::Degrees,
        _ => kind,
    };
    Node::Value(call(f, &values), out)
}

impl Kind {
    pub fn unit(self) -> &'static str {
        match self {
            Self::Number => "",
            Self::Percent => "%",
            Self::Px => "px",
            Self::Degrees => "deg",
            Self::Seconds => "s",
            Self::Hertz => "hz",
            Self::Resolution => "dppx",
            Self::Flex => "fr",
        }
    }

    /// Times the basic unit of its kind. Not for lengths.
    pub fn from_unit(name: &str) -> Option<(Self, f64)> {
        const UNITS: &[(&str, Kind, f64)] = &[
            ("deg", Kind::Degrees, 1.0),
            ("s", Kind::Seconds, 1.0),
            ("ms", Kind::Seconds, 0.001),
            ("fr", Kind::Flex, 1.0),
            ("turn", Kind::Degrees, 360.0),
            ("rad", Kind::Degrees, 180.0 / std::f64::consts::PI),
            ("grad", Kind::Degrees, 0.9),
            ("dppx", Kind::Resolution, 1.0),
            ("x", Kind::Resolution, 1.0),
            ("dpi", Kind::Resolution, 1.0 / 96.0),
            ("dpcm", Kind::Resolution, 2.54 / 96.0),
            ("hz", Kind::Hertz, 1.0),
            ("khz", Kind::Hertz, 1000.0),
        ];
        UNITS
            .iter()
            .find(|u| u.0.eq_ignore_ascii_case(name))
            .map(|u| (u.1, u.2))
    }
}

/// Exponents of each kind but `Number`: `10px * 2px / 1s` is `[0, 2, 0, -1, …]`.
type Type = [i8; 7];

fn type_of(kind: Kind) -> Type {
    let mut t = [0; 7];
    if kind != Kind::Number {
        t[kind as usize - 1] = 1;
    }
    t
}

impl Node {
    pub fn has_units(&self) -> bool {
        match self {
            Self::Value(..) => false,
            Self::Unit(_, u) => u.fixed().is_none(),
            Self::Sum(v) | Self::Product(v) | Self::Call(_, v) => v.iter().any(Self::has_units),
            Self::Invert(n) => n.has_units(),
        }
    }

    /// Units to pixels, and simplified as far as possible.
    pub fn compute(&self, cx: &Context) -> Self {
        let all = |v: &[Self]| v.iter().map(|n| n.compute(cx)).collect();
        match self {
            Self::Value(..) => self.clone(),
            Self::Unit(v, u) => Self::Value(v * f64::from(cx.unit(*u)), Kind::Px),
            Self::Sum(v) => make_sum(all(v)),
            Self::Product(v) => make_product(all(v)),
            Self::Invert(n) => make_invert(n.compute(cx)),
            Self::Call(f, v) => make_call(*f, all(v)),
        }
    }

    /// With its `calc()` around, if it needs one.
    pub fn write(&self, out: &mut String) {
        match self {
            Self::Call(..) => self.write_inner(out, false),
            _ => {
                out.push_str("calc(");
                self.write_inner(out, false);
                out.push(')');
            }
        }
    }

    fn write_inner(&self, out: &mut String, nested: bool) {
        if nested && matches!(self, Self::Sum(_) | Self::Product(_)) {
            out.push('(');
            self.write_inner(out, false);
            return out.push(')');
        }
        match self {
            Self::Value(v, k) => {
                let v = if *k == Kind::Percent { v * 100.0 } else { *v };
                write_number(v, out);
                if !v.is_finite() && *k != Kind::Number {
                    out.push_str(" * 1");
                }
                out.push_str(k.unit());
            }
            Self::Unit(v, u) => {
                write_number(*v, out);
                out.push_str(u.name());
            }
            Self::Sum(items) => {
                for (n, i) in items.iter().enumerate() {
                    if n > 0 {
                        let negative = match i {
                            Self::Value(v, _) | Self::Unit(v, _) => *v < 0.0,
                            Self::Product(p) => {
                                matches!(p.first(), Some(Self::Value(v, Kind::Number)) if *v < 0.0)
                            }
                            _ => false,
                        };
                        if negative {
                            out.push_str(" - ");
                            let minus = Self::Value(-1.0, Kind::Number);
                            make_product(vec![minus, i.clone()]).write_inner(out, true);
                            continue;
                        }
                        out.push_str(" + ");
                    }
                    i.write_inner(out, true);
                }
            }
            Self::Product(items) => {
                for (n, i) in items.iter().enumerate() {
                    match i {
                        Self::Invert(i) => {
                            out.push_str(if n > 0 { " / " } else { "1 / " });
                            i.write_inner(out, true);
                        }
                        i => {
                            if n > 0 {
                                out.push_str(" * ");
                            }
                            i.write_inner(out, true);
                        }
                    }
                }
            }
            Self::Invert(i) => {
                out.push_str("1 / ");
                i.write_inner(out, true);
            }
            Self::Call(f, args) => {
                out.push_str(f.name());
                out.push('(');
                match f {
                    Function::Round(Rounding::Up) => out.push_str("up, "),
                    Function::Round(Rounding::Down) => out.push_str("down, "),
                    Function::Round(Rounding::ToZero) => out.push_str("to-zero, "),
                    Function::Progress(false) => out.push_str("no-clamp "),
                    _ => {}
                }
                for (n, a) in args.iter().enumerate() {
                    if n > 0 {
                        out.push_str(", ");
                    }
                    a.write_inner(out, false);
                }
                out.push(')');
            }
        }
    }
}

const FUNCTIONS: &[(&str, Function)] = &[
    ("min", Function::Min),
    ("max", Function::Max),
    ("clamp", Function::Clamp),
    ("round", Function::Round(Rounding::Nearest)),
    ("mod", Function::Mod),
    ("rem", Function::Rem),
    ("abs", Function::Abs),
    ("sign", Function::Sign),
    ("hypot", Function::Hypot),
    ("sin", Function::Sin),
    ("cos", Function::Cos),
    ("tan", Function::Tan),
    ("asin", Function::Asin),
    ("acos", Function::Acos),
    ("atan", Function::Atan),
    ("atan2", Function::Atan2),
    ("pow", Function::Pow),
    ("sqrt", Function::Sqrt),
    ("log", Function::Log),
    ("exp", Function::Exp),
    ("progress", Function::Progress(true)),
];

impl Function {
    fn name(self) -> &'static str {
        let same = |f: &Self| std::mem::discriminant(f) == std::mem::discriminant(&self);
        FUNCTIONS.iter().find(|f| same(&f.1)).map_or("", |f| f.0)
    }
}

const MAX_DEPTH: u32 = 64;
/// Adding them up compares each one with the rest.
const MAX_TERMS: usize = 1000;

/// If a math function comes, its tree, as long as it measures `want`. With `percent`, percentages measure that.
pub(crate) fn parse(p: &mut Parser, want: Kind, percent: Option<Kind>) -> Option<Node> {
    if !matches!(p.peek()?, Token::Function(_)) {
        return None;
    }
    p.attempt(|p| {
        let (node, t) = function(p, percent, 0)?;
        (t == type_of(want)).then_some(node)
    })
}

fn function(p: &mut Parser, percent: Option<Kind>, depth: u32) -> Option<(Node, Type)> {
    if depth > MAX_DEPTH {
        return None;
    }
    let (name, mut inner) = p.any_function()?;
    let p = &mut inner;
    let (node, t) =
        if name.eq_ignore_ascii_case("calc") || name.eq_ignore_ascii_case("-webkit-calc") {
            sum(p, percent, depth)?
        } else {
            let f = FUNCTIONS.iter().find(|f| f.0.eq_ignore_ascii_case(name))?.1;
            call_with_arguments(p, f, percent, depth)?
        };
    p.at_end().then_some((node, t))
}

fn call_with_arguments(
    p: &mut Parser,
    mut f: Function,
    percent: Option<Kind>,
    depth: u32,
) -> Option<(Node, Type)> {
    const NUMBER: Type = [0; 7];
    if f == Function::Clamp {
        let low = if p.ident("none") {
            None
        } else {
            Some(sum(p, percent, depth)?)
        };
        p.comma().then_some(())?;
        let (middle, t) = sum(p, percent, depth)?;
        p.comma().then_some(())?;
        let high = if p.ident("none") {
            None
        } else {
            Some(sum(p, percent, depth)?)
        };
        if [&low, &high].into_iter().flatten().any(|e| e.1 != t) {
            return None;
        }
        let node = match (low, high) {
            (Some(a), Some(b)) => make_call(Function::Clamp, vec![a.0, middle, b.0]),
            (Some(a), None) => make_call(Function::Max, vec![a.0, middle]),
            (None, Some(b)) => make_call(Function::Min, vec![middle, b.0]),
            (None, None) => middle,
        };
        return Some((node, t));
    }
    if let Function::Round(how) = &mut f {
        const HOW: [Rounding; 4] = [
            Rounding::Nearest,
            Rounding::Up,
            Rounding::Down,
            Rounding::ToZero,
        ];
        if let Some(n) = p.one_of(&["nearest", "up", "down", "to-zero"]) {
            *how = HOW[n];
            p.comma().then_some(())?;
        }
    }
    if let Function::Progress(clamp) = &mut f {
        *clamp = !p.ident("no-clamp");
    }
    let args = p.list(|p| sum(p, percent, depth))?;
    let t = args[0].1;
    if args.iter().any(|a| a.1 != t) {
        return None;
    }
    let mut nodes: Vec<Node> = args.into_iter().map(|a| a.0).collect();
    let n = nodes.len();
    let (ok, out) = match f {
        Function::Min | Function::Max | Function::Hypot => (true, t),
        Function::Round(_) => {
            // Without a step, it is 1.
            (n == 2 || (n == 1 && t == NUMBER), t)
        }
        Function::Mod | Function::Rem => (n == 2, t),
        Function::Abs => (n == 1, t),
        Function::Sign => (n == 1, NUMBER),
        Function::Progress(_) => (n == 3, NUMBER),
        Function::Sin | Function::Cos | Function::Tan => {
            let angle = t == type_of(Kind::Degrees);
            if angle && n == 1 {
                let one = nodes.remove(0);
                // Without units left it is a number: `sin()` wants radians.
                let radians = std::f64::consts::PI / 180.0;
                nodes.push(match one {
                    Node::Value(v, _) => Node::Value(v * radians, Kind::Number),
                    n => Node::Product(vec![Node::Value(radians, Kind::Number), n]),
                });
            }
            (n == 1 && (angle || t == NUMBER), NUMBER)
        }
        Function::Asin | Function::Acos | Function::Atan => {
            (n == 1 && t == NUMBER, type_of(Kind::Degrees))
        }
        Function::Atan2 => (n == 2, type_of(Kind::Degrees)),
        Function::Pow => (n == 2 && t == NUMBER, NUMBER),
        Function::Sqrt | Function::Exp => (n == 1 && t == NUMBER, NUMBER),
        Function::Log => (n <= 2 && t == NUMBER, NUMBER),
        Function::Clamp => (false, t),
    };
    ok.then(|| (make_call(f, nodes), out))
}

fn sum(p: &mut Parser, percent: Option<Kind>, depth: u32) -> Option<(Node, Type)> {
    let (first, t) = product(p, percent, depth)?;
    let mut items = vec![first];
    loop {
        let back = *p;
        // The sign needs a space on each side.
        let sign = match (p.raw(), p.raw(), p.raw()) {
            (Some(Token::Space), Some(Token::Delim(c @ ('+' | '-'))), Some(Token::Space)) => *c,
            _ => {
                *p = back;
                break;
            }
        };
        let (n, other) = product(p, percent, depth)?;
        if other != t || items.len() > MAX_TERMS {
            return None;
        }
        items.push(if sign == '-' {
            make_product(vec![Node::Value(-1.0, Kind::Number), n])
        } else {
            n
        });
    }
    Some((
        if items.len() == 1 {
            items.remove(0)
        } else {
            make_sum(items)
        },
        t,
    ))
}

fn product(p: &mut Parser, percent: Option<Kind>, depth: u32) -> Option<(Node, Type)> {
    let (first, mut t) = value(p, percent, depth)?;
    let mut items = vec![first];
    loop {
        let divide = if p.delim('*') {
            false
        } else if p.delim('/') {
            true
        } else {
            break;
        };
        let (n, other) = value(p, percent, depth)?;
        for (a, b) in t.iter_mut().zip(other) {
            *a = if divide {
                a.checked_sub(b)?
            } else {
                a.checked_add(b)?
            };
        }
        items.push(if divide { make_invert(n) } else { n });
    }
    if items.len() == 1 {
        return Some((items.remove(0), t));
    }
    let node = make_product(items);
    // `10px / 2px` is a number, and it can be known now.
    let plain = t == [0; 7] && !node.has_units() && !node.has_percent();
    Some((
        if plain {
            Node::Value(node.resolve(0.0), Kind::Number)
        } else {
            node
        },
        t,
    ))
}

fn value(p: &mut Parser, percent: Option<Kind>, depth: u32) -> Option<(Node, Type)> {
    let back = *p;
    let node = match p.next()? {
        Token::Number(v, _) => Node::Value(*v, Kind::Number),
        Token::Percentage(v) => {
            let n = Node::Value(v / 100.0, Kind::Percent);
            return Some((n, type_of(percent.unwrap_or(Kind::Percent))));
        }
        Token::Dimension(v, _, unit) => match Unit::from_name(unit) {
            Some(u) => {
                let n = match u.fixed() {
                    Some(px) => Node::Value(v * f64::from(px), Kind::Px),
                    None => Node::Unit(*v, u),
                };
                return Some((n, type_of(Kind::Px)));
            }
            None => {
                let (kind, times) = Kind::from_unit(unit)?;
                return Some((Node::Value(v * times, kind), type_of(kind)));
            }
        },
        Token::Ident(name) => {
            let v = match () {
                () if name.eq_ignore_ascii_case("pi") => std::f64::consts::PI,
                () if name.eq_ignore_ascii_case("e") => std::f64::consts::E,
                () if name.eq_ignore_ascii_case("infinity") => f64::INFINITY,
                () if name.eq_ignore_ascii_case("-infinity") => f64::NEG_INFINITY,
                () if name.eq_ignore_ascii_case("nan") => f64::NAN,
                () => {
                    let channels = p.options.channels.as_ref()?;
                    let c = channels.iter().find(|c| name.eq_ignore_ascii_case(c.0))?;
                    f64::from(c.1)
                }
            };
            Node::Value(v, Kind::Number)
        }
        Token::Paren => {
            if depth >= MAX_DEPTH {
                return None;
            }
            let mut inner = p.inside();
            let r = sum(&mut inner, percent, depth + 1)?;
            return inner.at_end().then_some(r);
        }
        Token::Function(_) => {
            *p = back;
            return function(p, percent, depth + 1);
        }
        _ => return None,
    };
    Some((node, [0; 7]))
}

/// `a` times `x` plus `b` times `y`.
pub(crate) fn weighted(x: Node, a: f32, y: Node, b: f32) -> Node {
    let times = |n, v: f32| make_product(vec![Node::Value(f64::from(v), Kind::Number), n]);
    let (x, y) = (times(x, a), times(y, b));
    // An animation that starts over from where it was would make the tree grow forever.
    if x.size() + y.size() > 200 {
        y
    } else {
        make_sum(vec![x, y])
    }
}

impl Node {
    fn size(&self) -> usize {
        match self {
            Self::Value(..) | Self::Unit(..) => 1,
            Self::Sum(v) | Self::Product(v) | Self::Call(_, v) => {
                1 + v.iter().map(Self::size).sum::<usize>()
            }
            Self::Invert(n) => 1 + n.size(),
        }
    }
}
