use std::collections::BTreeMap;

use super::*;
use crate::{PdfDoc, text_width};

/// Ubuntu Light as every font's twin, then a damaged file, then Noto Emoji.
struct Fonts;

impl FontSource for Fonts {
    fn faces(&self, _: Font, _: char) -> Vec<FaceKey> {
        ["missing", "ubuntu", "damaged", "emoji"].map(|f| FaceKey { file: f.into(), index: 0 }).to_vec()
    }
    fn read(&self, file: &str) -> Option<Cow<'static, [u8]>> {
        match file {
            "ubuntu" => Some(Cow::Borrowed(epaint_default_fonts::UBUNTU_LIGHT)),
            "emoji" => Some(Cow::Borrowed(epaint_default_fonts::NOTO_EMOJI_REGULAR)),
            "damaged" => Some(Cow::Borrowed(b"ttcf\x00\x01\x00\x00\xff\xff\xff\xff")),
            _ => None,
        }
    }
}

fn fonts() -> FontSet {
    FontSet::new(Box::new(Fonts))
}

fn pdf_of(lines: &[&str]) -> Vec<u8> {
    let mut doc = PdfDoc::with_fonts(fonts());
    let page = doc.add_page(612.0, 792.0);
    for (i, line) in lines.iter().enumerate() {
        page.text(20.0, 20.0 + 14.0 * i as f32, 12.0, Font::Helvetica, [0, 0, 0], line);
    }
    doc.finish()
}

fn between<'a>(s: &'a str, from: &str, to: &str) -> Option<&'a str> {
    let rest = &s[s.find(from)? + from.len()..];
    Some(&rest[..rest.find(to)?])
}

fn utf16(hex: &str) -> String {
    let units: Vec<u16> = (0..hex.len() / 4).map(|i| u16::from_str_radix(&hex[i * 4..i * 4 + 4], 16).unwrap()).collect();
    String::from_utf16(&units).unwrap()
}

/// What a reader copies out of the PDF: one string per text object, through the ToUnicode maps.
fn copied(pdf: &[u8]) -> Vec<String> {
    let pdf: String = pdf.iter().map(|b| char::from(*b)).collect();
    let object = |id: &str| between(&pdf, &format!("\n{id} 0 obj\n"), "\nendobj").unwrap().to_string();
    let mut maps: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let resources = between(&pdf, "/Font << ", ">>").unwrap();
    let words: Vec<&str> = resources.split_whitespace().collect();
    for font in words.chunks(4).filter(|w| w[0].starts_with("/E")) {
        let to_unicode = object(between(&object(font[1]), "/ToUnicode ", " 0 R").unwrap());
        let map = to_unicode.lines().filter(|l| l.starts_with('<') && l.contains("> <") && !l.contains("FFFF")).map(|l| {
            let (cid, text) = l.trim_matches(['<', '>']).split_once("> <").unwrap();
            (cid.to_string(), utf16(text))
        });
        maps.insert(font[0].to_string(), map.collect());
    }
    let mut out = Vec::new();
    let mut actual = None;
    for part in pdf.split("BT\n").skip(1) {
        let body = part.split("\nET").next().unwrap();
        let font = body.lines().nth(1).unwrap().split(' ').next().unwrap();
        out.push(match (actual.take(), maps.get(font)) {
            (Some(text), _) => text,
            (None, Some(map)) => body
                .split('<')
                .skip(1)
                .flat_map(|s| {
                    let hex = s.split('>').next().unwrap();
                    (0..hex.len() / 4).map(|i| hex[i * 4..i * 4 + 4].to_string()).collect::<Vec<_>>()
                })
                .map(|cid| map.get(&cid).cloned().unwrap_or_default())
                .collect(),
            (None, None) => between(body, "(", ") Tj").unwrap().to_string(),
        });
        actual = between(part, "/ActualText <FEFF", ">").map(utf16);
    }
    out
}

#[test]
fn names_keep_their_letters() {
    let names = ["Łukasz Wąsowski-Żółć", "Şebnem Yağcı İpek", "Dvořák Řehoř", "Γιώργος Παπαδόπουλος", "Дмитрий Щербаков"];
    let pdf = pdf_of(&names);
    assert_eq!(copied(&pdf), names, "each name is one text object and copies as typed");
    let s = String::from_utf8_lossy(&pdf);
    assert!(s.contains("/Subtype /Type0") && s.contains("/Encoding /Identity-H") && s.contains("/ToUnicode"));
    assert!(!s.contains("/BaseFont /Helvetica"), "a name is not split between two fonts");
    assert!(pdf.len() < 60_000, "only the letters in use are embedded: {} bytes", pdf.len());
}

#[test]
fn western_european_text_is_written_as_before() {
    let draw = |mut doc: PdfDoc| {
        let page = doc.add_page(612.0, 792.0);
        page.text(20.0, 20.0, 12.0, Font::Helvetica, [0, 0, 0], "Jürgen Müßig – 12 € „Zitat“ … ™");
        page.text_rotated(40.0, 60.0, 9.0, Font::TimesBold, [9, 9, 9], "Hélène Šimek\tŸ", 0.7);
        doc.finish()
    };
    assert_eq!(draw(PdfDoc::with_fonts(fonts())), draw(PdfDoc::new()));
    let text = "Jürgen Müßig – 12 €";
    assert_eq!(fonts().text_width(Font::Helvetica, 11.0, text), text_width(Font::Helvetica, 11.0, text));
}

#[test]
fn emoji_stand_beside_the_standard_font() {
    let copy = copied(&pdf_of(&["Party 🎉 ❤\u{FE0F} 👍"]));
    assert_eq!(copy.concat(), "Party 🎉 ❤\u{FE0F} 👍");
    assert_eq!(copy[0], "Party ", "Western European text around an emoji keeps its font");
}

#[test]
fn characters_without_a_glyph_are_boxes_that_copy_as_typed() {
    // Neither font has Tamil.
    let pdf = pdf_of(&["Ł அஆ!"]);
    assert_eq!(copied(&pdf).concat(), "Ł அஆ!");
    // Without any face there is nothing to draw a box with.
    let mut doc = PdfDoc::new();
    doc.add_page(100.0, 100.0).text(1.0, 9.0, 9.0, Font::Helvetica, [0, 0, 0], "Ł!");
    assert!(String::from_utf8_lossy(&doc.finish()).contains("(?!) Tj"));
}

#[test]
fn invisible_characters_draw_nothing() {
    let f = fonts();
    let plain = f.text_width(Font::Helvetica, 10.0, "Total");
    assert_eq!(f.text_width(Font::Helvetica, 10.0, "To\u{200B}tal\u{FEFF}"), plain);
    assert_eq!(copied(&pdf_of(&["To\u{200B}tal"])).concat(), "Total");
}

#[test]
fn a_glyph_that_stands_for_two_characters_copies_as_both() {
    // Ubuntu draws the Greek omega and the ohm sign with one glyph, as it does Δ and ∆.
    let text = "Ω Ω Δ ∆";
    assert_eq!(copied(&pdf_of(&[text])).concat(), text);
}

#[test]
fn right_to_left_runs_are_drawn_from_the_right() {
    // The boxes that stand for the missing Hebrew glyphs show the order.
    assert_eq!(copied(&pdf_of(&["Ł אב x"])).concat(), "Ł אב x", "a left-to-right line keeps its order");
    assert_eq!(copied(&pdf_of(&["אב 34"])).concat(), "34 אב", "a right-to-left line starts at the right");
}

#[test]
fn the_measured_width_is_the_drawn_width() {
    for text in ["Łukasz", "Party 🎉!", "Ł அ", "e\u{0301}Ł", "👍\u{1F3FD} ok"] {
        let set = fonts();
        let measured = set.text_width(Font::HelveticaBold, 10.0, text);
        let state = &mut *set.state.borrow_mut();
        let runs = state.line(&Fonts, Font::HelveticaBold, text);
        let drawn: f32 = runs.iter().map(|r| state.width(Font::HelveticaBold, r)).sum::<f32>() / 100.0;
        assert!((measured - drawn).abs() < 0.01, "{text}: {measured} vs {drawn}");
    }
}

#[test]
fn hostile_text_never_panics() {
    let mut doc = PdfDoc::with_fonts(fonts());
    let page = doc.add_page(612.0, 792.0);
    let marks = format!("Ł{}", "\u{0301}".repeat(5000));
    for text in
        ["\u{FE0F}", "\u{200D}\u{200D}", "\u{0301}", "\u{0}Ł\u{1F}", "\u{202E}Łא\u{202C}", "\u{10FFFF}", "\u{1F1E9}", "\n\u{2029}Ł\nא", &marks]
    {
        for size in [f32::NAN, 0.0, 1e-9, 12.0, f32::MAX] {
            page.text_rotated(10.0, 10.0, size, Font::Courier, [0, 0, 0], text, f32::NAN);
        }
        assert!(page.fonts().text_width(Font::Courier, 12.0, text).is_finite());
    }
    assert!(doc.finish().ends_with(b"%%EOF\n"));
}
