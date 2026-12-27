//! Localized aliases accepted at user-entry boundaries; file syntax stays English.

use gridcraft_core::CellError;

use crate::{Expr, ParseError, parser};

/// Formula-entry syntax selected by the interface language. Other interface languages
/// currently use the canonical English function table until a translation table is supplied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FormulaLocale {
    #[default]
    En,
    Es,
    De,
    /// German names with Switzerland's decimal point.
    DeCh,
    /// English names, with the separators of the regions that write a decimal comma.
    Comma,
}

const SPANISH: &[(&str, &str)] = &[
    ("SUM", "SUMA"),
    ("AVERAGE", "PROMEDIO"),
    ("IF", "SI"),
    ("COUNT", "CONTAR"),
    ("SUMIF", "SUMAR.SI"),
    ("COUNTIF", "CONTAR.SI"),
    ("VLOOKUP", "BUSCARV"),
    ("TODAY", "HOY"),
    ("TRUE", "VERDADERO"),
    ("FALSE", "FALSO"),
];

/// How German Excel writes the parts of a table in a structured reference.
const GERMAN_ITEMS: [(&str, &str); 5] =
    [("#All", "#Alle"), ("#Data", "#Daten"), ("#Headers", "#Kopfzeilen"), ("#Totals", "#Ergebnisse"), ("#This Row", "#Diese Zeile")];

impl FormulaLocale {
    /// The syntax people type in this process's region.
    pub fn current() -> FormulaLocale {
        let region = &gridcraft_core::region::current().spec;
        match (region.german, region.decimal) {
            (true, ',') => Self::De,
            (true, _) => Self::DeCh,
            (false, ',') => Self::Comma,
            _ => Self::En,
        }
    }
    pub fn list_separator(self) -> char {
        if self == Self::En { ',' } else { ';' }
    }
    pub fn decimal_separator(self) -> char {
        if matches!(self, Self::En | Self::DeCh) { '.' } else { ',' }
    }
    pub fn array_column_separator(self) -> char {
        match self {
            Self::En => ',',
            Self::De => '.',
            Self::Es | Self::DeCh | Self::Comma => '\\',
        }
    }
    fn names(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::En | Self::Comma => &[],
            Self::Es => SPANISH,
            Self::De | Self::DeCh => crate::german::NAMES,
        }
    }
    pub fn function_name(self, canonical: &str) -> &str {
        self.names().iter().find(|(en, _)| en.eq_ignore_ascii_case(canonical)).map(|(_, own)| *own).unwrap_or(canonical)
    }
    pub fn canonical_name(self, localized: &str) -> &str {
        if self.names().is_empty() {
            return localized;
        }
        let upper = localized.to_uppercase();
        self.names().iter().find(|(_, own)| *own == upper).map(|(en, _)| *en).unwrap_or(localized)
    }
    fn is_german(self) -> bool {
        matches!(self, Self::De | Self::DeCh)
    }
    fn boolean(self, value: bool) -> &'static str {
        match (self, value) {
            (Self::Es, true) => "VERDADERO",
            (Self::Es, false) => "FALSO",
            (Self::De | Self::DeCh, true) => "WAHR",
            (Self::De | Self::DeCh, false) => "FALSCH",
            (_, true) => "TRUE",
            (_, false) => "FALSE",
        }
    }
    pub(crate) fn error(self, e: CellError) -> &'static str {
        if self.is_german() { gridcraft_core::region::german_error(e) } else { e.as_str() }
    }
    /// The inside of a structured reference's brackets as files write it, from what was typed.
    pub(crate) fn struct_from(self, body: &str) -> String {
        if self == Self::En {
            return body.to_string();
        }
        let mut s = body.replace("];[", "],[").replace("]; [", "],[");
        if self.is_german() {
            for (en, de) in GERMAN_ITEMS {
                s = replace_word(&s, de, en);
            }
        }
        s
    }
    fn struct_to(self, body: &str) -> String {
        let mut s = body.replace("],[", "];[").replace("], [", "];[");
        if self.is_german() {
            for (en, de) in GERMAN_ITEMS {
                s = replace_word(&s, en, de);
            }
        }
        s
    }
}

/// Replaces `[from]` with `[to]`, whatever its case, and a body that is only `from`.
fn replace_word(s: &str, from: &str, to: &str) -> String {
    if s.eq_ignore_ascii_case(from) {
        return to.to_string();
    }
    let wrapped = format!("[{from}]");
    let mut out = String::new();
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        if let Some(head) = rest.get(..wrapped.len())
            && head.eq_ignore_ascii_case(&wrapped)
        {
            out.push_str(&format!("[{to}]"));
            rest = rest.get(wrapped.len()..).unwrap_or("");
        } else {
            out.push(c);
            rest = rest.get(c.len_utf8()..).unwrap_or("");
        }
    }
    out
}

/// Parses UI input using the selected function table and separators. Existing names and
/// LET/LAMBDA bindings take precedence over aliases. File and API syntax uses [`crate::parse`].
pub fn parse_input(src: &str, locale: FormulaLocale, known_name: impl Fn(&str) -> bool) -> Result<Expr, ParseError> {
    let mut expr = parser::parse_syntax(src, locale)?;
    if !locale.names().is_empty() {
        normalize(&mut expr, locale, &known_name, &mut Vec::new(), 0, false)?;
    }
    Ok(expr)
}

/// Prints canonical expressions for editing. Name collisions retain the canonical spelling
/// so displaying then committing a formula never changes a defined-name reference.
pub fn print_input(expr: &Expr, locale: FormulaLocale, known_name: impl Fn(&str) -> bool) -> Result<String, ParseError> {
    // Check before cloning/printing: a flat operator chain can produce a deep AST even
    // though the parser itself did not recurse deeply.
    let mut pending = vec![(expr, 0usize)];
    while let Some((node, depth)) = pending.pop() {
        if depth > parser::MAX_DEPTH {
            return Err(ParseError { msg: "formula is nested too deeply".into(), pos: 0 });
        }
        match node {
            Expr::Unary(_, child) | Expr::Paren(child) => pending.push((child, depth + 1)),
            Expr::Binary(_, left, right) => {
                pending.push((left, depth + 1));
                pending.push((right, depth + 1));
            }
            Expr::Call(_, args) => pending.extend(args.iter().map(|e| (e, depth + 1))),
            Expr::Invoke(callee, args) => {
                pending.push((callee, depth + 1));
                pending.extend(args.iter().map(|e| (e, depth + 1)));
            }
            Expr::Array(rows) => pending.extend(rows.iter().flatten().map(|e| (e, depth + 1))),
            _ => {}
        }
    }
    if locale == FormulaLocale::En {
        return Ok(crate::print(expr));
    }
    let mut expr = expr.clone();
    normalize(&mut expr, locale, &known_name, &mut Vec::new(), 0, true)?;
    let canonical = crate::print(&expr);
    let tokens = crate::lexer::tokenize(&canonical).map_err(|e| ParseError { msg: e.msg, pos: e.pos })?;
    let mut out = String::new();
    let mut array_depth = 0usize;
    for token in tokens {
        use crate::lexer::Tok;
        let text = canonical.get(token.start..token.end).unwrap_or("");
        match token.tok {
            Tok::LBrace => {
                array_depth += 1;
                out.push_str(text);
            }
            Tok::RBrace => {
                array_depth = array_depth.saturating_sub(1);
                out.push_str(text);
            }
            Tok::Number(_) => out.push_str(&text.replace('.', &locale.decimal_separator().to_string())),
            Tok::Comma => out.push(if array_depth > 0 { locale.array_column_separator() } else { locale.list_separator() }),
            Tok::Error(e) => out.push_str(locale.error(e)),
            Tok::Struct(_) => out.push_str(&locale.struct_to(text)),
            _ => out.push_str(text),
        }
    }
    Ok(out)
}

pub(crate) fn boolean_alias(name: &str, locale: FormulaLocale) -> Option<bool> {
    [true, false].into_iter().find(|value| name.eq_ignore_ascii_case(locale.boolean(*value)))
}

fn normalize(
    expr: &mut Expr,
    locale: FormulaLocale,
    known_name: &impl Fn(&str) -> bool,
    bindings: &mut Vec<String>,
    depth: usize,
    display: bool,
) -> Result<(), ParseError> {
    if depth > parser::MAX_DEPTH {
        return Err(ParseError { msg: "formula is nested too deeply".into(), pos: 0 });
    }
    let bound = |name: &str, bindings: &[String]| bindings.iter().rev().any(|n| n.eq_ignore_ascii_case(name)) || known_name(name);
    match expr {
        Expr::Bool(value) if display => {
            let alias = locale.boolean(*value);
            if !bound(alias, bindings) {
                *expr = Expr::Name(alias.into());
            }
        }
        Expr::Name(name) if !display && !bound(name, bindings) => {
            if let Some(value) = boolean_alias(name, locale) {
                *expr = Expr::Bool(value);
            }
        }
        Expr::Call(name, args) if name == "LET" && args.len() >= 3 && !args.len().is_multiple_of(2) => {
            let saved = bindings.len();
            if let Some((body, pairs)) = args.split_last_mut() {
                for pair in pairs.chunks_mut(2) {
                    if let [declaration, value] = pair {
                        // The new name is not in scope in its own value expression.
                        normalize(value, locale, known_name, bindings, depth + 1, display)?;
                        if let Expr::Name(name) = declaration {
                            bindings.push(name.clone());
                        }
                    }
                }
                normalize(body, locale, known_name, bindings, depth + 1, display)?;
            }
            bindings.truncate(saved);
        }
        Expr::Call(name, args) if name == "LAMBDA" => {
            let saved = bindings.len();
            if let Some((body, params)) = args.split_last_mut() {
                for param in params {
                    if let Expr::Name(name) = param {
                        bindings.push(name.clone());
                    }
                }
                normalize(body, locale, known_name, bindings, depth + 1, display)?;
            }
            bindings.truncate(saved);
        }
        Expr::Call(name, args) => {
            let alias = if display { locale.function_name(name) } else { locale.canonical_name(name) };
            if !bound(name, bindings) && (!display || !bound(alias, bindings)) {
                *name = alias.to_string();
            }
            for arg in args {
                // A function passed by its name (`BYROW(A1:B2, SUM)`).
                if let Expr::Name(name) = arg
                    && boolean_alias(name, locale).is_none()
                {
                    let alias = if display { locale.function_name(name) } else { locale.canonical_name(name) };
                    if alias != name.as_str() && !bound(name, bindings) && !bound(alias, bindings) {
                        *name = alias.to_string();
                        continue;
                    }
                }
                normalize(arg, locale, known_name, bindings, depth + 1, display)?;
            }
        }
        Expr::Invoke(callee, args) => {
            normalize(callee, locale, known_name, bindings, depth + 1, display)?;
            for arg in args {
                normalize(arg, locale, known_name, bindings, depth + 1, display)?;
            }
        }
        Expr::Unary(_, child) | Expr::Paren(child) => normalize(child, locale, known_name, bindings, depth + 1, display)?,
        Expr::Binary(_, left, right) => {
            normalize(left, locale, known_name, bindings, depth + 1, display)?;
            normalize(right, locale, known_name, bindings, depth + 1, display)?;
        }
        Expr::Array(rows) if display => {
            for row in rows {
                for child in row {
                    normalize(child, locale, known_name, bindings, depth + 1, display)?;
                }
            }
        }
        // Array elements have already been parsed as literals. Sheet/structured references
        // contain user-defined labels and must not be translated.
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both_ways(german: &str, english: &str) {
        let known = |name: &str| name.eq_ignore_ascii_case("Umsatz");
        let expr = parse_input(german, FormulaLocale::De, known).unwrap_or_else(|e| panic!("{german}: {e}"));
        assert_eq!(crate::print(&expr), english);
        let stored = crate::parse(english).unwrap_or_else(|e| panic!("{english}: {e}"));
        assert_eq!(print_input(&stored, FormulaLocale::De, known).as_deref(), Ok(german));
    }

    #[test]
    fn german_formulas() {
        both_ways("SUMME(A1;B1:B3)", "SUM(A1,B1:B3)");
        both_ways("WENN(A1>=1,5;WAHR;\"a;b,c\")", "IF(A1>=1.5,TRUE,\"a;b,c\")");
        both_ways("ZÄHLENWENN(Tabelle1[Größe];\">3,5\")", "COUNTIF(Tabelle1[Größe],\">3,5\")");
        both_ways("SVERWEIS(A1;'Mein Blatt'!$A$1:$C$9;3;FALSCH)", "VLOOKUP(A1,'Mein Blatt'!$A$1:$C$9,3,FALSE)");
        both_ways("SUMME({1,5.2;3.4})", "SUM({1.5,2;3,4})");
        both_ways("WENNFEHLER(A1;#NV)", "IFERROR(A1,#N/A)");
        both_ways("A1=#ÜBERLAUF!", "A1=#SPILL!");
        both_ways("Tabelle1[[#Kopfzeilen];[Umsatz netto]]", "Tabelle1[[#Headers],[Umsatz netto]]");
        both_ways("SUMME(Tabelle1[#Alle])", "SUM(Tabelle1[#All])");
        both_ways("Umsatz*1,19", "Umsatz*1.19");
        both_ways("NACHZEILE(A1:B2;SUMME)", "BYROW(A1:B2,SUM)");
        both_ways("STABW.S(A1:A9)+NORM.VERT(1;0;1;WAHR)", "STDEV.S(A1:A9)+NORM.DIST(1,0,1,TRUE)");
        both_ways("LET(summe;A1;summe*2)", "LET(summe,A1,summe*2)");
    }

    #[test]
    fn typed_loosely() {
        let read = |s: &str| parse_input(s, FormulaLocale::De, |_| false).map(|e| crate::print(&e));
        assert_eq!(read("summe(a1;b1)").as_deref(), Ok("SUM(A1,B1)"));
        assert_eq!(read("zählenwenn(A:A;wahr)").as_deref(), Ok("COUNTIF(A:A,TRUE)"));
        assert_eq!(read("kgrößte(A1:A3;1)").as_deref(), Ok("LARGE(A1:A3,1)"));
        assert_eq!(read("SUM(A1;B1)").as_deref(), Ok("SUM(A1,B1)"));
        assert_eq!(read("=#nv").as_deref(), Ok("#N/A"));
        assert!(read("SUMME(A1;").is_err());
        let french = parse_input("SUM(1,5;A1)", FormulaLocale::Comma, |_| false).map(|e| crate::print(&e));
        assert_eq!(french.as_deref(), Ok("SUM(1.5,A1)"));
        let swiss = parse_input("SUMME(1.5;A1)", FormulaLocale::DeCh, |_| false).map(|e| crate::print(&e));
        assert_eq!(swiss.as_deref(), Ok("SUM(1.5,A1)"));
    }

    #[test]
    fn german_names_are_unambiguous() {
        let names = crate::german::NAMES;
        for (i, (en, de)) in names.iter().enumerate() {
            assert!(names.iter().skip(i + 1).all(|(e, d)| e != en && d != de), "{de}");
            assert!(!names.iter().any(|(e, _)| e == de && e != en), "{de} is another function in English");
        }
    }
}
