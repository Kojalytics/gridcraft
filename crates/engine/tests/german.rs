//! The engine in a German process: what people type, what cells show and what files hold.
#![allow(clippy::unwrap_used, clippy::panic)]

use gridcraft_core::{CellRef, Value, region};
use gridcraft_engine::{Session, display};
use serde_json::json;

fn session() -> Session {
    region::set(region::german());
    let mut s = Session::new();
    s.execute("file.new", json!({})).unwrap();
    s
}

fn at(cell: &str) -> CellRef {
    CellRef::parse(cell).unwrap()
}

fn enter(s: &mut Session, cell: &str, text: &str) {
    s.execute("cell.set", json!({"cell": cell, "input": text, "typed": true})).unwrap_or_else(|e| panic!("{text}: {e}"));
}

/// What the cell shows, what the entry line shows, and what the file holds.
fn seen(s: &Session, cell: &str) -> (String, String, String) {
    let wb = &s.active().unwrap().wb;
    let sh = wb.sheet(0).unwrap();
    (display::cell_text(wb, sh, at(cell)), display::typed_text(wb, sh, 0, at(cell)), sh.input_text(at(cell)))
}

fn check(s: &Session, cell: &str, shown: &str, typed: &str, stored: &str) {
    assert_eq!(seen(s, cell), (shown.into(), typed.into(), stored.into()), "{cell}");
}

#[test]
fn typed_and_shown() {
    let mut s = session();
    for (cell, text, shown, stored) in [
        ("A1", "3,5", "3,5", "3.5"),
        ("A2", "1.234,50", "1.234,50", "1234.5"),
        ("A3", "27.12.2026", "27.12.2026", "46383"),
        ("A4", "8:05", "08:05", "0.336805555555556"),
        ("A5", "12,5%", "12,50%", "0.125"),
        ("A6", "19,99 €", "19,99 €", "19.99"),
        ("A7", "WAHR", "WAHR", "TRUE"),
        ("A8", "#NV", "#NV", "#N/A"),
        ("A9", "Straße, 5", "Straße, 5", "Straße, 5"),
        ("A10", "27.12.", "27. Dez", ""),
        ("A11", "3.50", "3.50", "3.50"),
        ("A12", "'0123", "0123", "0123"),
    ] {
        enter(&mut s, cell, text);
        let seen = seen(&s, cell);
        assert_eq!(seen.0, shown, "{cell}");
        if !stored.is_empty() {
            assert_eq!(seen.2, stored, "{cell}");
        }
        // The entry line can be confirmed as it is.
        enter(&mut s, cell, &seen.1);
        assert_eq!(self::seen(&s, cell), seen, "{cell} typed again");
    }
    check(&s, "A2", "1.234,50", "1234,5", "1234.5");
    check(&s, "A3", "27.12.2026", "27.12.2026", "46383");
    check(&s, "A5", "12,50%", "12,5%", "0.125");
    check(&s, "A12", "0123", "'0123", "0123");
    // A number typed into a percentage cell.
    enter(&mut s, "A5", "15");
    assert_eq!(seen(&s, "A5").2, "0.15");
}

#[test]
fn formulas() {
    let mut s = session();
    enter(&mut s, "A1", "1,5");
    enter(&mut s, "A2", "2,25");
    enter(&mut s, "A3", "10.3.2026");
    for (cell, typed, shown, stored) in [
        ("B1", "=SUMME(A1;A2)", "3,75", "=SUM(A1,A2)"),
        ("B2", "=WENN(A1>1,2;\"ja\";\"nein\")", "ja", "=IF(A1>1.2,\"ja\",\"nein\")"),
        ("B3", "=A1&\" m\"", "1,5 m", "=A1&\" m\""),
        ("B4", "=TEXT(A3;\"TT.MM.JJJJ\")", "10.03.2026", "=TEXT(A3,\"TT.MM.JJJJ\")"),
        ("B5", "=TEXT(1234,5;\"#.##0,00\")", "1.234,50", "=TEXT(1234.5,\"#.##0,00\")"),
        ("B6", "=ZÄHLENWENN(A1:A2;\">1,5\")", "1", "=COUNTIF(A1:A2,\">1,5\")"),
        ("B7", "=\"2,5\"*2", "5", "=\"2,5\"*2"),
        ("B8", "=1/0", "#DIV/0!", "=1/0"),
        ("B9", "=SVERWEIS(9;A1:B2;1;FALSCH)", "#NV", "=VLOOKUP(9,A1:B2,1,FALSE)"),
        ("B10", "=DATUM(2026;12;24)", "24.12.2026", "=DATE(2026,12,24)"),
        ("B11", "=TEXT(A3;\"MMMM\")", "März", "=TEXT(A3,\"MMMM\")"),
        ("B12", "=WERT(\"1.234,5\")", "1234,5", "=VALUE(\"1.234,5\")"),
        ("B13", "=ISTZAHL(A1)", "WAHR", "=ISNUMBER(A1)"),
        ("B14", "=A1=1,5", "WAHR", "=A1=1.5"),
    ] {
        enter(&mut s, cell, typed);
        check(&s, cell, shown, typed, stored);
    }
    // Forgotten brackets are closed, other mistakes are refused.
    enter(&mut s, "C1", "=SUMME(A1;RUNDEN(A2;1");
    check(&s, "C1", "3,8", "=SUMME(A1;RUNDEN(A2;1))", "=SUM(A1,ROUND(A2,1))");
    assert!(s.execute("cell.set", json!({"cell": "C2", "input": "=SUMME(A1;*)", "typed": true})).is_err());
    // Commands and files keep speaking English.
    s.execute("cell.set", json!({"cell": "C3", "input": "=SUM(A1,1.5)"})).unwrap();
    check(&s, "C3", "3", "=SUMME(A1;1,5)", "=SUM(A1,1.5)");
    s.execute("cell.set", json!({"cell": "C4", "input": "1/2/2026"})).unwrap();
    assert_eq!(seen(&s, "C4").0, "02.01.2026");
}

#[test]
fn files_stay_english() {
    let mut s = session();
    enter(&mut s, "A1", "1.234,5");
    enter(&mut s, "A2", "=SUMME(A1;0,5)");
    enter(&mut s, "A3", "24.12.2026");
    let saved = gridcraft_engine::io::save_bytes(&s.active().unwrap().wb, "x.xlsx").unwrap();
    let (wb, _) = gridcraft_engine::io::open_bytes("x.xlsx", &saved).unwrap();
    let sh = wb.sheet(0).unwrap();
    assert_eq!(sh.value(at("A1")), Value::Number(1234.5));
    assert_eq!(sh.input_text(at("A2")), "=SUM(A1,0.5)");
    assert_eq!(sh.value(at("A2")), Value::Number(1235.0));
    assert_eq!(wb.styles.get(sh.style_id(at("A3"))).num_fmt.as_str(), "m/d/yyyy");
    assert_eq!(display::cell_text(&wb, sh, at("A3")), "24.12.2026");
}

#[test]
fn pasted_found_and_filled() {
    let mut s = session();
    s.execute("edit.paste", json!({"text": "Ware\tPreis\nBrot\t3,49\nButter\t1.002,10\n\t=SUMME(B2:B3)", "at": "A1"})).unwrap();
    check(&s, "B2", "3,49", "3,49", "3.49");
    check(&s, "B4", "1005,59", "=SUMME(B2:B3)", "=SUM(B2:B3)");
    let hit = s.execute("edit.find", json!({"what": "3,49"})).unwrap();
    assert_eq!(hit["cell"], "B2");
    s.execute("edit.replace", json!({"what": "3,49", "with": "3,99"})).unwrap();
    check(&s, "B2", "3,99", "3,99", "3.99");
    enter(&mut s, "D1", "Montag");
    s.execute("selection.set", json!({"range": "D1"})).unwrap();
    s.execute("edit.autoFill", json!({"target": "D1:D3"})).unwrap();
    assert_eq!(seen(&s, "D3").0, "Mittwoch");
}

#[test]
fn csv() {
    session();
    let (wb, _) = gridcraft_engine::io::open_bytes("x.csv", "Ware;Preis;Datum\nBrot;3,49;24.12.2026\n".as_bytes()).unwrap();
    assert_eq!(wb.sheet(0).unwrap().value(at("B2")), Value::Number(3.49));
    let saved = String::from_utf8(gridcraft_engine::io::save_bytes(&wb, "x.csv").unwrap()).unwrap();
    assert!(saved.contains("Brot;3,49;24.12.2026"), "{saved}");
    // Written with commas: an English file.
    let (wb, _) = gridcraft_engine::io::open_bytes("x.csv", b"Item,Price\nBread,3.49\nMilk,1.05\n").unwrap();
    assert_eq!(wb.sheet(0).unwrap().value(at("B2")), Value::Number(3.49));
    assert_eq!(wb.sheet(0).unwrap().value(at("B3")), Value::Number(1.05));
}
