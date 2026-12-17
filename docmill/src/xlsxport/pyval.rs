//! Cell values as openpyxl loads them (Python ints, floats, dates, times and
//! durations), their Python `str()` forms, and Docling's display formatting
//! of Excel number formats (`_format_excel_value` in `msexcel_backend.py`).
use fancy_regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub y: i32,
    pub m: u32,
    pub d: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    pub h: u32,
    pub mi: u32,
    pub s: u32,
    pub us: u32,
}

/// A Python value of a cell. `Int` keeps Python's arbitrary precision as text.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Int {
        neg: bool,
        digits: String,
    },
    Float(f64),
    Str(String),
    Bool(bool),
    DateTime(Date, Time),
    Date(Date),
    Time(Time),
    /// A `timedelta`, in microseconds.
    Delta(i128),
}

// ---------------------------------------------------------------- civil dates

pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}
fn weekday(d: Date) -> usize {
    // 1970-01-01 was a Thursday; Monday = 0.
    (days_from_civil(d.y as i64, d.m, d.d) + 3).rem_euclid(7) as usize
}

const US_PER_DAY: i128 = 86_400_000_000;

/// A datetime from microseconds since 0001-01-01, if within Python's range.
fn datetime_from_us(us: i128) -> Option<(Date, Time)> {
    let days = us.div_euclid(US_PER_DAY);
    let rest = us.rem_euclid(US_PER_DAY);
    let (y, m, d) = civil_from_days(days as i64 + days_from_civil(1, 1, 1));
    if !(1..=9999).contains(&y) {
        return None;
    }
    let secs = (rest / 1_000_000) as u32;
    Some((
        Date { y: y as i32, m, d },
        Time {
            h: secs / 3600,
            mi: secs / 60 % 60,
            s: secs % 60,
            us: (rest % 1_000_000) as u32,
        },
    ))
}
fn us_of(d: Date) -> i128 {
    (days_from_civil(d.y as i64, d.m, d.d) - days_from_civil(1, 1, 1)) as i128 * US_PER_DAY
}

/// The exact value of `x * scale`, rounded half to even, if it fits.
fn round_scaled(x: f64, scale: i128) -> Option<i128> {
    if !x.is_finite() {
        return None;
    }
    if x == 0.0 {
        return Some(0);
    }
    let bits = x.to_bits();
    let neg = bits >> 63 == 1;
    let exp = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    let (mant, e) = if exp == 0 {
        (frac, -1074)
    } else {
        (frac | (1u64 << 52), exp - 1075)
    };
    let prod = (mant as i128).checked_mul(scale)?;
    let v = if e >= 0 {
        if e > 60 {
            return None;
        }
        prod.checked_mul(1i128 << e)?
    } else if -e >= 127 {
        0
    } else {
        let sh = -e as u32;
        let q = prod >> sh;
        let r = prod - (q << sh);
        let half = 1i128 << (sh - 1);
        if r > half || (r == half && q & 1 == 1) {
            q + 1
        } else {
            q
        }
    };
    Some(if neg { -v } else { v })
}

impl Val {
    pub fn int(s: &str) -> Option<Val> {
        // Python's int(): surrounding whitespace, a sign, digits with single underscores.
        let t = s.trim_matches(|c: char| c.is_whitespace());
        let (neg, body) = match t.as_bytes().first() {
            Some(b'-') => (true, &t[1..]),
            Some(b'+') => (false, &t[1..]),
            _ => (false, t),
        };
        if body.is_empty()
            || body.starts_with('_')
            || body.ends_with('_')
            || body.contains("__")
            || !body.chars().all(|c| c.is_ascii_digit() || c == '_')
        {
            return None;
        }
        let digits = body.replace('_', "");
        let digits = digits.trim_start_matches('0');
        let digits = if digits.is_empty() { "0" } else { digits };
        Some(Val::Int {
            neg: neg && digits != "0",
            digits: digits.to_owned(),
        })
    }
    pub fn float(s: &str) -> Option<Val> {
        let t = s.trim_matches(|c: char| c.is_whitespace());
        let low = t.to_ascii_lowercase();
        let unsigned = low.trim_start_matches(['+', '-']);
        if matches!(unsigned, "inf" | "infinity" | "nan") && low.len() - unsigned.len() <= 1 {
            let neg = low.starts_with('-');
            let v = if unsigned == "nan" {
                f64::NAN
            } else {
                f64::INFINITY
            };
            return Some(Val::Float(if neg { -v } else { v }));
        }
        if t.contains("__") || t.starts_with('_') || t.ends_with('_') {
            return None;
        }
        let cleaned = t.replace('_', "");
        if !cleaned
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
        {
            return None;
        }
        cleaned.parse::<f64>().ok().map(Val::Float)
    }
    fn as_f64(&self) -> f64 {
        match self {
            Val::Int { neg, digits } => {
                let v: f64 = digits.parse().unwrap_or(f64::INFINITY);
                if *neg { -v } else { v }
            }
            Val::Float(f) => *f,
            Val::Bool(b) => *b as i32 as f64,
            _ => f64::NAN,
        }
    }
    fn is_neg(&self) -> bool {
        match self {
            Val::Int { neg, .. } => *neg,
            _ => self.as_f64() < 0.0,
        }
    }
    fn is_zero(&self) -> bool {
        match self {
            Val::Int { digits, .. } => digits == "0",
            _ => self.as_f64() == 0.0,
        }
    }
}

/// openpyxl's `from_excel`: `None` stands for the overflow it reports as `#VALUE!`.
pub fn from_excel(v: &Val, mac: bool, timedelta: bool) -> Option<Val> {
    let epoch = if mac {
        us_of(Date {
            y: 1904,
            m: 1,
            d: 1,
        })
    } else {
        us_of(Date {
            y: 1899,
            m: 12,
            d: 30,
        })
    };
    if timedelta {
        let us = match v {
            Val::Int { neg, digits } => {
                let n: i128 = digits.parse().ok()?;
                if n > 999_999_999 {
                    return None;
                }
                let n = if *neg { -n } else { n };
                n * US_PER_DAY
            }
            _ => round_scaled(v.as_f64(), US_PER_DAY)?,
        };
        if us.abs() >= 1_000_000_000 * US_PER_DAY {
            return None;
        }
        let micro = us.rem_euclid(1_000_000);
        if micro == 0 {
            return Some(Val::Delta(us));
        }
        let secs = us.div_euclid(1_000_000);
        // round(td.microseconds, -3): half to even on integers.
        let (q, r) = (micro / 1000, micro % 1000);
        let ms = if r > 500 || (r == 500 && q % 2 == 1) {
            q + 1
        } else {
            q
        };
        return Some(Val::Delta(secs * 1_000_000 + ms * 1000));
    }
    let (day, diff_ms, small) = match v {
        Val::Int { neg, digits } => {
            let n: i128 = digits.parse().ok()?;
            let n = if *neg { -n } else { n };
            (n, 0i128, n == 0)
        }
        _ => {
            let x = v.as_f64();
            if !x.is_finite() {
                return None;
            }
            let day = x.floor();
            let fraction = x - day;
            let ms = (fraction * 86400.0 * 1000.0).round_ties_even();
            if day.abs() > 1e15 {
                return None;
            }
            (day as i128, ms as i128, (0.0..1.0).contains(&x))
        }
    };
    let diff_us = diff_ms * 1000;
    if small && diff_us.div_euclid(US_PER_DAY) == 0 {
        let secs = (diff_us / 1_000_000) as u32;
        return Some(Val::Time(Time {
            h: secs / 3600,
            mi: secs / 60 % 60,
            s: secs % 60,
            us: (diff_us % 1_000_000) as u32,
        }));
    }
    let mut day = day;
    let positive_small = match v {
        Val::Int { .. } => day > 0 && day < 60,
        _ => {
            let x = v.as_f64();
            x > 0.0 && x < 60.0
        }
    };
    if positive_small && !mac {
        day += 1
    }
    if day.abs() > 999_999_999 {
        return None;
    }
    let (d, t) = datetime_from_us(epoch.checked_add(day * US_PER_DAY)?.checked_add(diff_us)?)?;
    Some(Val::DateTime(d, t))
}

/// openpyxl's `from_ISO8601` for `t="d"` cells.
pub fn from_iso(s: &str) -> Option<Val> {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?P<date>(?P<year>\d{4})-(?P<month>\d{2})-(?P<day>\d{2}))?T?(?P<time>(?P<hour>\d{2}):(?P<minute>\d{2})(:(?P<second>\d{2})(?P<microsecond>\.\d{1,3})?)?)?Z?").unwrap()
    });
    let c = RE.captures(s).ok()??;
    let n = |k: &str| {
        c.name(k)
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(0)
    };
    let us = c
        .name("microsecond")
        .and_then(|m| m.as_str().parse::<f64>().ok())
        .map_or(0, |f| (f * 1_000_000.0) as u32);
    let date = c.name("date").is_some();
    let time = c.name("time").is_some();
    if !date && !time {
        return None;
    }
    let t = Time {
        h: n("hour"),
        mi: n("minute"),
        s: n("second"),
        us,
    };
    let d = Date {
        y: n("year") as i32,
        m: n("month"),
        d: n("day"),
    };
    Some(match (date, time) {
        (false, _) => Val::Time(t),
        (true, false) => Val::Date(d),
        _ => Val::DateTime(d, t),
    })
}

// ---------------------------------------------------------------- Python str()

/// `repr(float)`.
pub fn py_float(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.into();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let sci = format!("{:e}", x.abs());
    let (mant, exp) = sci.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let sign = if x < 0.0 { "-" } else { "" };
    if (-4..16).contains(&exp) {
        let n = digits.len() as i32;
        let s = if exp < 0 {
            format!("0.{}{}", "0".repeat((-exp - 1) as usize), digits)
        } else if exp + 1 >= n {
            format!("{}{}.0", digits, "0".repeat((exp + 1 - n) as usize))
        } else {
            format!(
                "{}.{}",
                &digits[..(exp + 1) as usize],
                &digits[(exp + 1) as usize..]
            )
        };
        format!("{sign}{s}")
    } else {
        let m = if digits.len() > 1 {
            format!("{}.{}", &digits[..1], &digits[1..])
        } else {
            digits
        };
        format!(
            "{sign}{m}e{}{:02}",
            if exp < 0 { '-' } else { '+' },
            exp.abs()
        )
    }
}
fn time_str(t: &Time) -> String {
    let mut s = format!("{:02}:{:02}:{:02}", t.h, t.mi, t.s);
    if t.us != 0 {
        s += &format!(".{:06}", t.us)
    }
    s
}
fn date_str(d: &Date) -> String {
    format!("{:04}-{:02}-{:02}", d.y, d.m, d.d)
}
pub fn delta_str(us: i128) -> String {
    let days = us.div_euclid(US_PER_DAY);
    let rest = us.rem_euclid(US_PER_DAY);
    let secs = rest / 1_000_000;
    let mut s = String::new();
    if days != 0 {
        s = format!("{days} day{}, ", if days.abs() != 1 { "s" } else { "" });
    }
    s += &format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60);
    if rest % 1_000_000 != 0 {
        s += &format!(".{:06}", rest % 1_000_000)
    }
    s
}
pub fn py_str(v: &Val) -> String {
    match v {
        Val::Int { neg, digits } => format!("{}{digits}", if *neg { "-" } else { "" }),
        Val::Float(f) => py_float(*f),
        Val::Str(s) => s.clone(),
        Val::Bool(b) => if *b { "True" } else { "False" }.into(),
        Val::DateTime(d, t) => format!("{} {}", date_str(d), time_str(t)),
        Val::Date(d) => date_str(d),
        Val::Time(t) => time_str(t),
        Val::Delta(us) => delta_str(*us),
    }
}
/// Docling's `datetime_to_iso` for chart data, else `str()`.
pub fn chart_str(v: &Val) -> String {
    match v {
        Val::DateTime(d, t)
            if *t
                == (Time {
                    h: 0,
                    mi: 0,
                    s: 0,
                    us: 0,
                }) =>
        {
            date_str(d)
        }
        Val::DateTime(d, t) => format!("{}T{:02}:{:02}:{:02}", date_str(d), t.h, t.mi, t.s),
        _ => py_str(v),
    }
}

// ---------------------------------------------------------------- openpyxl formats

pub fn builtin_format(id: i64) -> Option<&'static str> {
    Some(match id {
        0 => "General",
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 => "\"$\"#,##0_);(\"$\"#,##0)",
        6 => "\"$\"#,##0_);[Red](\"$\"#,##0)",
        7 => "\"$\"#,##0.00_);(\"$\"#,##0.00)",
        8 => "\"$\"#,##0.00_);[Red](\"$\"#,##0.00)",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => "mm-dd-yy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "m/d/yy h:mm",
        37 => "#,##0_);(#,##0)",
        38 => "#,##0_);[Red](#,##0)",
        39 => "#,##0.00_);(#,##0.00)",
        40 => "#,##0.00_);[Red](#,##0.00)",
        41 => r#"_(* #,##0_);_(* \(#,##0\);_(* "-"_);_(@_)"#,
        42 => r#"_("$"* #,##0_);_("$"* \(#,##0\);_("$"* "-"_);_(@_)"#,
        43 => r#"_(* #,##0.00_);_(* \(#,##0.00\);_(* "-"??_);_(@_)"#,
        44 => r#"_("$"* #,##0.00_)_("$"* \(#,##0.00\)_("$"* "-"??_)_(@_)"#,
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mmss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => return None,
    })
}
pub fn builtin_reverse(fmt: &str) -> Option<i64> {
    (0..50).find(|i| builtin_format(*i) == Some(fmt))
}

/// `openpyxl.styles.numbers.is_date_format`.
pub fn is_date_format(fmt: &str) -> bool {
    static STRIP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"".*?"|\[(?!hh?\]|mm?\]|ss?\])[^\]]*\]"#).unwrap());
    static DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?<![_\\])[dmhysDMHYS]").unwrap());
    let first = fmt.split(';').next().unwrap_or("");
    let stripped = STRIP.replace_all(first, "");
    DATE.is_match(&*stripped).unwrap_or(false)
}
pub fn is_timedelta_format(fmt: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\[hh?\](:mm(:ss(\.0*)?)?)?|\[mm?\](:ss(\.0*)?)?|\[ss?\](\.0*)?").unwrap()
    });
    RE.is_match(fmt.split(';').next().unwrap_or(""))
        .unwrap_or(false)
}

// ---------------------------------------------------------------- Docling's display

const CURRENCY: &str = "$\u{a2}\u{a3}\u{a4}\u{a5}\u{58f}\u{60b}\u{7fe}\u{7ff}\u{9f2}\u{9f3}\u{9fb}\u{af1}\u{bf9}\u{e3f}\u{17db}\u{20a0}\u{20a1}\u{20a2}\u{20a3}\u{20a4}\u{20a5}\u{20a6}\u{20a7}\u{20a8}\u{20a9}\u{20aa}\u{20ab}\u{20ac}\u{20ad}\u{20ae}\u{20af}\u{20b0}\u{20b1}\u{20b2}\u{20b3}\u{20b4}\u{20b5}\u{20b6}\u{20b7}\u{20b8}\u{20b9}\u{20ba}\u{20bb}\u{20bc}\u{20bd}\u{20be}\u{20bf}\u{20c0}\u{a838}\u{fdfc}\u{fe69}\u{ff04}\u{ffe0}\u{ffe1}\u{ffe5}\u{ffe6}\u{11fdd}\u{11fde}\u{11fdf}\u{11fe0}\u{1e2ff}\u{1ecb0}";

fn class_escape(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_punctuation() {
                format!("\\{c}")
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// `_format_excel_value`.
pub fn format_value(v: &Val, fmt: &str) -> String {
    match v {
        Val::Bool(_) | Val::Str(_) => return py_str(v),
        _ => {}
    }
    if matches!(fmt.to_lowercase().as_str(), "general" | "@" | "") {
        return py_str(v);
    }
    match v {
        Val::Delta(us) => format_elapsed(*us, fmt).unwrap_or_else(|| py_str(v)),
        Val::DateTime(..) | Val::Date(_) | Val::Time(_) => {
            format_date(v, fmt).unwrap_or_else(|| py_str(v))
        }
        Val::Int { .. } | Val::Float(_) => {
            if is_date_format(fmt) {
                py_str(v)
            } else {
                format_number(v, fmt).unwrap_or_else(|| py_str(v))
            }
        }
        _ => py_str(v),
    }
}

fn py_strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

/// `_format_excel_number`; `None` means `str(value)`.
fn format_number(v: &Val, fmt: &str) -> Option<String> {
    static COLORS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\[(?:Black|Blue|Cyan|Green|Magenta|Red|White|Yellow)\]").unwrap()
    });
    static LOCALE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[\$(?P<symbol>[^\]\-]+)(?:-[0-9a-fA-F]+)?\]").unwrap());
    static SPLIT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#";(?=(?:[^"]*"[^"]*")*[^"]*$)"#).unwrap());
    static LAYOUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""[^"]*"|\\.|_.|\*."#).unwrap());
    static LITERAL_ONLY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\A(?:"[^"]*"|\\.|[ ?])*\z"#).unwrap());
    static LITERAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""([^"]*)""#).unwrap());
    static NUMERIC_CHARS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0#.,%]").unwrap());
    static LIT_TEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""([^"]*)"|\\(.)"#).unwrap());
    static UNESCAPE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"\\([()\$ \-{}])", class_escape(CURRENCY))).unwrap());
    static PATTERN: LazyLock<Regex> = LazyLock::new(|| {
        let c = class_escape(CURRENCY);
        Regex::new(&format!(
            r"\A(?P<prefix>[{c}( \-]*)(?P<number>#,##0|0)(?:\.(?P<decimals>0{{1,15}}))?(?P<suffix>[{c}% )\-]*)\z"
        ))
        .unwrap()
    });
    let fixed = if fmt == r#"_("$"* #,##0.00_)_("$"* \(#,##0.00\)_("$"* "-"??_)_(@_)"# {
        r#"_("$"* #,##0.00_);_("$"* \(#,##0.00\);_("$"* "-"??_);_(@_)"#
    } else {
        fmt
    };
    let without_colors = COLORS.replace_all(fixed, "");
    let currency_format = LOCALE
        .replace_all(&without_colors, |c: &fancy_regex::Captures<str>| {
            format!("\"{}\"", &c["symbol"])
        })
        .into_owned();
    if currency_format.contains('[') || currency_format.contains("\\;") {
        return None;
    }
    let mut sections = vec![];
    let mut last = 0;
    for m in SPLIT.find_iter(&currency_format) {
        let m = m.ok()?;
        sections.push(&currency_format[last..m.start()]);
        last = m.end();
    }
    sections.push(&currency_format[last..]);
    if sections.len() > 4 {
        return None;
    }
    let index = if v.is_neg() && sections.len() > 1 {
        1
    } else if v.is_zero() && sections.len() > 2 {
        2
    } else {
        0
    };
    let laid = LAYOUT.replace_all(sections[index], |c: &fancy_regex::Captures<str>| {
        let t = &c[0];
        if t.starts_with('_') {
            String::new()
        } else if t.starts_with('*') {
            " ".into()
        } else {
            t.to_owned()
        }
    });
    let section = py_strip(&laid).to_owned();
    if section.is_empty() {
        return Some(String::new());
    }
    if LITERAL_ONLY.is_match(section.as_str()).ok()? {
        let unq = section.replace('?', "");
        let text = LIT_TEXT.replace_all(&unq, |c: &fancy_regex::Captures<str>| {
            c.get(1)
                .or_else(|| c.get(2))
                .map_or("", |m| m.as_str())
                .to_owned()
        });
        return Some(text.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    for c in LITERAL.captures_iter(section.as_str()) {
        let c = c.ok()?;
        if NUMERIC_CHARS.is_match(&c[1]).ok()? {
            return None;
        }
    }
    let normalized = section.replace('"', "");
    let normalized = UNESCAPE.replace_all(&normalized, "$1").into_owned();
    let m = PATTERN.captures(normalized.as_str()).ok()?;
    let signs = normalized.chars().filter(|c| CURRENCY.contains(*c)).count();
    let m = m?;
    if normalized.matches('%').count() > 1 || signs > 1 {
        return None;
    }
    if signs == 0 && !normalized.contains('%') {
        return None;
    }
    let mut amount = Dec::of(v)?;
    if normalized.contains('%') {
        amount.exp += 2;
    }
    let decimals = m.name("decimals").map_or(0, |d| d.as_str().len());
    let grouping = m["number"].contains(',');
    let text = amount.fixed(decimals, grouping);
    let sign = if v.is_neg() && index == 0 { "-" } else { "" };
    Some(format!(
        "{sign}{}{text}{}",
        &m["prefix"],
        m.name("suffix").map_or("", |s| s.as_str())
    ))
}

/// A non-negative decimal: `digits` × 10^`exp`.
struct Dec {
    digits: Vec<u8>,
    exp: i64,
}
impl Dec {
    /// `Decimal(str(abs(value)))`, if finite.
    fn of(v: &Val) -> Option<Dec> {
        let s = match v {
            Val::Int { digits, .. } => digits.clone(),
            Val::Float(f) if f.is_finite() => py_float(f.abs()),
            _ => return None,
        };
        let (mant, exp) = match s.split_once('e') {
            Some((m, e)) => (m.to_owned(), e.parse::<i64>().ok()?),
            None => (s, 0),
        };
        let (int, frac) = mant.split_once('.').unwrap_or((&mant, ""));
        let digits: Vec<u8> = int.bytes().chain(frac.bytes()).map(|b| b - b'0').collect();
        Some(Dec {
            digits,
            exp: exp - frac.len() as i64,
        })
    }
    /// Quantize to `decimals` places (half up), then write with optional grouping.
    fn fixed(&self, decimals: usize, grouping: bool) -> String {
        let target = -(decimals as i64);
        let mut digits = self.digits.clone();
        if self.exp < target {
            let drop = (target - self.exp) as usize;
            let round_up;
            if drop > digits.len() {
                round_up = false;
                digits.clear();
            } else {
                let cut = digits.len() - drop;
                round_up = digits[cut] >= 5;
                digits.truncate(cut);
            }
            if round_up {
                let mut i = digits.len();
                loop {
                    if i == 0 {
                        digits.insert(0, 1);
                        break;
                    }
                    i -= 1;
                    if digits[i] == 9 {
                        digits[i] = 0;
                    } else {
                        digits[i] += 1;
                        break;
                    }
                }
            }
        } else {
            digits.extend(std::iter::repeat_n(0, (self.exp - target) as usize));
        }
        // digits now × 10^-decimals
        while digits.len() <= decimals {
            digits.insert(0, 0);
        }
        let cut = digits.len() - decimals;
        let mut int: String = digits[..cut].iter().map(|d| (b'0' + d) as char).collect();
        let trimmed = int.trim_start_matches('0');
        int = if trimmed.is_empty() {
            "0".into()
        } else {
            trimmed.into()
        };
        if grouping {
            let b = int.as_bytes();
            let mut g = String::new();
            for (i, c) in b.iter().enumerate() {
                if i > 0 && (b.len() - i).is_multiple_of(3) {
                    g.push(',');
                }
                g.push(*c as char);
            }
            int = g;
        }
        if decimals == 0 {
            int
        } else {
            let frac: String = digits[cut..].iter().map(|d| (b'0' + d) as char).collect();
            format!("{int}.{frac}")
        }
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn findall<'a>(re: &Regex, s: &'a str) -> Vec<&'a str> {
    re.find_iter(s)
        .filter_map(Result::ok)
        .map(|m| m.as_str())
        .collect()
}
fn alpha_start(s: &str) -> bool {
    s.chars().next().is_some_and(char::is_alphabetic)
}

/// `_format_excel_date`; `None` means `str(value)`.
fn format_date(v: &Val, fmt: &str) -> Option<String> {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)"[^"]*"|\\.|am/pm|yyyy|yy|mmmmm|mmmm|mmm|mm|m|dddd|ddd|dd|d|hh|h|ss|s|[ :/.,\-]"#)
            .unwrap()
    });
    let low = fmt.to_lowercase();
    if low == "mm-dd-yy" {
        match v {
            Val::DateTime(d, _) | Val::Date(d) => return Some(date_str(d)),
            _ => {}
        }
    }
    if low == "m/d/yy h:mm"
        && let Val::DateTime(d, t) = v
    {
        return Some(format!("{} {}", date_str(d), time_str(t)));
    }
    let parts = findall(&TOKENS, fmt);
    if parts.concat() != fmt {
        return None;
    }
    let tokens: Vec<String> = parts
        .iter()
        .filter(|p| alpha_start(p))
        .map(|p| p.to_lowercase())
        .collect();
    let is_time = matches!(v, Val::Time(_));
    if is_time && tokens.iter().any(|t| t.starts_with(['y', 'd'])) {
        return None;
    }
    let has_time = matches!(v, Val::DateTime(..) | Val::Time(_));
    if !has_time && tokens.iter().any(|t| t.starts_with(['h', 's', 'a'])) {
        return None;
    }
    let twelve = tokens.iter().any(|t| t == "am/pm");
    let (date, time) = match v {
        Val::DateTime(d, t) => (*d, Some(*t)),
        Val::Date(d) => (*d, None),
        Val::Time(t) => (
            Date {
                y: 1900,
                m: 1,
                d: 1,
            },
            Some(*t),
        ),
        _ => return None,
    };
    let mut out = String::new();
    let mut ti = 0;
    for part in &parts {
        if part.starts_with('"') {
            out += &part[1..part.len() - 1];
        } else if let Some(rest) = part.strip_prefix('\\') {
            out += rest;
        } else if !alpha_start(part) {
            out += part;
        } else {
            let token = tokens[ti].as_str();
            let before = if ti > 0 { tokens[ti - 1].as_str() } else { "" };
            let after = tokens.get(ti + 1).map_or("", String::as_str);
            ti += 1;
            match token {
                "m" | "mm" | "d" | "dd" | "h" | "hh" | "s" | "ss" => {
                    let minute = matches!(token, "m" | "mm")
                        && (matches!(before, "h" | "hh") || matches!(after, "s" | "ss"));
                    if is_time && matches!(token, "m" | "mm") && !minute {
                        return None;
                    }
                    let number = if minute || token.starts_with(['h', 's']) {
                        let t = time?;
                        let mut n = if minute {
                            t.mi
                        } else if token.starts_with('s') {
                            t.s
                        } else {
                            t.h
                        };
                        if token.starts_with('h') && twelve {
                            n %= 12;
                            if n == 0 {
                                n = 12
                            }
                        }
                        n
                    } else if token.starts_with('d') {
                        date.d
                    } else {
                        date.m
                    };
                    out += &format!("{:0w$}", number, w = token.len());
                }
                "am/pm" => {
                    let t = time?;
                    out += if t.h < 12 { &part[..2] } else { &part[3..] };
                }
                "mmmmm" => {
                    if is_time {
                        return None;
                    }
                    out += &MONTHS[date.m as usize - 1][..1];
                }
                "yyyy" => out += &format!("{:04}", date.y),
                "yy" => out += &format!("{:02}", date.y.rem_euclid(100)),
                "mmm" => out += &MONTHS[date.m as usize - 1][..3],
                "mmmm" => out += MONTHS[date.m as usize - 1],
                "ddd" => out += &DAYS[weekday(date)][..3],
                "dddd" => out += DAYS[weekday(date)],
                _ => return None,
            }
        }
    }
    Some(out)
}

/// `_format_excel_elapsed`; `None` means `str(value)`.
fn format_elapsed(us: i128, fmt: &str) -> Option<String> {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)"[^"]*"|\\.|\[(?:h+|m+|s+)\]|mm?|ss?|[ :/.,\-]"#).unwrap()
    });
    let parts = findall(&TOKENS, fmt);
    if parts.concat() != fmt || us < 0 {
        return None;
    }
    let units: Vec<String> = parts
        .iter()
        .filter(|p| p.starts_with('[') || alpha_start(p))
        .map(|p| p.to_lowercase())
        .collect();
    if units.is_empty() || !units[0].starts_with('[') {
        return None;
    }
    let order = "hms";
    let first = units[0].chars().nth(1)?;
    let smaller = &order[order.find(first)? + 1..];
    let following: String = units[1..].iter().filter_map(|u| u.chars().next()).collect();
    if !smaller.starts_with(&following) {
        return None;
    }
    let mut remaining = (us + 500_000).div_euclid(1_000_000);
    let mut out = String::new();
    for part in &parts {
        if part.starts_with('"') {
            out += &part[1..part.len() - 1];
        } else if let Some(rest) = part.strip_prefix('\\') {
            out += rest;
        } else if part.starts_with('[') || alpha_start(part) {
            let token = part.trim_matches(['[', ']']).to_lowercase();
            let unit = match token.chars().next()? {
                'h' => 3600,
                'm' => 60,
                _ => 1,
            };
            let amount = remaining.div_euclid(unit);
            remaining = remaining.rem_euclid(unit);
            out += &format!("{:0w$}", amount, w = token.len());
        } else {
            out += part;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn f(x: f64) -> Val {
        Val::Float(x)
    }
    #[test]
    fn floats_print_like_python() {
        assert_eq!(py_float(1.0), "1.0");
        assert_eq!(py_float(0.1), "0.1");
        assert_eq!(py_float(1e16), "1e+16");
        assert_eq!(py_float(1.5e-5), "1.5e-05");
        assert_eq!(py_float(123456.789), "123456.789");
        assert_eq!(py_float(0.0001), "0.0001");
        assert_eq!(py_float(-2.5), "-2.5");
    }
    #[test]
    fn numbers_follow_excel_formats() {
        assert_eq!(format_value(&f(12.5), "\"$\"#,##0.00"), "$12.50");
        assert_eq!(format_value(&f(0.125), "0.0%"), "12.5%");
        assert_eq!(format_value(&f(0.1), "0%"), "10%");
        assert_eq!(format_value(&f(1234.5), "#,##0.00"), "1234.5");
        assert_eq!(format_value(&f(-3.0), "\"$\"#,##0_);(\"$\"#,##0)"), "($3)");
        assert_eq!(format_value(&f(2.5), "General"), "2.5");
    }
    #[test]
    fn dates_follow_excel_formats() {
        let d = from_excel(&Val::int("45689").unwrap(), false, false).unwrap();
        assert_eq!(py_str(&d), "2025-02-01 00:00:00");
        assert_eq!(format_value(&d, "mm-dd-yy"), "2025-02-01");
        assert_eq!(format_value(&d, "d-mmm-yy"), "1-Feb-25");
        assert_eq!(format_value(&d, "dddd"), "Saturday");
        let t = from_excel(&f(0.5), false, false).unwrap();
        assert_eq!(py_str(&t), "12:00:00");
        let e = from_excel(&f(1.1), false, true).unwrap();
        assert_eq!(format_value(&e, "[h]:mm:ss"), "26:24:00");
        assert_eq!(py_str(&e), "1 day, 2:24:00");
    }
}
