//! The options of the methods of `Temporal`.
use super::iso::*;
use super::*;

/// Which units a method takes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Date,
    Time,
    Both,
}
impl Group {
    fn has(self, u: Unit) -> bool {
        match self {
            Group::Date => u.is_date(),
            Group::Time => !u.is_date(),
            Group::Both => true,
        }
    }
}
/// What an option with a unit says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Asked {
    Nothing,
    Auto,
    Unit(Unit),
}
/// What to do with the difference that a text or an object says, if its zone does not have it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Offset {
    Prefer,
    Use,
    Ignore,
    Reject,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    Auto,
    Always,
    Never,
    Critical,
}

impl Cx {
    pub(super) fn options_object(&mut self, v: Value) -> JsResult<Option<Object>> {
        if v.is_undefined() {
            return Ok(None);
        }
        match v.as_object() {
            Some(o) => Ok(Some(o)),
            None => Err(self.type_error("The options must be an object")),
        }
    }
    fn opt(&mut self, o: Option<Object>, name: &str) -> JsResult {
        let Some(o) = o else {
            return Ok(Value::UNDEFINED);
        };
        let k = self.key(name);
        self.get(o, k)
    }
    fn opt_of<X: Copy>(
        &mut self,
        o: Option<Object>,
        name: &str,
        list: &[(&str, X)],
        default: X,
    ) -> JsResult<X> {
        let v = self.opt(o, name)?;
        if v.is_undefined() {
            return Ok(default);
        }
        let s = self.to_rust_string(v)?;
        match list.iter().find(|x| x.0 == s) {
            Some(x) => Ok(x.1),
            None => Err(self.range_error(format!("Value {s} out of range for option {name}"))),
        }
    }
    /// Whether what does not exist is an error, instead of the nearest thing.
    pub(super) fn overflow(&mut self, v: Value) -> JsResult<bool> {
        let o = self.options_object(v)?;
        self.overflow_of(o)
    }
    pub(super) fn overflow_of(&mut self, o: Option<Object>) -> JsResult<bool> {
        self.opt_of(
            o,
            "overflow",
            &[("constrain", false), ("reject", true)],
            false,
        )
    }
    pub(super) fn disambiguation(&mut self, o: Option<Object>) -> JsResult<Clash> {
        let list = [
            ("compatible", Clash::Compatible),
            ("earlier", Clash::Earlier),
            ("later", Clash::Later),
            ("reject", Clash::Reject),
        ];
        self.opt_of(o, "disambiguation", &list, Clash::Compatible)
    }
    pub(super) fn offset_option(&mut self, o: Option<Object>, default: Offset) -> JsResult<Offset> {
        let list = [
            ("prefer", Offset::Prefer),
            ("use", Offset::Use),
            ("ignore", Offset::Ignore),
            ("reject", Offset::Reject),
        ];
        self.opt_of(o, "offset", &list, default)
    }
    pub(super) fn show_option(
        &mut self,
        o: Option<Object>,
        name: &str,
        allowed: &[Show],
    ) -> JsResult<Show> {
        let list = [
            ("auto", Show::Auto),
            ("always", Show::Always),
            ("never", Show::Never),
            ("critical", Show::Critical),
        ];
        let list: Vec<_> = list
            .into_iter()
            .filter(|x| allowed.contains(&x.1))
            .collect();
        self.opt_of(o, name, &list, Show::Auto)
    }
    pub(super) fn show_calendar(&mut self, o: Option<Object>) -> JsResult<Show> {
        let all = [Show::Auto, Show::Always, Show::Never, Show::Critical];
        self.show_option(o, "calendarName", &all)
    }
    pub(super) fn rounding_mode(&mut self, o: Option<Object>, default: Mode) -> JsResult<Mode> {
        self.opt_of(o, "roundingMode", &Mode::NAMES, default)
    }
    pub(super) fn increment(&mut self, o: Option<Object>) -> JsResult<i128> {
        let v = self.opt(o, "roundingIncrement")?;
        if v.is_undefined() {
            return Ok(1);
        }
        let n = self.int_arg(v)?;
        if !(1.0..=1e9).contains(&n) {
            return Err(self.range_error("roundingIncrement is out of range"));
        }
        Ok(n as i128)
    }
    pub(super) fn unit(&mut self, o: Option<Object>, name: &str) -> JsResult<Asked> {
        let v = self.opt(o, name)?;
        if v.is_undefined() {
            return Ok(Asked::Nothing);
        }
        let s = self.to_rust_string(v)?;
        self.unit_named(&s)
    }
    pub(super) fn unit_named(&mut self, s: &str) -> JsResult<Asked> {
        if s == "auto" {
            return Ok(Asked::Auto);
        }
        match UNITS.iter().find(|u| u.1 == s || u.2 == s) {
            Some(u) => Ok(Asked::Unit(u.0)),
            None => Err(self.range_error(format!("Unknown unit '{s}'"))),
        }
    }
    fn wrong_unit(&mut self) -> Error {
        self.range_error("That unit cannot be used here")
    }
    /// A unit of the group, or the one that is said apart.
    pub(super) fn check_unit(
        &mut self,
        u: Asked,
        group: Group,
        also: Option<Unit>,
    ) -> JsResult<()> {
        match u {
            Asked::Unit(u) if !group.has(u) && also != Some(u) => Err(self.wrong_unit()),
            Asked::Auto => Err(self.wrong_unit()),
            _ => Ok(()),
        }
    }
    /// The increment has to divide the next unit, and be less than it.
    pub(super) fn check_increment(&mut self, n: i128, max: i128, inclusive: bool) -> JsResult<()> {
        if n > max || n == max && !inclusive || max % n != 0 {
            return Err(self.range_error("roundingIncrement does not divide the next unit"));
        }
        Ok(())
    }
    /// The options of `since` and `until`.
    pub(super) fn difference_options(
        &mut self,
        v: Value,
        since: bool,
        group: Group,
        not: &[Unit],
        smallest: Unit,
        largest: Unit,
    ) -> JsResult<Rounding> {
        let o = self.options_object(v)?;
        let big = self.unit(o, "largestUnit")?;
        let step = self.increment(o)?;
        let mode = self.rounding_mode(o, Mode::Trunc)?;
        let small = self.unit(o, "smallestUnit")?;
        if big != Asked::Auto {
            self.check_unit(big, group, None)?;
        }
        self.check_unit(small, group, None)?;
        let smallest = match small {
            Asked::Unit(u) => u,
            _ => smallest,
        };
        let largest = match big {
            Asked::Unit(u) => u,
            _ => largest.min(smallest),
        };
        if not.contains(&smallest) || not.contains(&largest) {
            return Err(self.wrong_unit());
        }
        if largest > smallest {
            return Err(self.range_error("largestUnit is smaller than smallestUnit"));
        }
        if let Some(max) = smallest.maximum() {
            self.check_increment(step, max, false)?;
        }
        Ok(Rounding {
            largest,
            smallest,
            step,
            mode: if since { mode.negate() } else { mode },
        })
    }
    /// The argument of `round`: a unit, or the options with one.
    pub(super) fn round_options(
        &mut self,
        v: Value,
        group: Group,
        also: Option<Unit>,
    ) -> JsResult<(Unit, i128, Mode)> {
        if v.is_undefined() {
            return Err(self.type_error("smallestUnit is required"));
        }
        let (step, mode, u) = if v.is_string() {
            let s = self.to_rust_string(v)?;
            (1, Mode::HalfExpand, self.unit_named(&s)?)
        } else {
            let o = self.options_object(v)?;
            let step = self.increment(o)?;
            let mode = self.rounding_mode(o, Mode::HalfExpand)?;
            (step, mode, self.unit(o, "smallestUnit")?)
        };
        self.check_unit(u, group, also)?;
        match u {
            Asked::Unit(u) => Ok((u, step, mode)),
            _ => Err(self.range_error("smallestUnit is required")),
        }
    }
    /// `fractionalSecondDigits`, before `roundingMode` and `smallestUnit`.
    pub(super) fn digits_option(&mut self, o: Option<Object>) -> JsResult<Digits> {
        let v = self.opt(o, "fractionalSecondDigits")?;
        if v.is_undefined() {
            return Ok(Digits::Auto);
        }
        if let Some(n) = v.as_number() {
            let n = n.floor();
            if (0.0..=9.0).contains(&n) {
                return Ok(Digits::Just(n as u32));
            }
        } else if self.to_rust_string(v)? == "auto" {
            return Ok(Digits::Auto);
        }
        Err(self.range_error("fractionalSecondDigits is out of range"))
    }
    /// What to show, and to which multiple of nanoseconds to round.
    pub(super) fn precision(&mut self, digits: Digits, u: Asked) -> JsResult<(Digits, i128)> {
        self.check_unit(u, Group::Time, None)?;
        Ok(match u {
            Asked::Unit(Unit::Hour) => return Err(self.wrong_unit()),
            Asked::Unit(Unit::Minute) => (Digits::Minute, Unit::Minute.length()),
            Asked::Unit(u) => {
                let n = match u {
                    Unit::Second => 0,
                    Unit::Milli => 3,
                    Unit::Micro => 6,
                    _ => 9,
                };
                (Digits::Just(n), u.length())
            }
            _ => match digits {
                Digits::Just(n) => (digits, 10i128.pow(9 - n)),
                _ => (digits, 1),
            },
        })
    }
}
/// The calendar at the end of a text.
pub fn calendar_text(c: Cal, show: Show) -> String {
    if show == Show::Never || show == Show::Auto && c == Cal::Iso {
        return String::new();
    }
    let mark = if show == Show::Critical { "!" } else { "" };
    format!("[{mark}u-ca={}]", c.id())
}
