//! Which fonts the PDF export embeds for text outside Western European.
//!
//! The faces are the computer's own, so nothing is bundled for them and every script it can show
//! prints. Behind them stand two fonts that egui builds into the apps anyway: Noto Emoji, which
//! also draws the emoji on screen, and Ubuntu Light, for computers (and browsers) without a font
//! folder. A missing file is no error, the next candidate gets its turn. Whether a font's licence
//! allows embedding is checked by `gridcraft-pdf`.

use std::borrow::Cow;

use gridcraft_core::Value;
use gridcraft_model::Workbook;
use gridcraft_pdf::{FaceKey, Family, Font, FontSet, FontSource};

/// A font file is skipped past this size, as in the UI's font scan.
const MAX_FONT_FILE: u64 = 64 << 20;

const NOTO_EMOJI: &str = "built-in:NotoEmoji-Regular";
const UBUNTU_LIGHT: &str = "built-in:Ubuntu-Light";

/// The fonts for printing `wb`.
pub fn for_workbook(wb: &Workbook) -> FontSet {
    FontSet::new(Box::new(SystemFonts { japanese: has_kana(wb), windows: windows_fonts() }))
}

struct SystemFonts {
    /// Han characters take their Japanese shapes: some text in the workbook is written in kana.
    japanese: bool,
    windows: String,
}

fn windows_fonts() -> String {
    std::env::var("WINDIR").map(|w| format!("{w}\\Fonts")).unwrap_or_else(|_| "C:\\Windows\\Fonts".into())
}

fn has_kana(wb: &Workbook) -> bool {
    let kana = |c: char| matches!(c, '\u{3041}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' | '\u{FF66}'..='\u{FF9D}');
    wb.sheets.iter().any(|s| s.name.contains(kana) || s.cells.iter().any(|(_, c)| matches!(&c.value, Value::Text(t) if t.contains(kana))))
}

#[derive(Clone, Copy, PartialEq)]
enum Script {
    /// Latin, Greek, Cyrillic and whatever else the twin fonts carry.
    General,
    Han,
    Hangul,
    Arabic,
    Hebrew,
    Thai,
    Devanagari,
    Symbol,
}

fn script(c: char) -> Script {
    match c as u32 {
        0x0590..=0x05FF | 0xFB1D..=0xFB4F => Script::Hebrew,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x0870..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFE => Script::Arabic,
        0x0900..=0x097F => Script::Devanagari,
        0x0E00..=0x0E7F => Script::Thai,
        0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7FF => Script::Hangul,
        0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF => Script::Han,
        0x2190..=0x2BFF | 0x1F000..=0x1FBFF => Script::Symbol,
        _ => Script::General,
    }
}

/// Collects candidate files for the platform the app runs on.
struct Candidates<'a> {
    windows: &'a str,
    out: Vec<FaceKey>,
}

impl Candidates<'_> {
    fn add(&mut self, file: String, index: u32) {
        self.out.push(FaceKey { file, index });
    }
    fn mac(&mut self, file: &str, index: u32) {
        if cfg!(target_os = "macos") {
            self.add(format!("/System/Library/Fonts/{file}"), index);
        }
    }
    fn win(&mut self, file: &str, index: u32) {
        if cfg!(windows) {
            self.add(format!("{}\\{file}", self.windows), index);
        }
    }
    /// `dirs` below the usual font folders of Linux and BSD.
    fn unix(&mut self, dirs: &[&str], file: &str, index: u32) {
        if cfg!(all(unix, not(target_vendor = "apple"))) {
            for root in ["/usr/share/fonts", "/usr/local/share/fonts"] {
                for dir in dirs {
                    self.add(format!("{root}/{dir}/{file}"), index);
                }
            }
        }
    }

    /// Fonts of the same design and widths as the standard PDF font, then others that carry
    /// Latin, Greek and Cyrillic.
    fn twins(&mut self, family: Family, bold: bool, italic: bool) {
        let nth = usize::from(bold) + 2 * usize::from(italic);
        let pick = |names: [&'static str; 4]| names[nth];
        let (arial, win, liberation, dejavu) = match family {
            Family::Sans => (
                pick(["Arial", "Arial Bold", "Arial Italic", "Arial Bold Italic"]),
                pick(["arial", "arialbd", "ariali", "arialbi"]),
                "LiberationSans",
                pick(["DejaVuSans", "DejaVuSans-Bold", "DejaVuSans-Oblique", "DejaVuSans-BoldOblique"]),
            ),
            Family::Serif => (
                pick(["Times New Roman", "Times New Roman Bold", "Times New Roman Italic", "Times New Roman Bold Italic"]),
                pick(["times", "timesbd", "timesi", "timesbi"]),
                "LiberationSerif",
                pick(["DejaVuSerif", "DejaVuSerif-Bold", "DejaVuSerif-Italic", "DejaVuSerif-BoldItalic"]),
            ),
            Family::Mono => (
                pick(["Courier New", "Courier New Bold", "Courier New Italic", "Courier New Bold Italic"]),
                pick(["cour", "courbd", "couri", "courbi"]),
                "LiberationMono",
                pick(["DejaVuSansMono", "DejaVuSansMono-Bold", "DejaVuSansMono-Oblique", "DejaVuSansMono-BoldOblique"]),
            ),
        };
        if family == Family::Sans {
            // The very font macOS shows for the standard one.
            self.mac("Helvetica.ttc", nth as u32);
        }
        self.mac(&format!("Supplemental/{arial}.ttf"), 0);
        self.win(&format!("{win}.ttf"), 0);
        let style = pick(["Regular", "Bold", "Italic", "BoldItalic"]);
        const LIBERATION: [&str; 7] = [
            "truetype/liberation",
            "truetype/liberation2",
            "liberation",
            "liberation-sans-fonts",
            "liberation-serif-fonts",
            "liberation-mono-fonts",
            "TTF",
        ];
        self.unix(&LIBERATION, &format!("{liberation}-{style}.ttf"), 0);
        self.unix(&DEJAVU, &format!("{dejavu}.ttf"), 0);
        // Newer currency signs (₽ ₺), which Arial on the Mac lacks.
        self.mac("HelveticaNeue.ttc", u32::from(bold));
        self.win(if bold { "segoeuib.ttf" } else { "segoeui.ttf" }, 0);
    }

    fn japanese(&mut self, bold: bool) {
        self.mac(if bold { "ヒラギノ角ゴシック W6.ttc" } else { "ヒラギノ角ゴシック W3.ttc" }, 0);
        self.win(if bold { "YuGothB.ttc" } else { "YuGothR.ttc" }, 0);
        self.win("msgothic.ttc", 0);
        self.noto_cjk("jp", 0, bold);
    }

    fn chinese(&mut self, bold: bool) {
        self.mac("Hiragino Sans GB.ttc", if bold { 2 } else { 0 });
        self.win(if bold { "msyhbd.ttc" } else { "msyh.ttc" }, 0);
        self.win("simsun.ttc", 0);
        self.noto_cjk("sc", 2, bold);
        self.unix(&["truetype/wqy", "wenquanyi"], "wqy-microhei.ttc", 0);
    }

    fn korean(&mut self, bold: bool) {
        self.mac("AppleSDGothicNeo.ttc", if bold { 6 } else { 0 });
        self.win(if bold { "malgunbd.ttf" } else { "malgun.ttf" }, 0);
        self.noto_cjk("kr", 1, bold);
    }

    fn noto_cjk(&mut self, region: &str, index: u32, bold: bool) {
        const DIRS: [&str; 5] = ["opentype/noto", "google-noto-cjk", "noto-cjk", "truetype/noto", "noto"];
        let style = if bold { "Bold" } else { "Regular" };
        self.unix(&DIRS, &format!("NotoSansCJK-{style}.ttc"), index);
        self.unix(&DIRS, &format!("NotoSansCJK{region}-{style}.otf"), 0);
    }

    fn noto_sans(&mut self, script: &str) {
        self.unix(&["truetype/noto", "google-noto", "noto"], &format!("NotoSans{script}-Regular.ttf"), 0);
    }

    fn symbols(&mut self) {
        self.add(NOTO_EMOJI.into(), 0);
        self.win("seguisym.ttf", 0);
        self.win("seguiemj.ttf", 0);
        self.mac("Apple Symbols.ttf", 0);
        self.unix(&DEJAVU, "DejaVuSans.ttf", 0);
        self.noto_sans("Symbols2");
    }
}

const DEJAVU: [&str; 4] = ["truetype/dejavu", "dejavu-sans-fonts", "dejavu", "TTF"];

impl FontSource for SystemFonts {
    fn faces(&self, font: Font, c: char) -> Vec<FaceKey> {
        let (family, bold, italic) = font.style();
        let script = script(c);
        let mut v = Candidates { windows: &self.windows, out: Vec::new() };
        match script {
            Script::Han if self.japanese => {
                v.japanese(bold);
                v.chinese(bold);
            }
            Script::Han => {
                v.chinese(bold);
                v.japanese(bold);
            }
            Script::Hangul => v.korean(bold),
            _ => {}
        }
        v.twins(family, bold, italic);
        match script {
            Script::Hebrew => {
                v.mac("ArialHB.ttc", u32::from(bold));
                v.noto_sans("Hebrew");
            }
            Script::Arabic => {
                v.mac("GeezaPro.ttc", u32::from(bold));
                v.noto_sans("Arabic");
            }
            Script::Thai => {
                v.mac("Supplemental/Thonburi.ttc", u32::from(bold));
                v.win(if bold { "LeelaUIb.ttf" } else { "LeelawUI.ttf" }, 0);
                v.win(if bold { "tahomabd.ttf" } else { "tahoma.ttf" }, 0);
                v.noto_sans("Thai");
            }
            Script::Devanagari => {
                v.mac("Kohinoor.ttc", 0);
                v.noto_sans("Devanagari");
            }
            _ => {}
        }
        v.symbols();
        // Fonts with a little of everything: Indic scripts, Armenian, Georgian, check marks.
        v.win(if bold { "NirmalaB.ttf" } else { "Nirmala.ttf" }, 0);
        v.win("Nirmala.ttc", 0);
        if script != Script::Symbol || c < '\u{10000}' {
            v.mac("Supplemental/Arial Unicode.ttf", 0);
        }
        v.add(UBUNTU_LIGHT.into(), 0);
        v.out
    }

    fn read(&self, file: &str) -> Option<Cow<'static, [u8]>> {
        match file {
            NOTO_EMOJI => return Some(Cow::Borrowed(epaint_default_fonts::NOTO_EMOJI_REGULAR)),
            UBUNTU_LIGHT => return Some(Cow::Borrowed(epaint_default_fonts::UBUNTU_LIGHT)),
            _ => {}
        }
        if std::fs::metadata(file).ok()?.len() > MAX_FONT_FILE {
            return None;
        }
        std::fs::read(file).ok().map(Cow::Owned)
    }
}
