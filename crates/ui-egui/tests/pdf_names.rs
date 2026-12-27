//! Names outside Western European keep their letters on the app's own way to a PDF: open an .xlsx,
//! then File › Export or File › Print.

use gridcraft_engine::Session;
use gridcraft_ui_egui::printing::Printer;
use gridcraft_ui_egui::{Services, SheetApp};
use serde_json::json;
use std::{cell::RefCell, rc::Rc};

const NAMES: [&str; 6] = ["Łukasz Wąsowski", "Şebnem Yağcı", "Γιώργος", "Дмитрий", "Party 🎉", "Jürgen Müßig"];

fn check(pdf: &[u8]) {
    let text = String::from_utf8_lossy(pdf);
    for c in "ŁąŞğıΓώДй🎉".chars() {
        let hex: String = c.encode_utf16(&mut [0; 2]).iter().map(|u| format!("{u:04X}")).collect();
        assert!(text.contains(&format!("> <{hex}>\n")), "{c} can't be read back");
    }
    assert!(!text.lines().any(|line| line.ends_with(") Tj") && line.contains('?')), "a character was replaced");
}

#[test]
fn exported_and_printed_names_keep_their_letters() {
    let dir = std::env::temp_dir().join(format!("gridcraft-pdf-names-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (book, exported) = (dir.join("Namen.xlsx"), dir.join("Namen.pdf"));
    let mut author = Session::new();
    author.new_workbook();
    author.run("range.setValues", json!({"range": "A1", "values": NAMES.map(|n| [n])})).unwrap();
    author.run("file.saveAs", json!({"path": book})).unwrap();

    let jobs = Rc::new(RefCell::new(Vec::new()));
    let observed = jobs.clone();
    let picked = exported.to_string_lossy().into_owned();
    let mut app = SheetApp::new(Session::new(), Services::default());
    app.services.pick_save = Some(Box::new(move |_| Some(picked.clone())));
    app.services.print_native = Some(Box::new(move |bytes, _| {
        observed.borrow_mut().push(bytes);
        std::sync::mpsc::channel().1
    }));
    app.run("file.open", json!({"path": book})).unwrap();
    app.run_or_alert("file.exportPdf", json!({}));
    check(&std::fs::read(&exported).unwrap());

    app.printing.printers.push(Printer { name: "Queue".into(), default: true });
    app.run("ui.printSettings", json!({"printer": "Queue"})).unwrap();
    app.run("ui.printSubmit", json!({})).unwrap();
    check(&jobs.borrow()[0]);
    let _ = std::fs::remove_dir_all(&dir);
}
