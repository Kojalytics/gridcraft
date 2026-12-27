//! How numbers, dates, booleans and errors are written where the reader lives.
//!
//! Files, commands and [`crate::parse::parse_input`] always speak en-US. What a person types and
//! what a cell shows goes through the region of this process: set once at the start with [`set`],
//! en-US when it never is.

use std::sync::OnceLock;

use crate::date::{MONTHS, WEEKDAYS};
use crate::value::CellError;

/// The order of day, month and year in a date written with numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateOrder {
    Mdy,
    Dmy,
    Ymd,
}

/// Month and weekday names, long and short.
#[derive(Clone, Debug, PartialEq)]
pub struct Names {
    pub months: [String; 12],
    pub months_short: [String; 12],
    pub weekdays: [String; 7],
    pub weekdays_short: [String; 7],
}

/// What a region is made of.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub decimal: char,
    /// Between thousands. Any kind of space or apostrophe is accepted for another of its kind.
    pub group: char,
    pub order: DateOrder,
    pub date_separator: char,
    /// Format codes in en-US syntax for the built-in formats that follow the region.
    pub short_date: String,
    pub long_date: String,
    pub day_month: String,
    pub day_month_year: String,
    pub month_year: String,
    pub short_time: String,
    pub long_time: String,
    pub names: Names,
    /// The currency symbol, and whether it stands before the amount.
    pub currency: String,
    pub currency_first: bool,
    /// German words for TRUE and FALSE, error values and format codes.
    pub german: bool,
}

#[derive(Debug, PartialEq)]
pub struct Region {
    pub spec: Spec,
    /// Number formats for an amount typed with the currency symbol, without and with cents.
    pub currency_whole: String,
    pub currency_cents: String,
}

static REGION: OnceLock<Region> = OnceLock::new();
static EN_US: OnceLock<Region> = OnceLock::new();
static GERMAN: OnceLock<Names> = OnceLock::new();
static ENGLISH: OnceLock<Names> = OnceLock::new();

/// Sets the region of this process. False when it is already set.
pub fn set(spec: Spec) -> bool {
    REGION.set(Region::new(spec)).is_ok()
}

/// The region of this process.
pub fn current() -> &'static Region {
    REGION.get().unwrap_or_else(|| en_us())
}

/// The region files and commands are written in.
pub fn en_us() -> &'static Region {
    EN_US.get_or_init(|| {
        Region::new(Spec {
            decimal: '.',
            group: ',',
            order: DateOrder::Mdy,
            date_separator: '/',
            short_date: "m/d/yyyy".into(),
            long_date: "dddd, mmmm d, yyyy".into(),
            day_month: "d-mmm".into(),
            day_month_year: "d-mmm-yy".into(),
            month_year: "mmm-yy".into(),
            short_time: "h:mm".into(),
            long_time: "h:mm:ss".into(),
            names: english_names().clone(),
            currency: "$".into(),
            currency_first: true,
            german: false,
        })
    })
}

pub fn english_names() -> &'static Names {
    ENGLISH.get_or_init(|| Names {
        months: MONTHS.map(String::from),
        months_short: MONTHS.map(|m| m.chars().take(3).collect()),
        weekdays: WEEKDAYS.map(String::from),
        weekdays_short: WEEKDAYS.map(|d| d.chars().take(3).collect()),
    })
}

pub fn german_names() -> &'static Names {
    GERMAN.get_or_init(|| Names {
        months: ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"]
            .map(String::from),
        months_short: ["Jan", "Feb", "Mrz", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"].map(String::from),
        weekdays: ["Sonntag", "Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag"].map(String::from),
        weekdays_short: ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"].map(String::from),
    })
}

/// Germany's region, as German Excel writes.
pub fn german() -> Spec {
    Spec {
        decimal: ',',
        group: '.',
        order: DateOrder::Dmy,
        date_separator: '.',
        short_date: "dd\\.mm\\.yyyy".into(),
        long_date: "dddd\\, d\\. mmmm yyyy".into(),
        day_month: "dd\\. mmm".into(),
        day_month_year: "dd\\. mmm yy".into(),
        month_year: "mmm yy".into(),
        short_time: "hh:mm".into(),
        long_time: "hh:mm:ss".into(),
        names: german_names().clone(),
        currency: "€".into(),
        currency_first: false,
        german: true,
    }
}

const GERMAN_ERRORS: [(CellError, &str); 8] = [
    (CellError::Value, "#WERT!"),
    (CellError::Ref, "#BEZUG!"),
    (CellError::Num, "#ZAHL!"),
    (CellError::NA, "#NV"),
    (CellError::Spill, "#ÜBERLAUF!"),
    (CellError::Calc, "#KALK!"),
    (CellError::GettingData, "#DATEN_ABRUFEN"),
    (CellError::Circ, "#ZIRKEL!"),
];

/// How German Excel writes an error value.
pub fn german_error(e: CellError) -> &'static str {
    GERMAN_ERRORS.iter().find(|(x, _)| *x == e).map_or(e.as_str(), |(_, s)| s)
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\u{a0}' | '\u{202f}' | '\u{2009}')
}

impl Region {
    pub fn new(spec: Spec) -> Region {
        let symbol = spec.currency.replace('"', "");
        let code = |number: &str| if spec.currency_first { format!("\"{symbol}\"{number}") } else { format!("{number} \"{symbol}\"") };
        Region { currency_whole: code("#,##0"), currency_cents: code("#,##0.00"), spec }
    }

    /// True when text needs no translation between this region and files.
    pub fn is_en_us(&self) -> bool {
        self.spec.decimal == '.' && self.spec.group == ',' && self.spec.order == DateOrder::Mdy && !self.spec.german
    }

    pub fn is_group(&self, c: char) -> bool {
        let group = self.spec.group;
        c == group || (is_space(group) && is_space(c)) || (matches!(group, '\'' | '’') && matches!(c, '\'' | '’'))
    }

    /// Writes en-US digits (`1,234.5`) with this region's separators.
    pub fn digits(&self, s: &str) -> String {
        if self.spec.decimal == '.' && self.spec.group == ',' {
            return s.to_string();
        }
        s.chars()
            .map(|c| {
                if c == '.' {
                    self.spec.decimal
                } else if c == ',' {
                    self.spec.group
                } else {
                    c
                }
            })
            .collect()
    }

    pub fn boolean(&self, b: bool) -> &'static str {
        match (b, self.spec.german) {
            (true, false) => "TRUE",
            (false, false) => "FALSE",
            (true, true) => "WAHR",
            (false, true) => "FALSCH",
        }
    }

    /// TRUE and FALSE in English and in this region's language.
    pub fn parse_boolean(&self, s: &str) -> Option<bool> {
        [true, false].into_iter().find(|b| s.eq_ignore_ascii_case(self.boolean(*b)) || s.eq_ignore_ascii_case(en_us().boolean(*b)))
    }

    pub fn error(&self, e: CellError) -> &'static str {
        if self.spec.german { german_error(e) } else { e.as_str() }
    }

    /// An error value in English or in this region's language.
    pub fn parse_error(&self, s: &str) -> Option<CellError> {
        CellError::parse(s).or_else(|| {
            let upper = s.to_uppercase();
            GERMAN_ERRORS.iter().find(|(_, x)| self.spec.german && *x == upper).map(|(e, _)| *e)
        })
    }

    /// 1 to 12 for a month's name or at least its first three letters, in this region's language or
    /// in English.
    pub(crate) fn month(&self, s: &str) -> Option<u32> {
        let typed = s.trim_end_matches('.').to_lowercase();
        if typed.chars().count() < 3 {
            return None;
        }
        [&self.spec.names, english_names()].into_iter().find_map(|names| {
            let at = names.months.iter().position(|m| m.to_lowercase().starts_with(&typed));
            at.or_else(|| names.months_short.iter().position(|m| m.trim_end_matches('.').to_lowercase() == typed)).map(|i| i as u32 + 1)
        })
    }

    /// The format code that shows a built-in date or time format the way this region writes it.
    /// Other codes come back unchanged.
    pub fn format_code<'a>(&'a self, code: &'a str) -> &'a str {
        if std::ptr::eq(self, en_us()) {
            return code;
        }
        let s = &self.spec;
        match code {
            "m/d/yyyy" | "m/d/yy" | "mm-dd-yy" => &s.short_date,
            "d-mmm" => &s.day_month,
            "d-mmm-yy" => &s.day_month_year,
            "mmm-yy" => &s.month_year,
            "h:mm" => &s.short_time,
            "h:mm:ss" => &s.long_time,
            _ if code.starts_with("[$-F800]") => &s.long_date,
            _ if code.starts_with("[$-F400]") => &s.long_time,
            _ => code,
        }
    }

    /// A format code as `TEXT` gets it, in en-US syntax. Workbooks hold these codes as the person
    /// who wrote the formula typed them, so in a German region both `TT.MM.JJJJ` and `dd.mm.yyyy`,
    /// both `#.##0,00` and `#,##0.00` are read as meant.
    pub fn text_code(&self, code: &str) -> String {
        let mut out = String::with_capacity(code.len());
        // Quoted, escaped and bracketed text stays as it is.
        let mut plain: Vec<(usize, char)> = Vec::new();
        let cs: Vec<char> = code.chars().collect();
        let (mut quoted, mut bracket, mut skip) = (false, false, false);
        for (i, &c) in cs.iter().enumerate() {
            if std::mem::take(&mut skip) {
                continue;
            }
            match c {
                '"' if !bracket => quoted = !quoted,
                '[' if !quoted => bracket = true,
                ']' if bracket => bracket = false,
                '\\' | '_' | '*' if !quoted && !bracket => skip = true,
                _ if !quoted && !bracket => plain.push((i, c)),
                _ => {}
            }
        }
        let placeholder = |c: Option<&char>| matches!(c, Some('0' | '#' | '?'));
        let swaps = self.spec.decimal == ',' && {
            // The kind of the last separator between placeholders tells which way round it is.
            let marks: Vec<(usize, char)> = plain
                .iter()
                .filter(|(i, c)| matches!(c, '.' | ',') && placeholder(cs.get(i + 1)) && *i > 0 && placeholder(cs.get(i - 1)))
                .copied()
                .collect();
            let both = marks.iter().any(|m| m.1 == '.') && marks.iter().any(|m| m.1 == ',');
            marks.last().is_some_and(|&(i, c)| {
                let run = cs.iter().skip(i + 1).take_while(|c| placeholder(Some(c))).count();
                let thousands = run == 3 && cs.get(i - 1) == Some(&'#');
                if both || !thousands { c == ',' } else { c == '.' }
            })
        };
        let german_date = self.spec.german && plain.iter().any(|(_, c)| matches!(c, 'T' | 't' | 'J' | 'j'));
        if self.spec.german && code.trim().eq_ignore_ascii_case("standard") {
            return "General".into();
        }
        let mut plain = plain.into_iter().peekable();
        for (i, &c) in cs.iter().enumerate() {
            let open = plain.next_if(|p| p.0 == i).is_some();
            out.push(match c {
                '.' if open && swaps => ',',
                ',' if open && swaps => '.',
                'T' | 't' if open && german_date => 'd',
                'J' | 'j' if open && german_date => 'y',
                _ => c,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_codes_in_both_languages() {
        let de = Region::new(german());
        for (typed, read) in [
            ("TT.MM.JJJJ", "dd.MM.yyyy"),
            ("dd.mm.yyyy", "dd.mm.yyyy"),
            ("#.##0,00", "#,##0.00"),
            ("#,##0.00", "#,##0.00"),
            ("0,00", "0.00"),
            ("0.00", "0.00"),
            ("#.##0", "#,##0"),
            ("#,##0", "#,##0"),
            ("0,000", "0.000"),
            ("#.##0,00 \"Stück, netto\"", "#,##0.00 \"Stück, netto\""),
            ("Standard", "General"),
            ("hh:mm", "hh:mm"),
        ] {
            assert_eq!(de.text_code(typed), read, "{typed}");
        }
        assert_eq!(en_us().text_code("#,##0.00"), "#,##0.00");
    }

    #[test]
    fn words() {
        let de = Region::new(german());
        assert_eq!(de.parse_boolean("wahr"), Some(true));
        assert_eq!(de.parse_boolean("FALSE"), Some(false));
        assert_eq!(de.parse_error("#Überlauf!"), Some(CellError::Spill));
        assert_eq!(de.parse_error("#N/A"), Some(CellError::NA));
        assert_eq!(de.error(CellError::Div0), "#DIV/0!");
        assert_eq!(de.month("Mrz."), Some(3));
        assert_eq!(de.month("Dezember"), Some(12));
        assert_eq!(de.month("Oct"), Some(10));
        assert_eq!(de.digits("-1,234.5"), "-1.234,5");
        assert_eq!(de.currency_cents, "#,##0.00 \"€\"");
        assert_eq!(en_us().month("Mrz"), None);
    }
}
