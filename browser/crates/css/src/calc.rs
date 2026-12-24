//! Units and `calc()`.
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
    let _ = write!(out, "{v:.6}");
    while out.ends_with('0') {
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
