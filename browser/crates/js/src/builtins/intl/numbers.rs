//! `Intl.NumberFormat`: works on the decimal digits of the number, so that it rounds what is written.
use super::*;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Digits {
    pub integer: u32,
    /// Least and most fraction digits.
    pub fraction: Option<(u32, u32)>,
    pub significant: Option<(u32, u32)>,
    pub increment: u32,
    pub mode: &'static str,
    pub priority: &'static str,
    pub zeros: &'static str,
}
#[derive(Clone, Debug)]
pub(crate) struct Format {
    pub loc: Loc,
    pub style: &'static str,
    pub currency: String,
    pub currency_display: &'static str,
    pub accounting: bool,
    pub unit: String,
    pub unit_display: &'static str,
    pub notation: &'static str,
    pub compact: &'static str,
    pub grouping: &'static str,
    pub sign: &'static str,
    pub digits: Digits,
}
/// A decimal number: `0.d1d2d3… × 10^point`, without zeros at either end.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Decimal {
    pub neg: bool,
    pub class: Class,
    pub digits: Vec<u8>,
    pub point: i64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Class {
    Finite,
    Infinite,
    Nan,
}

/// Code, fraction digits, symbol in English, symbol in Spanish, and names of one and of many in both languages.
/// An empty symbol means that the code is written.
type Currency = (
    &'static str,
    u32,
    &'static str,
    &'static str,
    [&'static str; 4],
);
#[rustfmt::skip]
pub(super) const CURRENCIES: [Currency; 46] = [
    ("ARS", 2, "", "", ["Argentine peso", "Argentine pesos", "peso argentino", "pesos argentinos"]),
    ("AUD", 2, "A$", "", ["Australian dollar", "Australian dollars", "dólar australiano", "dólares australianos"]),
    ("BHD", 3, "", "", ["Bahraini dinar", "Bahraini dinars", "dinar bareiní", "dinares bareiníes"]),
    ("BOB", 2, "", "", ["Bolivian boliviano", "Bolivian bolivianos", "boliviano", "bolivianos"]),
    ("BRL", 2, "R$", "", ["Brazilian real", "Brazilian reals", "real brasileño", "reales brasileños"]),
    ("CAD", 2, "CA$", "", ["Canadian dollar", "Canadian dollars", "dólar canadiense", "dólares canadienses"]),
    ("CHF", 2, "", "", ["Swiss franc", "Swiss francs", "franco suizo", "francos suizos"]),
    ("CLF", 4, "", "", ["Chilean unit of account (UF)", "Chilean units of account (UF)", "unidad de fomento", "unidades de fomento"]),
    ("CLP", 0, "", "", ["Chilean peso", "Chilean pesos", "peso chileno", "pesos chilenos"]),
    ("CNY", 2, "CN¥", "", ["Chinese yuan", "Chinese yuan", "yuan", "yuanes"]),
    ("COP", 2, "", "", ["Colombian peso", "Colombian pesos", "peso colombiano", "pesos colombianos"]),
    ("CRC", 2, "", "", ["Costa Rican colón", "Costa Rican colóns", "colón costarricense", "colones costarricenses"]),
    ("CUP", 2, "", "", ["Cuban peso", "Cuban pesos", "peso cubano", "pesos cubanos"]),
    ("CZK", 2, "", "", ["Czech koruna", "Czech korunas", "corona checa", "coronas checas"]),
    ("DKK", 2, "", "", ["Danish krone", "Danish kroner", "corona danesa", "coronas danesas"]),
    ("DOP", 2, "", "", ["Dominican peso", "Dominican pesos", "peso dominicano", "pesos dominicanos"]),
    ("EUR", 2, "€", "€", ["euro", "euros", "euro", "euros"]),
    ("GBP", 2, "£", "", ["British pound", "British pounds", "libra esterlina", "libras esterlinas"]),
    ("GTQ", 2, "", "", ["Guatemalan quetzal", "Guatemalan quetzals", "quetzal guatemalteco", "quetzales guatemaltecos"]),
    ("HNL", 2, "", "", ["Honduran lempira", "Honduran lempiras", "lempira hondureño", "lempiras hondureños"]),
    ("HUF", 2, "", "", ["Hungarian forint", "Hungarian forints", "forinto húngaro", "forintos húngaros"]),
    ("INR", 2, "₹", "", ["Indian rupee", "Indian rupees", "rupia india", "rupias indias"]),
    ("ISK", 0, "", "", ["Icelandic króna", "Icelandic krónur", "corona islandesa", "coronas islandesas"]),
    ("JOD", 3, "", "", ["Jordanian dinar", "Jordanian dinars", "dinar jordano", "dinares jordanos"]),
    ("JPY", 0, "¥", "", ["Japanese yen", "Japanese yen", "yen", "yenes"]),
    ("KRW", 0, "₩", "", ["South Korean won", "South Korean won", "won surcoreano", "wones surcoreanos"]),
    ("KWD", 3, "", "", ["Kuwaiti dinar", "Kuwaiti dinars", "dinar kuwaití", "dinares kuwaitíes"]),
    ("MXN", 2, "MX$", "", ["Mexican peso", "Mexican pesos", "peso mexicano", "pesos mexicanos"]),
    ("NIO", 2, "", "", ["Nicaraguan córdoba", "Nicaraguan córdobas", "córdoba nicaragüense", "córdobas nicaragüenses"]),
    ("NOK", 2, "", "", ["Norwegian krone", "Norwegian kroner", "corona noruega", "coronas noruegas"]),
    ("NZD", 2, "NZ$", "", ["New Zealand dollar", "New Zealand dollars", "dólar neozelandés", "dólares neozelandeses"]),
    ("OMR", 3, "", "", ["Omani rial", "Omani rials", "rial omaní", "riales omaníes"]),
    ("PAB", 2, "", "", ["Panamanian balboa", "Panamanian balboas", "balboa panameño", "balboas panameños"]),
    ("PEN", 2, "", "", ["Peruvian sol", "Peruvian soles", "sol peruano", "soles peruanos"]),
    ("PLN", 2, "", "", ["Polish zloty", "Polish zlotys", "esloti", "eslotis"]),
    ("PYG", 0, "", "", ["Paraguayan guarani", "Paraguayan guaranis", "guaraní paraguayo", "guaraníes paraguayos"]),
    ("RUB", 2, "", "", ["Russian ruble", "Russian rubles", "rublo ruso", "rublos rusos"]),
    ("SEK", 2, "", "", ["Swedish krona", "Swedish kronor", "corona sueca", "coronas suecas"]),
    ("TND", 3, "", "", ["Tunisian dinar", "Tunisian dinars", "dinar tunecino", "dinares tunecinos"]),
    ("TRY", 2, "", "", ["Turkish lira", "Turkish Lira", "lira turca", "liras turcas"]),
    ("USD", 2, "$", "US$", ["US dollar", "US dollars", "dólar estadounidense", "dólares estadounidenses"]),
    ("UYU", 2, "", "", ["Uruguayan peso", "Uruguayan pesos", "peso uruguayo", "pesos uruguayos"]),
    ("VES", 2, "", "", ["Venezuelan bolívar", "Venezuelan bolívars", "bolívar venezolano", "bolívares venezolanos"]),
    ("VND", 0, "₫", "", ["Vietnamese dong", "Vietnamese dong", "dong", "dongs"]),
    ("XAF", 0, "FCFA", "", ["Central African CFA franc", "Central African CFA francs", "franco CFA BEAC", "francos CFA BEAC"]),
    ("ZAR", 2, "", "", ["South African rand", "South African rand", "rand", "rands"]),
];
/// The currency of each country, whose symbol is written there without its country.
const LOCAL: [(&str, &str, &str); 31] = [
    ("US", "USD", "$"),
    ("GB", "GBP", "£"),
    ("AU", "AUD", "$"),
    ("CA", "CAD", "$"),
    ("NZ", "NZD", "$"),
    ("ZA", "ZAR", "R"),
    ("IN", "INR", "₹"),
    ("IE", "EUR", "€"),
    ("ES", "EUR", "€"),
    ("MX", "MXN", "$"),
    ("PE", "PEN", "S/"),
    ("AR", "ARS", "$"),
    ("CO", "COP", "$"),
    ("CL", "CLP", "$"),
    ("EC", "USD", "$"),
    ("BO", "BOB", "Bs"),
    ("UY", "UYU", "$"),
    ("PY", "PYG", "Gs."),
    ("VE", "VES", "Bs.S"),
    ("CR", "CRC", "₡"),
    ("GT", "GTQ", "Q"),
    ("HN", "HNL", "L"),
    ("SV", "USD", "$"),
    ("NI", "NIO", "C$"),
    ("PA", "PAB", "B/."),
    ("DO", "DOP", "RD$"),
    ("PR", "USD", "$"),
    ("CU", "CUP", "$"),
    ("PA", "USD", "USD"),
    ("US", "JPY", "¥"),
    ("MX", "USD", "USD"),
];
/// Unit, short in English (one, many), long in English, short in Spanish, long in Spanish.
type Unit = (
    &'static str,
    [&'static str; 2],
    [&'static str; 2],
    &'static str,
    [&'static str; 2],
);
#[rustfmt::skip]
pub(super) const UNITS: [Unit; 45] = [
    ("acre", [" ac", " ac"], ["acre", "acres"], "ac", ["acre", "acres"]),
    ("bit", [" bit", " bit"], ["bit", "bits"], "b", ["bit", "bits"]),
    ("byte", [" byte", " byte"], ["byte", "bytes"], "B", ["byte", "bytes"]),
    ("celsius", ["°C", "°C"], ["degree Celsius", "degrees Celsius"], "°C", ["grado Celsius", "grados Celsius"]),
    ("centimeter", [" cm", " cm"], ["centimeter", "centimeters"], "cm", ["centímetro", "centímetros"]),
    ("day", [" day", " days"], ["day", "days"], "d", ["día", "días"]),
    ("degree", [" deg", " deg"], ["degree", "degrees"], "°", ["grado", "grados"]),
    ("fahrenheit", ["°F", "°F"], ["degree Fahrenheit", "degrees Fahrenheit"], "°F", ["grado Fahrenheit", "grados Fahrenheit"]),
    ("fluid-ounce", [" fl oz", " fl oz"], ["fluid ounce", "fluid ounces"], "fl oz", ["onza líquida", "onzas líquidas"]),
    ("foot", [" ft", " ft"], ["foot", "feet"], "ft", ["pie", "pies"]),
    ("gallon", [" gal", " gal"], ["gallon", "gallons"], "gal", ["galón", "galones"]),
    ("gigabit", [" Gb", " Gb"], ["gigabit", "gigabits"], "Gb", ["gigabit", "gigabits"]),
    ("gigabyte", [" GB", " GB"], ["gigabyte", "gigabytes"], "GB", ["gigabyte", "gigabytes"]),
    ("gram", [" g", " g"], ["gram", "grams"], "g", ["gramo", "gramos"]),
    ("hectare", [" ha", " ha"], ["hectare", "hectares"], "ha", ["hectárea", "hectáreas"]),
    ("hour", [" hr", " hr"], ["hour", "hours"], "h", ["hora", "horas"]),
    ("inch", [" in", " in"], ["inch", "inches"], "in", ["pulgada", "pulgadas"]),
    ("kilobit", [" kb", " kb"], ["kilobit", "kilobits"], "kb", ["kilobit", "kilobits"]),
    ("kilobyte", [" kB", " kB"], ["kilobyte", "kilobytes"], "kB", ["kilobyte", "kilobytes"]),
    ("kilogram", [" kg", " kg"], ["kilogram", "kilograms"], "kg", ["kilogramo", "kilogramos"]),
    ("kilometer", [" km", " km"], ["kilometer", "kilometers"], "km", ["kilómetro", "kilómetros"]),
    ("liter", [" L", " L"], ["liter", "liters"], "l", ["litro", "litros"]),
    ("megabit", [" Mb", " Mb"], ["megabit", "megabits"], "Mb", ["megabit", "megabits"]),
    ("megabyte", [" MB", " MB"], ["megabyte", "megabytes"], "MB", ["megabyte", "megabytes"]),
    ("meter", [" m", " m"], ["meter", "meters"], "m", ["metro", "metros"]),
    ("microsecond", [" μs", " μs"], ["microsecond", "microseconds"], "μs", ["microsegundo", "microsegundos"]),
    ("mile", [" mi", " mi"], ["mile", "miles"], "mi", ["milla", "millas"]),
    ("mile-scandinavian", [" smi", " smi"], ["mile-scandinavian", "miles-scandinavian"], "mi esc.", ["milla escandinava", "millas escandinavas"]),
    ("milliliter", [" mL", " mL"], ["milliliter", "milliliters"], "ml", ["mililitro", "mililitros"]),
    ("millimeter", [" mm", " mm"], ["millimeter", "millimeters"], "mm", ["milímetro", "milímetros"]),
    ("millisecond", [" ms", " ms"], ["millisecond", "milliseconds"], "ms", ["milisegundo", "milisegundos"]),
    ("minute", [" min", " min"], ["minute", "minutes"], "min", ["minuto", "minutos"]),
    ("month", [" mth", " mths"], ["month", "months"], "m.", ["mes", "meses"]),
    ("nanosecond", [" ns", " ns"], ["nanosecond", "nanoseconds"], "ns", ["nanosegundo", "nanosegundos"]),
    ("ounce", [" oz", " oz"], ["ounce", "ounces"], "oz", ["onza", "onzas"]),
    ("percent", ["%", "%"], ["percent", "percent"], "%", ["por ciento", "por ciento"]),
    ("petabyte", [" PB", " PB"], ["petabyte", "petabytes"], "PB", ["petabyte", "petabytes"]),
    ("pound", [" lb", " lb"], ["pound", "pounds"], "lb", ["libra", "libras"]),
    ("second", [" sec", " sec"], ["second", "seconds"], "s", ["segundo", "segundos"]),
    ("stone", [" st", " st"], ["stone", "stones"], "st", ["stone", "stones"]),
    ("terabit", [" Tb", " Tb"], ["terabit", "terabits"], "Tb", ["terabit", "terabits"]),
    ("terabyte", [" TB", " TB"], ["terabyte", "terabytes"], "TB", ["terabyte", "terabytes"]),
    ("week", [" wk", " wks"], ["week", "weeks"], "sem.", ["semana", "semanas"]),
    ("yard", [" yd", " yd"], ["yard", "yards"], "yd", ["yarda", "yardas"]),
    ("year", [" yr", " yrs"], ["year", "years"], "a.", ["año", "años"]),
];
/// The letter of the narrow forms in English, where it is not the short one without its space.
const NARROW: [(&str, &str); 13] = [
    ("day", "d"),
    ("hour", "h"),
    ("minute", "m"),
    ("second", "s"),
    ("week", "w"),
    ("month", "m"),
    ("year", "y"),
    ("foot", "′"),
    ("inch", "″"),
    ("degree", "°"),
    ("byte", "B"),
    ("pound", "#"),
    ("celsius", "°C"),
];

impl Decimal {
    pub fn zero() -> Decimal {
        Decimal {
            neg: false,
            class: Class::Finite,
            digits: vec![],
            point: 0,
        }
    }
    fn trim(mut self) -> Decimal {
        let n = self.digits.iter().take_while(|d| **d == 0).count();
        self.digits.drain(..n);
        self.point -= n as i64;
        while self.digits.last() == Some(&0) {
            self.digits.pop();
        }
        if self.digits.is_empty() {
            self.point = 0;
        }
        self
    }
    pub fn from_f64(f: f64) -> Decimal {
        let z = Decimal {
            neg: f.is_sign_negative(),
            ..Decimal::zero()
        };
        if f.is_nan() {
            return Decimal {
                class: Class::Nan,
                neg: false,
                ..z
            };
        }
        if f.is_infinite() {
            return Decimal {
                class: Class::Infinite,
                ..z
            };
        }
        if f == 0.0 {
            return z;
        }
        let (d, p) = crate::convert::digits(f.abs());
        Decimal {
            digits: d.iter().map(|b| b - b'0').collect(),
            point: p as i64,
            ..z
        }
        .trim()
    }
    /// From digits with an optional point and exponent, already checked to be a number of JavaScript.
    pub fn parse(s: &str) -> Decimal {
        let (neg, s) = match s.strip_prefix('-') {
            Some(s) => (true, s),
            None => (false, s.strip_prefix('+').unwrap_or(s)),
        };
        let (m, e) = s.split_once(['e', 'E']).unwrap_or((s, "0"));
        let (i, f) = m.split_once('.').unwrap_or((m, ""));
        let digits = i
            .bytes()
            .chain(f.bytes())
            .map(|b| b.wrapping_sub(b'0').min(9))
            .collect();
        let point = i.len() as i64 + e.parse::<i64>().unwrap_or(0).clamp(-1 << 40, 1 << 40);
        Decimal {
            neg,
            class: Class::Finite,
            digits,
            point,
        }
        .trim()
    }
    pub fn is_zero(&self) -> bool {
        self.class == Class::Finite && self.digits.is_empty()
    }
    /// The digit in the place of `10^p`.
    pub fn digit(&self, p: i64) -> u8 {
        let i = self.point - 1 - p;
        if i < 0 {
            0
        } else {
            self.digits.get(i as usize).copied().unwrap_or(0)
        }
    }
    /// A multiple of `step × 10^place`, chosen by `mode`.
    fn round(&self, place: i64, step: u32, mode: &str) -> Decimal {
        if self.class != Class::Finite || self.digits.is_empty() {
            return self.clone();
        }
        let kept = (self.point - place).max(0) as usize;
        if step == 1 && kept >= self.digits.len() {
            return self.clone();
        }
        // The whole part in units of `10^place`, what is left of it over `step`, and the fraction.
        let mut n: Vec<u8> = (0..kept)
            .map(|i| self.digits.get(i).copied().unwrap_or(0))
            .collect();
        let rest = n.iter().fold(0, |r, d| (r * 10 + *d as u32) % step);
        let first = if self.point < place {
            0
        } else {
            self.digits.get(kept).copied().unwrap_or(0) as u32
        };
        let deep = self.point < place || self.digits.len() > kept + 1;
        let exact = rest == 0 && first == 0 && !deep;
        if exact {
            return self.clone();
        }
        // Twenty times the rest, against ten times the step.
        let twice = (rest * 10 + first) * 2;
        let half = (twice + deep as u32).cmp(&(step * 10));
        let even = {
            // The quotient over the step.
            let mut r = 0;
            let mut last = 0;
            for d in &n {
                let v = r * 10 + *d as u32;
                last = v / step;
                r = v % step;
            }
            last % 2 == 0
        };
        let up = match (mode, half) {
            ("ceil", _) => !self.neg,
            ("floor", _) => self.neg,
            ("expand", _) => true,
            ("trunc", _) => false,
            (_, std::cmp::Ordering::Greater) => true,
            (_, std::cmp::Ordering::Less) => false,
            ("halfCeil", _) => !self.neg,
            ("halfFloor", _) => self.neg,
            ("halfTrunc", _) => false,
            ("halfEven", _) => !even,
            _ => true,
        };
        let mut borrow = rest;
        let mut i = n.len();
        while borrow > 0 && i > 0 {
            i -= 1;
            let sub = borrow % 10;
            borrow /= 10;
            if (n[i] as u32) < sub {
                n[i] += 10;
                borrow += 1;
            }
            n[i] -= sub as u8;
        }
        let mut carry = if up { step } else { 0 };
        let mut i = n.len();
        let mut grown = 0;
        while carry > 0 {
            if i == 0 {
                n.insert(0, 0);
                grown += 1;
                i = 1;
            }
            i -= 1;
            let v = n[i] as u32 + carry % 10;
            n[i] = (v % 10) as u8;
            carry = carry / 10 + v / 10;
        }
        let point = kept as i64 + grown + place;
        Decimal {
            neg: self.neg,
            class: Class::Finite,
            digits: n,
            point,
        }
        .trim()
    }
    pub fn shifted(&self, by: i64) -> Decimal {
        let mut d = self.clone();
        if !d.digits.is_empty() {
            d.point += by;
        }
        d
    }
}
/// A rounded number and its form: the digits before and after the point.
pub(crate) struct Shown {
    pub value: Decimal,
    pub integer: String,
    pub fraction: String,
}
impl Digits {
    pub fn show(&self, x: &Decimal) -> Shown {
        let zeros = |v: &Decimal, least: i64| -> String {
            let n = (v.digits.len() as i64 - v.point).max(least).max(0);
            (1..=n).map(|p| (b'0' + v.digit(-p)) as char).collect()
        };
        let by_fraction = |(min, max): (u32, u32)| {
            let v = x.round(-(max as i64), self.increment, self.mode);
            let f = zeros(&v, min as i64);
            (v, f, -(max as i64))
        };
        let by_significant = |(min, max): (u32, u32)| {
            let place = if x.is_zero() {
                1 - max as i64
            } else {
                x.point - max as i64
            };
            let v = x.round(place, 1, self.mode);
            let top = if v.is_zero() { 1 } else { v.point };
            let f = zeros(&v, min as i64 - top);
            (v, f, place)
        };
        let (value, mut fraction, _) = match (self.fraction, self.significant) {
            (Some(f), Some(s)) => {
                let (f, s) = (by_fraction(f), by_significant(s));
                // The one with more precision keeps the digit of the lowest place.
                if (s.2 <= f.2) == (self.priority == "morePrecision") {
                    s
                } else {
                    f
                }
            }
            (Some(f), None) => by_fraction(f),
            (None, Some(s)) => by_significant(s),
            (None, None) => by_fraction((0, 0)),
        };
        if self.zeros == "stripIfInteger" && fraction.bytes().all(|b| b == b'0') {
            fraction.clear();
        }
        let n = value.point.max(self.integer as i64).max(1);
        let integer = (0..n)
            .rev()
            .map(|p| (b'0' + value.digit(p)) as char)
            .collect();
        Shown {
            value,
            integer,
            fraction,
        }
    }
    /// SetNumberFormatDigitOptions.
    pub fn read(
        cx: &mut Cx,
        o: Option<Object>,
        least: u32,
        most: u32,
        compact: bool,
    ) -> JsResult<Digits> {
        let integer = cx
            .option_int(o, "minimumIntegerDigits", 1, 21)?
            .unwrap_or(1);
        let mnfd = cx.option_value(o, "minimumFractionDigits")?;
        let mxfd = cx.option_value(o, "maximumFractionDigits")?;
        let mnsd = cx.option_value(o, "minimumSignificantDigits")?;
        let mxsd = cx.option_value(o, "maximumSignificantDigits")?;
        let increment = cx.option_int(o, "roundingIncrement", 1, 5000)?.unwrap_or(1);
        if ![
            1, 2, 5, 10, 20, 25, 50, 100, 200, 250, 500, 1000, 2000, 2500, 5000,
        ]
        .contains(&increment)
        {
            return Err(cx.range_error("roundingIncrement value is out of range."));
        }
        let modes = [
            "halfExpand",
            "ceil",
            "floor",
            "expand",
            "trunc",
            "halfCeil",
            "halfFloor",
            "halfTrunc",
            "halfEven",
        ];
        let mode = cx.choose(o, "roundingMode", &modes)?;
        let priority = cx.choose(
            o,
            "roundingPriority",
            &["auto", "morePrecision", "lessPrecision"],
        )?;
        let zeros = cx.choose(o, "trailingZeroDisplay", &["auto", "stripIfInteger"])?;
        let most = if increment != 1 { least } else { most };
        let has_sd = !mnsd.is_undefined() || !mxsd.is_undefined();
        let has_fd = !mnfd.is_undefined() || !mxfd.is_undefined();
        let need_sd = priority != "auto" || has_sd;
        let need_fd = priority != "auto" || !(need_sd || !has_fd && compact);
        let mut d = Digits {
            integer,
            fraction: None,
            significant: None,
            increment,
            mode,
            priority,
            zeros,
        };
        if need_sd {
            let min = cx
                .int_in(mnsd, "minimumSignificantDigits", 1, 21)?
                .unwrap_or(1);
            d.significant = Some((
                min,
                cx.int_in(mxsd, "maximumSignificantDigits", min, 21)?
                    .unwrap_or(21),
            ));
        }
        if need_fd {
            let min = cx.int_in(mnfd, "minimumFractionDigits", 0, 100)?;
            let max = cx.int_in(mxfd, "maximumFractionDigits", 0, 100)?;
            d.fraction = Some(match (min, max) {
                (None, None) => (least, most),
                (None, Some(max)) => (least.min(max), max),
                (Some(min), None) => (min, most.max(min)),
                (Some(min), Some(max)) if min > max => {
                    return Err(cx.range_error("maximumFractionDigits value is out of range."));
                }
                (Some(min), Some(max)) => (min, max),
            });
        }
        if !need_sd && !need_fd {
            (d.fraction, d.significant) = (Some((0, 0)), Some((1, 2)));
            d.priority = "morePrecision";
        }
        if increment != 1 {
            match (d.fraction, d.significant) {
                (Some((a, b)), None) if a == b => {}
                (Some(_), None) => {
                    return Err(cx.range_error("maximumFractionDigits value is out of range."));
                }
                _ => return Err(cx.type_error("roundingIncrement value is invalid.")),
            }
        }
        Ok(d)
    }
    pub fn resolved(&self, cx: &mut Cx) -> Vec<(&'static str, Value)> {
        let mut v = vec![("minimumIntegerDigits", Value::int(self.integer as i32))];
        if let Some((a, b)) = self.fraction {
            v.push(("minimumFractionDigits", Value::int(a as i32)));
            v.push(("maximumFractionDigits", Value::int(b as i32)));
        }
        if let Some((a, b)) = self.significant {
            v.push(("minimumSignificantDigits", Value::int(a as i32)));
            v.push(("maximumSignificantDigits", Value::int(b as i32)));
        }
        let _ = cx;
        v
    }
    pub fn resolved_rounding(&self, cx: &mut Cx) -> Vec<(&'static str, Value)> {
        vec![
            ("roundingIncrement", Value::int(self.increment as i32)),
            ("roundingMode", cx.str_value(self.mode)),
            ("roundingPriority", cx.str_value(self.priority)),
            ("trailingZeroDisplay", cx.str_value(self.zeros)),
        ]
    }
}
impl Loc {
    /// Decimal point, group separator and the least digits before the first group.
    fn marks(&self) -> (&'static str, &'static str, usize) {
        match (self.lang, self.region.as_str()) {
            (Lang::En, "ZA") => (",", "\u{a0}", 1),
            (Lang::En, _) => (".", ",", 1),
            (Lang::Es, "" | "ES") => (",", ".", 2),
            (Lang::Es, "AR" | "CO" | "CL" | "UY" | "PY" | "VE" | "BO" | "EC") => (",", ".", 1),
            (Lang::Es, "CR") => (",", "\u{a0}", 1),
            _ => (".", ",", 1),
        }
    }
}
/// The powers of ten with a name, from the highest: exponent, short form and long form of one and of many.
fn scales(loc: &Loc) -> &'static [(i64, &'static str, [&'static str; 2])] {
    match loc.lang {
        Lang::En => &[
            (12, "T", [" trillion"; 2]),
            (9, "B", [" billion"; 2]),
            (6, "M", [" million"; 2]),
            (3, "K", [" thousand"; 2]),
        ],
        Lang::Es if loc.latin() => &[
            (12, "\u{a0}B", [" billón", " billones"]),
            (9, "k\u{a0}M", [" mil millones"; 2]),
            (6, "\u{a0}M", [" millón", " millones"]),
            (3, "\u{a0}k", [" mil"; 2]),
        ],
        Lang::Es => &[
            (12, "\u{a0}B", [" billón", " billones"]),
            (9, "\u{a0}mil\u{a0}M", [" mil millones"; 2]),
            (6, "\u{a0}M", [" millón", " millones"]),
            (3, "\u{a0}mil", [" mil"; 2]),
        ],
    }
}
/// The number without its sign, its style or its unit.
struct Body {
    parts: Parts,
    zero: bool,
    neg: bool,
    /// Whether the noun that follows goes in singular.
    one: bool,
}
impl Format {
    pub fn plain(loc: Loc) -> Format {
        Format {
            loc,
            style: "decimal",
            currency: String::new(),
            currency_display: "symbol",
            accounting: false,
            unit: String::new(),
            unit_display: "short",
            notation: "standard",
            compact: "short",
            grouping: "auto",
            sign: "auto",
            digits: Digits {
                integer: 1,
                fraction: Some((0, 3)),
                significant: None,
                increment: 1,
                mode: "halfExpand",
                priority: "auto",
                zeros: "auto",
            },
        }
    }
    fn body(&self, x: &Decimal) -> Body {
        let mut parts: Parts = vec![];
        let neg = x.neg && x.class != Class::Nan;
        match x.class {
            Class::Nan => parts.push(("nan", "NaN".into())),
            Class::Infinite => parts.push(("infinity", "∞".into())),
            Class::Finite => {
                return self.finite(if self.style == "percent" {
                    x.shifted(2)
                } else {
                    x.clone()
                });
            }
        }
        Body {
            parts,
            zero: false,
            neg,
            one: false,
        }
    }
    fn finite(&self, x: Decimal) -> Body {
        // The scale depends on the rounded number: 999 999 is 1M.
        let scales = scales(&self.loc);
        let exponent = |x: &Decimal| -> i64 {
            let top = if x.is_zero() { 0 } else { x.point - 1 };
            match self.notation {
                "scientific" => top,
                "engineering" => top.div_euclid(3) * 3,
                "compact" => scales.iter().find(|s| top >= s.0).map_or(0, |s| s.0),
                _ => 0,
            }
        };
        let mut e = exponent(&x);
        let mut s = self.digits.show(&x.shifted(-e));
        let again = exponent(&s.value.shifted(e));
        if again != e {
            e = again;
            s = self.digits.show(&x.shifted(-e));
        }
        let (point, comma, least) = self.loc.marks();
        let least = match (self.grouping, self.notation) {
            ("false", _) | (_, "scientific" | "engineering") => usize::MAX,
            ("always", _) => 1,
            ("min2", _) => 2,
            _ => least,
        };
        let mut parts: Parts = vec![];
        let n = s.integer.len();
        if least != usize::MAX && n >= 3 + least {
            // In India, after the thousands the groups have two digits.
            let size = if self.loc.lang == Lang::En && self.loc.region == "IN" {
                2
            } else {
                3
            };
            let head = n - 3;
            let mut at = if head.is_multiple_of(size) {
                size
            } else {
                head % size
            };
            parts.push(("integer", s.integer[..at].into()));
            while at < n {
                let next = if at < head { at + size } else { n };
                parts.push(("group", comma.into()));
                parts.push(("integer", s.integer[at..next].into()));
                at = next;
            }
        } else {
            parts.push(("integer", s.integer.clone()));
        }
        if !s.fraction.is_empty() {
            parts.push(("decimal", point.into()));
            parts.push(("fraction", s.fraction.clone()));
        }
        let mut one = s.fraction.is_empty() && s.integer == "1" && e == 0;
        match self.notation {
            "scientific" | "engineering" => {
                parts.push(("exponentSeparator", "E".into()));
                if e < 0 {
                    parts.push(("exponentMinusSign", "-".into()));
                }
                parts.push(("exponentInteger", e.abs().to_string()));
            }
            "compact" if e > 0 => {
                if let Some((_, short, long)) = scales.iter().find(|s| s.0 == e) {
                    let single = s.value == Decimal::parse("1");
                    let t = if self.compact == "short" {
                        short
                    } else {
                        long[!single as usize]
                    };
                    let name = t.trim_start_matches([' ', '\u{a0}']);
                    if name.len() < t.len() {
                        parts.push(("literal", t[..t.len() - name.len()].into()));
                    }
                    parts.push(("compact", name.into()));
                }
                one = false;
            }
            _ => {}
        }
        // In Spanish, 1,0 is one as well.
        one |= self.loc.lang == Lang::Es && e == 0 && s.value.digits == [1] && s.value.point == 1;
        Body {
            parts,
            zero: s.value.is_zero(),
            neg: x.neg,
            one,
        }
    }
    fn symbol(&self) -> String {
        let code = self.currency.as_str();
        let local = LOCAL
            .iter()
            .find(|l| l.0 == self.loc.region && l.1 == code && !self.loc.region.is_empty());
        let known = CURRENCIES.iter().find(|c| c.0 == code);
        let s = match self.currency_display {
            "code" => "",
            "narrowSymbol" => {
                let l = LOCAL
                    .iter()
                    .find(|l| l.1 == code && l.2 != code)
                    .map(|l| l.2);
                l.or(known.map(|c| c.2)).unwrap_or("")
            }
            _ => match (local, known) {
                (Some(l), _) => l.2,
                (_, Some(c)) if self.loc.lang == Lang::En => c.2,
                (_, Some(_)) if self.loc.latin() && code == "USD" => "USD",
                (_, Some(c)) => c.3,
                _ => "",
            },
        };
        if s.is_empty() { code.into() } else { s.into() }
    }
    pub fn parts(&self, x: &Decimal) -> Parts {
        let b = self.body(x);
        let sign = match (self.sign, b.neg) {
            ("never", _) => "",
            ("auto", true) => "-",
            ("always", neg) => {
                if neg {
                    "-"
                } else {
                    "+"
                }
            }
            ("exceptZero", neg) if !b.zero && x.class != Class::Nan => {
                if neg {
                    "-"
                } else {
                    "+"
                }
            }
            ("negative", true) if !b.zero => "-",
            _ => "",
        };
        self.dress(b, sign)
    }
    /// With its sign and what goes at its sides.
    fn dress(&self, b: Body, sign: &'static str) -> Parts {
        let es = self.loc.lang == Lang::Es;
        let mut out: Parts = vec![];
        let sign_part: Parts = match sign {
            "" => vec![],
            "-" => vec![("minusSign", "-".into())],
            _ => vec![("plusSign", "+".into())],
        };
        match self.style {
            "percent" => {
                out.extend(sign_part);
                out.extend(b.parts);
                if es
                    && !matches!(
                        self.loc.region.as_str(),
                        "MX" | "PE" | "GT" | "HN" | "NI" | "PA" | "PR" | "SV" | "US"
                    )
                {
                    out.push(("literal", "\u{a0}".into()));
                }
                out.push(("percentSign", "%".into()));
            }
            "currency" if self.currency_display == "name" => {
                out.extend(sign_part);
                out.extend(b.parts);
                out.push(("literal", " ".into()));
                let known = CURRENCIES.iter().find(|c| c.0 == self.currency);
                let name = known.map(|c| c.4[es as usize * 2 + !b.one as usize]);
                out.push(("currency", name.unwrap_or(&self.currency).into()));
            }
            "currency" => {
                let symbol = self.symbol();
                let after = es && matches!(self.loc.region.as_str(), "" | "ES");
                if after {
                    out.extend(sign_part);
                    out.extend(b.parts);
                    out.push(("literal", "\u{a0}".into()));
                    out.push(("currency", symbol));
                    return out;
                }
                let brackets = self.accounting && sign == "-" && !es;
                if brackets {
                    out.push(("literal", "(".into()));
                } else {
                    out.extend(sign_part);
                }
                let spaced = symbol.ends_with(|c: char| c.is_alphabetic())
                    || es && matches!(self.loc.region.as_str(), "PE" | "AR" | "CO" | "UY" | "PY");
                out.push(("currency", symbol));
                if spaced {
                    out.push(("literal", "\u{a0}".into()));
                }
                out.extend(b.parts);
                if brackets {
                    out.push(("literal", ")".into()));
                }
            }
            "unit" => {
                out.extend(sign_part);
                let compact = b.parts.iter().any(|p| p.0 == "compact");
                let one = b.one && !compact;
                out.extend(b.parts);
                let (space, name) = self.unit_name(one);
                if !space.is_empty() {
                    out.push(("literal", space.into()));
                }
                out.push(("unit", name));
            }
            _ => {
                out.extend(sign_part);
                out.extend(b.parts);
            }
        }
        out
    }
    fn unit_name(&self, one: bool) -> (&'static str, String) {
        let es = self.loc.lang == Lang::Es;
        let find = |u: &str| UNITS.iter().find(|x| x.0 == u);
        let short = |u: &Unit| -> String {
            let s = if es { u.3 } else { u.1[!one as usize] };
            s.trim_start().into()
        };
        let narrow = |u: &Unit| match NARROW.iter().find(|n| n.0 == u.0) {
            Some(n) if !es => n.1.to_string(),
            _ => short(u),
        };
        let long = |u: &Unit, one: bool| (if es { u.4 } else { u.2 })[!one as usize].to_string();
        let Some(u) = find(&self.unit) else {
            let (a, b) = self.unit.split_once("-per-").unwrap_or((&self.unit, ""));
            let (Some(a), Some(b)) = (find(a), find(b)) else {
                return (" ", self.unit.clone());
            };
            let mph = (a.0, b.0) == ("mile", "hour") && !es;
            return match self.unit_display {
                "long" => (
                    " ",
                    format!(
                        "{} {} {}",
                        long(a, one),
                        if es { "por" } else { "per" },
                        long(b, true)
                    ),
                ),
                "narrow" if mph => ("", "mph".into()),
                _ if mph => (" ", "mph".into()),
                w => {
                    let b = NARROW
                        .iter()
                        .find(|n| n.0 == b.0 && !es)
                        .map_or_else(|| short(b), |n| n.1.into());
                    (
                        if w == "narrow" { "" } else { " " },
                        format!("{}/{b}", short(a)),
                    )
                }
            };
        };
        match self.unit_display {
            "long" => (" ", long(u, one)),
            "narrow" => ("", narrow(u)),
            _ if es => (
                if ["°", "°C", "°F"].contains(&u.3) && u.3 == "°" {
                    ""
                } else {
                    "\u{a0}"
                },
                short(u),
            ),
            _ => (if u.1[0].starts_with(' ') { " " } else { "" }, short(u)),
        }
    }
    pub fn format(&self, x: &Decimal) -> String {
        joined(&self.parts(x))
    }
    /// Two numbers, each piece with the side it comes from.
    fn range(&self, x: &Decimal, y: &Decimal) -> Vec<(&'static str, String, &'static str)> {
        let (a, b) = (self.parts(x), self.parts(y));
        if a == b {
            let mut v = vec![("approximatelySign", "~".to_string(), "shared")];
            v.extend(a.into_iter().map(|p| (p.0, p.1, "shared")));
            return v;
        }
        // `+$2 – 3`: with a sign in front, what goes before both numbers is written once.
        let same = a.first() == b.first()
            && a.first().is_some_and(|p| p.0.ends_with("Sign"))
            && a.len() > 2
            && a.get(1) == b.get(1);
        let mut a: Vec<_> = a.into_iter().map(|p| (p.0, p.1, "startRange")).collect();
        let mut b: Vec<_> = b.into_iter().map(|p| (p.0, p.1, "endRange")).collect();
        let mut dash = " – ";
        // The symbol is written once when it is the same.
        let mut tail = vec![];
        let ends = |v: &[(&str, String, &str)]| {
            v.last()
                .is_some_and(|p| ["currency", "percentSign", "unit"].contains(&p.0))
        };
        if same {
            let shared = b
                .iter()
                .take_while(|p| ["plusSign", "minusSign", "currency", "literal"].contains(&p.0))
                .count();
            b.drain(..shared);
            a.iter_mut().take(shared).for_each(|p| p.2 = "shared");
        } else if ends(&a) && a.last().map(|p| &p.1) == b.last().map(|p| &p.1) {
            a.pop();
            tail.extend(b.pop());
            if a.last().is_some_and(|p| p.0 == "literal")
                && b.last().is_some_and(|p| p.0 == "literal")
            {
                a.pop();
                tail.splice(0..0, b.pop());
            }
            tail.iter_mut().for_each(|p| p.2 = "shared");
        }
        let signs = |v: &[(&str, String, &str)]| {
            v.iter().any(|p| p.0.ends_with("Sign") || p.0 == "currency")
        };
        if !signs(&a) && !signs(&b) || same || !tail.is_empty() {
            dash = if self.loc.lang == Lang::Es {
                "-"
            } else {
                "–"
            };
        }
        a.push(("literal", dash.into(), "shared"));
        a.extend(b);
        a.extend(tail);
        a
    }
}
impl Cx {
    /// ToIntlMathematicalValue: what a text or a big integer say, without going through a `f64`.
    pub(super) fn intl_number(&mut self, v: Value) -> JsResult<Decimal> {
        let v = self.to_primitive(v, crate::convert::Hint::Number)?;
        if let Some(b) = v.as_bigint() {
            let b = self.big(b);
            self.reserve(b.bytes() * 4)?;
            return Ok(Decimal::parse(&b.to_radix(10)));
        }
        let f = self.to_number(v)?;
        if v.is_string() && f.is_finite() {
            let s = self.to_rust_string(v)?;
            let s = s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
            if !s.is_empty() && !s.contains(['x', 'X', 'o', 'O', 'b', 'B']) {
                return Ok(Decimal::parse(s));
            }
        }
        Ok(Decimal::from_f64(f))
    }
    pub(super) fn number_format(&mut self, locales: Value, options: Value) -> JsResult<Format> {
        let loc = self.resolve_locale(locales)?;
        let o = self.options(options, true)?;
        self.matcher(o)?;
        self.typed_option(o, "numberingSystem")?;
        let mut f = Format::plain(loc);
        f.loc.keep(&[("nu", "latn")]);
        f.style = self.choose(o, "style", &["decimal", "percent", "currency", "unit"])?;
        let currency = self.option(o, "currency", &[])?;
        if let Some(c) = &currency {
            if c.len() != 3 || !c.bytes().all(|b| b.is_ascii_alphabetic()) {
                return Err(self.range_error(format!("Invalid currency code : {c}")));
            }
        } else if f.style == "currency" {
            return Err(self.type_error("Currency code is required with currency style."));
        }
        f.currency_display = self.choose(
            o,
            "currencyDisplay",
            &["symbol", "code", "narrowSymbol", "name"],
        )?;
        f.accounting = self.choose(o, "currencySign", &["standard", "accounting"])? == "accounting";
        let unit = self.option(o, "unit", &[])?;
        if let Some(u) = &unit {
            let known = |u: &str| UNITS.iter().any(|x| x.0 == u);
            if !known(u)
                && !u
                    .split_once("-per-")
                    .is_some_and(|(a, b)| known(a) && known(b))
            {
                return Err(self.range_error(format!("Invalid unit argument '{u}'")));
            }
        } else if f.style == "unit" {
            return Err(self.type_error("Unit is required with unit style."));
        }
        f.unit_display = self.choose(o, "unitDisplay", &["short", "narrow", "long"])?;
        f.notation = self.choose(
            o,
            "notation",
            &["standard", "scientific", "engineering", "compact"],
        )?;
        let (mut least, mut most) = if f.style == "percent" { (0, 0) } else { (0, 3) };
        if f.style == "currency" {
            f.currency = currency.unwrap_or_default().to_ascii_uppercase();
            if f.notation == "standard" {
                least = CURRENCIES
                    .iter()
                    .find(|c| c.0 == f.currency)
                    .map_or(2, |c| c.1);
                most = least;
            }
        }
        if f.style == "unit" {
            f.unit = unit.unwrap_or_default();
        }
        f.digits = Digits::read(self, o, least, most, f.notation == "compact")?;
        f.compact = self.choose(o, "compactDisplay", &["short", "long"])?;
        f.grouping = self.grouping(o, f.notation == "compact")?;
        f.sign = self.choose(
            o,
            "signDisplay",
            &["auto", "never", "always", "exceptZero", "negative"],
        )?;
        Ok(f)
    }
    fn grouping(&mut self, o: Option<Object>, compact: bool) -> JsResult<&'static str> {
        let default = if compact { "min2" } else { "auto" };
        let v = self.option_value(o, "useGrouping")?;
        if v.is_undefined() {
            return Ok(default);
        }
        if v == Value::TRUE {
            return Ok("always");
        }
        if !self.truthy(v) {
            return Ok("false");
        }
        let s = self.to_rust_string(v)?;
        match s.as_str() {
            "true" | "false" => Ok(default),
            "min2" => Ok("min2"),
            "auto" => Ok("auto"),
            "always" => Ok("always"),
            _ => Err(self.range_error(format!(
                "Value {s} out of range for Intl options property useGrouping"
            ))),
        }
    }
}
fn this(cx: &mut Cx, a: &Args) -> JsResult<(Object, Format)> {
    let v = cx.intl_unwrap(a.this, Intr::NumberFormatProto)?;
    match (v.as_object(), cx.intl_data(v)) {
        (Some(o), Some(What::Number(f))) => Ok((o, (**f).clone())),
        _ => Err(cx.wrong_this(a, "Intl.NumberFormat")),
    }
}
/// Methods whose `this` has to be the object itself.
fn strict(cx: &mut Cx, a: &Args) -> JsResult<Format> {
    match cx.intl_data(a.this) {
        Some(What::Number(f)) => Ok((**f).clone()),
        _ => Err(cx.wrong_this(a, "Intl.NumberFormat")),
    }
}
fn range(cx: &mut Cx, a: &Args) -> JsResult<Vec<(&'static str, String, &'static str)>> {
    let f = strict(cx, a)?;
    if a.get(0).is_undefined() || a.get(1).is_undefined() {
        return Err(cx.type_error("Invalid argument"));
    }
    let x = cx.intl_number(a.get(0))?;
    let y = cx.intl_number(a.get(1))?;
    if x.class == Class::Nan || y.class == Class::Nan {
        return Err(cx.range_error("Invalid argument"));
    }
    Ok(f.range(&x, &y))
}
/// `toLocaleString` of numbers.
pub(crate) fn number_locale(cx: &mut Cx, v: Value, a: &Args) -> JsResult {
    let f = cx.number_format(a.get(0), a.get(1))?;
    let x = cx.intl_number(v)?;
    Ok(cx.str_value(&f.format(&x)))
}
pub(super) fn init(cx: &mut Cx, intl: Object) {
    cx.intl_class(
        intl,
        "NumberFormat",
        0,
        |cx, a| {
            let made = cx.create(a, Intr::NumberFormatProto, Kind::Ordinary)?;
            let f = cx.number_format(a.get(0), a.get(1))?;
            cx.intl_fill(made, What::Number(Box::new(f)));
            cx.intl_legacy(a, made)
        },
        Intr::NumberFormatProto,
    );
    let p = cx.intr(Intr::NumberFormatProto);
    cx.accessor(
        p,
        "format",
        |cx, a| {
            let (o, _) = this(cx, a)?;
            Ok(cx.intl_bound(o, 1, |cx, a| {
                let x = cx.intl_number(a.get(0))?;
                let o = cx.capture(a, 0);
                let s = match cx.intl_data(o) {
                    Some(What::Number(f)) => f.format(&x),
                    _ => String::new(),
                };
                Ok(cx.str_value(&s))
            }))
        },
        None,
    );
    cx.methods(
        p,
        &[
            ("formatToParts", 1, |cx, a| {
                let f = strict(cx, a)?;
                let x = cx.intl_number(a.get(0))?;
                let parts: Vec<_> = f.parts(&x).into_iter().map(|p| (p.0, p.1, "")).collect();
                Ok(cx.parts_array(&parts, ""))
            }),
            ("formatRange", 2, |cx, a| {
                let s: String = range(cx, a)?.into_iter().map(|p| p.1).collect();
                Ok(cx.str_value(&s))
            }),
            ("formatRangeToParts", 2, |cx, a| {
                let parts = range(cx, a)?;
                Ok(cx.parts_array(&parts, "source"))
            }),
            ("resolvedOptions", 0, |cx, a| {
                let (_, f) = this(cx, a)?;
                let s = |cx: &mut Cx, on: bool, s: &str| {
                    if on {
                        cx.str_value(s)
                    } else {
                        Value::UNDEFINED
                    }
                };
                let (money, unit) = (f.style == "currency", f.style == "unit");
                let mut v = vec![
                    ("locale", s(cx, true, &f.loc.tag)),
                    ("numberingSystem", s(cx, true, "latn")),
                    ("style", s(cx, true, f.style)),
                    ("currency", s(cx, money, &f.currency)),
                    ("currencyDisplay", s(cx, money, f.currency_display)),
                    (
                        "currencySign",
                        s(
                            cx,
                            money,
                            if f.accounting {
                                "accounting"
                            } else {
                                "standard"
                            },
                        ),
                    ),
                    ("unit", s(cx, unit, &f.unit)),
                    ("unitDisplay", s(cx, unit, f.unit_display)),
                ];
                v.extend(f.digits.resolved(cx));
                v.push((
                    "useGrouping",
                    if f.grouping == "false" {
                        false.into()
                    } else {
                        s(cx, true, f.grouping)
                    },
                ));
                v.push(("notation", s(cx, true, f.notation)));
                v.push(("compactDisplay", s(cx, f.notation == "compact", f.compact)));
                v.push(("signDisplay", s(cx, true, f.sign)));
                v.extend(f.digits.resolved_rounding(cx));
                Ok(cx.intl_object(&v))
            }),
        ],
    );
}
