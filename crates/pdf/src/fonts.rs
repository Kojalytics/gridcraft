//! Embedded fonts, for the text the 14 standard fonts can't show.
//!
//! Text that fits WinAnsiEncoding never reaches this module. Any other text is split into runs: a
//! run stays in the standard font, or it is set in a face the caller's [`FontSource`] offers. Of
//! those faces only the glyphs in use are embedded, as Type 0 fonts with Identity-H encoding and a
//! ToUnicode map, so the text can be searched and copied.
//!
//! The first face a source offers for a standard font is its *twin*: the same design with the same
//! widths (Arial for Helvetica). A string that needs the twin for one letter is set in it as a
//! whole, so "Łukasz" is not drawn in two fonts.
//!
//! Arabic, Hebrew, Thai, Indic text, combining marks and emoji sequences are shaped, and lines with
//! right-to-left text are put into visual order. Everything else maps one character to one glyph.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;

use skrifa::instance::{LocationRef, Size};
use skrifa::raw::TableProvider;
use skrifa::string::StringId;
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use subsetter::GlyphRemapper;

use crate::{Font, n, win_ansi_byte};

/// One face of a font file. `file` is whatever name the [`FontSource`] reads it by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FaceKey {
    pub file: String,
    /// Face index inside a collection, else 0.
    pub index: u32,
}

/// Where the faces come from. The writer itself never touches the file system.
pub trait FontSource {
    /// The faces to try for `c` in text set in `font`, best first. For Latin letters the first
    /// one that can be read is the font's twin (see the module docs).
    fn faces(&self, font: Font, c: char) -> Vec<FaceKey>;
    /// The bytes of a font file, or `None` when there is no such file.
    fn read(&self, file: &str) -> Option<Cow<'static, [u8]>>;
}

/// The fonts of one document. Without a source only the standard fonts exist and characters they
/// lack print as `?`.
#[derive(Default)]
pub struct FontSet {
    source: Option<Box<dyn FontSource>>,
    state: RefCell<State>,
}

type FontData = Rc<Cow<'static, [u8]>>;

#[derive(Default)]
struct State {
    files: HashMap<String, Option<FontData>>,
    face_ids: HashMap<FaceKey, Option<usize>>,
    faces: Vec<Face>,
    /// The face and glyph that show a character next to a standard font.
    picks: HashMap<(Font, char), Option<(usize, u16)>>,
    subsets: Vec<Subset>,
}

struct Face {
    data: FontData,
    index: u32,
    upem: f32,
    advances: HashMap<u16, f32>,
    /// Shaping tables, parsed when the first text needs them.
    shaper: Option<harfrust::ShaperData>,
    subsets: Vec<usize>,
}

/// One embedded font: some glyphs of a face, each standing for one piece of text. A glyph that
/// stands for two different texts (Ω and the ohm sign) goes into two subsets of the same face, so
/// both copy correctly.
struct Subset {
    face: usize,
    glyphs: GlyphRemapper,
    /// By CID: the text a glyph stands for (empty: nothing) and its width in 1/1000 em.
    text: Vec<String>,
    widths: Vec<f32>,
}

/// Most subsets of one face. Past it, a glyph copies as the first text it stood for.
const MAX_SUBSETS: usize = 32;

/// A positioned glyph; lengths in 1/1000 em.
struct Glyph {
    id: u16,
    advance: f32,
    dx: f32,
    dy: f32,
    text: String,
}

enum Run {
    /// Stays in the standard font.
    Standard(String),
    Face(usize, Vec<Glyph>),
    /// No face has these characters: boxes from the twin.
    Missing(usize, String),
}

/// Which font shows a character.
#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Standard,
    Face(usize),
    Missing(usize),
}

/// A piece of a line, ready for a content stream, `x` points from the line's start.
pub(crate) struct Piece {
    pub x: f32,
    pub content: Content,
}

pub(crate) enum Content {
    Standard(String),
    /// Text-showing operators for embedded font `font`, and the text they stand for when the
    /// glyphs themselves can't say it.
    Embedded {
        font: usize,
        ops: String,
        actual_text: Option<String>,
    },
}

/// Characters that are never drawn: joiners, direction marks, variation selectors.
fn ignorable(c: char) -> bool {
    matches!(c as u32, 0x061C | 0x180B..=0x180F | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFE00..=0xFE0F | 0xFEFF | 0xE0000..=0xE0FFF)
}

/// Characters that belong to the one before them, and so to its face.
fn extends(c: char) -> bool {
    ignorable(c)
        || matches!(c as u32, 0x0300..=0x036F | 0x0483..=0x0489 | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0x302A..=0x302F | 0x3099 | 0x309A | 0xFE20..=0xFE2F | 0x1F3FB..=0x1F3FF)
}

/// Characters whose glyphs depend on their neighbours.
fn needs_shaping(c: char) -> bool {
    extends(c)
        || matches!(c as u32, 0x0590..=0x109F | 0x1100..=0x11FF | 0x1780..=0x18AF | 0x1900..=0x1CFF | 0xA800..=0xABFF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x11FFF | 0x1E800..=0x1EFFF | 0x1F1E6..=0x1F1FF)
}

fn right_to_left(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0x200F | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

/// Whether the font's own licence bits (`OS/2.fsType`) allow embedding a subset of it.
fn may_embed(font: &FontRef) -> bool {
    const RESTRICTED: u16 = 0x0002;
    const PREVIEW: u16 = 0x0004;
    const EDITABLE: u16 = 0x0008;
    const NO_SUBSETTING: u16 = 0x0100;
    const BITMAP_ONLY: u16 = 0x0200;
    let Ok(os2) = font.os2() else { return true };
    let bits = os2.fs_type();
    // The least restrictive bit counts when a font sets several.
    let restricted = bits & RESTRICTED != 0 && bits & (PREVIEW | EDITABLE) == 0;
    !restricted && bits & (NO_SUBSETTING | BITMAP_ONLY) == 0
}

impl Face {
    fn open(data: FontData, index: u32) -> Option<Face> {
        let font = FontRef::from_index(&data, index).ok()?;
        let upem = f32::from(font.head().ok()?.units_per_em());
        // An empty subset proves that the outlines are of a kind that can be embedded.
        if upem <= 0.0 || !may_embed(&font) || subsetter::subset(&data, index, &GlyphRemapper::new()).is_err() {
            return None;
        }
        Some(Face { data, index, upem, advances: HashMap::new(), shaper: None, subsets: Vec::new() })
    }

    fn font(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(&self.data, self.index).ok()
    }

    fn glyph(&self, c: char) -> Option<u16> {
        let id = self.font()?.charmap().map(c)?.to_u32();
        u16::try_from(id).ok().filter(|id| *id != 0)
    }

    /// Width of a glyph in 1/1000 em.
    fn advance(&mut self, id: u16) -> f32 {
        if let Some(w) = self.advances.get(&id) {
            return *w;
        }
        let units = self.font().and_then(|f| f.glyph_metrics(Size::unscaled(), LocationRef::default()).advance_width(GlyphId::from(id)));
        let w = units.unwrap_or(0.0) * 1000.0 / self.upem;
        self.advances.insert(id, w);
        w
    }

    /// Glyphs for text in one direction, in visual order.
    fn shape(&mut self, text: &str, rtl: bool) -> Vec<Glyph> {
        let data = self.data.clone();
        let Ok(font) = FontRef::from_index(&data, self.index) else { return Vec::new() };
        let shaper = self.shaper.get_or_insert_with(|| harfrust::ShaperData::new(&font));
        let mut buffer = harfrust::UnicodeBuffer::new();
        // One cluster per character, so that a letter and its mark copy as two characters.
        buffer.set_cluster_level(harfrust::BufferClusterLevel::MonotoneCharacters);
        buffer.push_str(text);
        buffer.guess_segment_properties();
        buffer.set_direction(if rtl { harfrust::Direction::RightToLeft } else { harfrust::Direction::LeftToRight });
        let shaped = shaper.shaper(&font).build().shape(buffer, harfrust::ShapeOptions::new());
        let infos = shaped.glyph_infos();
        let mut starts: Vec<usize> = infos.iter().map(|i| i.cluster as usize).collect();
        starts.sort_unstable();
        starts.dedup();
        let k = 1000.0 / self.upem;
        let mut last = None;
        let mut out = Vec::with_capacity(infos.len());
        for (info, pos) in infos.iter().zip(shaped.glyph_positions()) {
            // The first glyph of a cluster stands for all of its text.
            let start = info.cluster as usize;
            let end = starts.get(starts.partition_point(|s| *s <= start)).copied().unwrap_or(text.len());
            let stands_for = if last == Some(start) { "" } else { text.get(start..end).unwrap_or("") };
            last = Some(start);
            out.push(Glyph {
                id: u16::try_from(info.glyph_id).unwrap_or(0),
                advance: pos.x_advance as f32 * k,
                dx: pos.x_offset as f32 * k,
                dy: pos.y_offset as f32 * k,
                text: stands_for.to_string(),
            });
        }
        out
    }
}

impl State {
    fn face(&mut self, source: &dyn FontSource, key: &FaceKey) -> Option<usize> {
        if let Some(id) = self.face_ids.get(key) {
            return *id;
        }
        let data = match self.files.get(&key.file) {
            Some(d) => d.clone(),
            None => {
                let d = source.read(&key.file).map(Rc::new);
                self.files.insert(key.file.clone(), d.clone());
                d
            }
        };
        let id = data.and_then(|d| Face::open(d, key.index)).map(|f| {
            self.faces.push(f);
            self.faces.len() - 1
        });
        self.face_ids.insert(key.clone(), id);
        id
    }

    fn glyph(&self, face: usize, c: char) -> Option<u16> {
        self.faces.get(face)?.glyph(c)
    }

    /// The first face with a glyph for `c`.
    fn pick(&mut self, source: &dyn FontSource, font: Font, c: char) -> Option<(usize, u16)> {
        if let Some(p) = self.picks.get(&(font, c)) {
            return *p;
        }
        let picked = source.faces(font, c).iter().find_map(|key| {
            let face = self.face(source, key)?;
            Some((face, self.glyph(face, c)?))
        });
        self.picks.insert((font, c), picked);
        picked
    }

    fn twin(&mut self, source: &dyn FontSource, font: Font) -> Option<usize> {
        self.pick(source, font, 'A').map(|p| p.0)
    }

    /// The twin, when `text` holds a character that only the twin shows: then the letters around
    /// it are set in the twin too.
    fn twin_for(&mut self, source: &dyn FontSource, font: Font, text: &str) -> Option<usize> {
        let twin = self.twin(source, font)?;
        text.chars().any(|c| win_ansi_byte(c).is_none() && !ignorable(c) && self.pick(source, font, c).is_some_and(|p| p.0 == twin)).then_some(twin)
    }

    /// Which font shows `c`. `letters` is the face preferred for characters the standard font has
    /// too. `None`: `c` is not drawn at all.
    fn slot(&mut self, source: &dyn FontSource, font: Font, c: char, letters: Option<usize>, before: Option<Slot>) -> Option<Slot> {
        if win_ansi_byte(c).is_some() {
            return Some(match letters {
                Some(f) if self.glyph(f, c).is_some() => Slot::Face(f),
                _ => Slot::Standard,
            });
        }
        if let Some(Slot::Face(f)) = before
            && extends(c)
            && (ignorable(c) || self.glyph(f, c).is_some())
        {
            return before;
        }
        if ignorable(c) {
            return None;
        }
        Some(match (self.pick(source, font, c), self.twin(source, font)) {
            (Some((f, _)), _) => Slot::Face(f),
            (None, Some(twin)) if !c.is_control() => Slot::Missing(twin),
            _ => Slot::Standard,
        })
    }

    /// Splits text of one direction into runs, in visual order.
    fn runs(&mut self, source: &dyn FontSource, font: Font, text: &str, twin: Option<usize>, rtl: bool, out: &mut Vec<Run>) {
        // Right-to-left text keeps its spaces and brackets, which the shaper mirrors.
        let letters = if rtl { text.chars().filter(|c| right_to_left(*c)).find_map(|c| self.pick(source, font, c)).map(|p| p.0) } else { twin };
        let mut parts: Vec<(Slot, String)> = Vec::new();
        for c in text.chars() {
            let Some(slot) = self.slot(source, font, c, letters, parts.last().map(|p| p.0)) else { continue };
            match parts.last_mut() {
                Some((s, t)) if *s == slot => t.push(c),
                _ => parts.push((slot, c.to_string())),
            }
        }
        if rtl {
            parts.reverse();
        }
        for (slot, t) in parts {
            out.push(match slot {
                Slot::Standard => Run::Standard(t),
                Slot::Missing(f) => Run::Missing(f, t),
                Slot::Face(f) => Run::Face(f, self.glyphs(f, &t, rtl)),
            });
        }
    }

    fn glyphs(&mut self, face: usize, text: &str, rtl: bool) -> Vec<Glyph> {
        let Some(face) = self.faces.get_mut(face) else { return Vec::new() };
        if rtl || text.chars().any(needs_shaping) {
            return face.shape(text, rtl);
        }
        text.chars()
            .map(|c| {
                let id = face.glyph(c).unwrap_or(0);
                Glyph { id, advance: face.advance(id), dx: 0.0, dy: 0.0, text: c.to_string() }
            })
            .collect()
    }

    fn line(&mut self, source: &dyn FontSource, font: Font, text: &str) -> Vec<Run> {
        let twin = self.twin_for(source, font, text);
        let mut out = Vec::new();
        if !text.chars().any(right_to_left) {
            self.runs(source, font, text, twin, false, &mut out);
            return out;
        }
        let bidi = unicode_bidi::BidiInfo::new(text, None);
        for para in &bidi.paragraphs {
            let (levels, runs) = bidi.visual_runs(para, para.range.clone());
            for run in runs {
                let rtl = levels.get(run.start).is_some_and(|l| l.is_rtl());
                self.runs(source, font, text.get(run).unwrap_or(""), twin, rtl, &mut out);
            }
        }
        out
    }

    /// Width of a run in 1/1000 em.
    fn width(&mut self, font: Font, run: &Run) -> f32 {
        match run {
            Run::Standard(t) => t.chars().map(|c| f32::from(font.char_width(c))).sum(),
            Run::Face(_, glyphs) => glyphs.iter().map(|g| g.advance).sum(),
            Run::Missing(f, t) => self.faces.get_mut(*f).map_or(0.0, |f| f.advance(0)) * t.chars().count() as f32,
        }
    }

    /// The embedded font and CID that show glyph `id` of `face` standing for `text`.
    fn cid(&mut self, face: usize, id: u16, text: &str) -> Option<(usize, u16)> {
        let f = self.faces.get_mut(face)?;
        let mut first = None;
        for s in &f.subsets {
            let subset = self.subsets.get_mut(*s)?;
            match subset.glyphs.get(id) {
                Some(cid) if subset.text.get(usize::from(cid)).is_some_and(|t| t == text) => return Some((*s, cid)),
                Some(cid) => first = first.or(Some((*s, cid))),
                None => return Some((*s, subset.add(id, text, f.advance(id)))),
            }
        }
        if f.subsets.len() >= MAX_SUBSETS {
            return first;
        }
        let mut subset = Subset { face, glyphs: GlyphRemapper::new(), text: vec![String::new()], widths: vec![f.advance(0)] };
        let cid = if id == 0 { 0 } else { subset.add(id, text, f.advance(id)) };
        self.subsets.push(subset);
        f.subsets.push(self.subsets.len() - 1);
        Some((self.subsets.len() - 1, cid))
    }

    /// Operators showing `glyphs` from `x` (1/1000 em), one piece per embedded font.
    fn show(&mut self, face: usize, glyphs: &[Glyph], mut x: f32, size: f32, out: &mut Vec<Piece>) {
        let mut open: Option<Shown> = None;
        for g in glyphs {
            let Some((font, cid)) = self.cid(face, g.id, &g.text) else { continue };
            let width = self.subsets.get(font).and_then(|s| s.widths.get(usize::from(cid))).copied().unwrap_or(0.0);
            if open.as_ref().is_some_and(|o| o.font != font) {
                out.extend(open.take().map(|o| o.finish(size)));
            }
            open.get_or_insert_with(|| Shown { font, start: x, pen: x, rise: 0.0, ops: String::new(), array: String::new(), hex: String::new() })
                .glyph(cid, width, x + g.dx, g.dy, size);
            x += g.advance;
        }
        out.extend(open.map(|o| o.finish(size)));
    }
}

/// The text-showing operators of one piece while it is written.
struct Shown {
    font: usize,
    start: f32,
    pen: f32,
    rise: f32,
    ops: String,
    array: String,
    hex: String,
}

impl Shown {
    fn glyph(&mut self, cid: u16, width: f32, x: f32, rise: f32, size: f32) {
        if (rise - self.rise).abs() > 0.5 {
            self.end_array();
            self.rise = rise;
            let _ = write!(self.ops, "{} Ts ", n(rise * size / 1000.0));
        }
        let gap = self.pen - x;
        if gap.abs() > 0.5 {
            self.end_hex();
            let _ = write!(self.array, "{} ", n(gap));
            self.pen = x;
        }
        let _ = write!(self.hex, "{cid:04X}");
        self.pen += width;
    }

    fn end_hex(&mut self) {
        if !self.hex.is_empty() {
            let _ = write!(self.array, "<{}> ", self.hex);
            self.hex.clear();
        }
    }

    fn end_array(&mut self) {
        self.end_hex();
        if !self.array.is_empty() {
            let _ = write!(self.ops, "[{}] TJ ", self.array.trim_end());
            self.array.clear();
        }
    }

    fn finish(mut self, size: f32) -> Piece {
        self.end_array();
        if self.rise != 0.0 {
            self.ops.push_str("0 Ts");
        }
        Piece {
            x: self.start * size / 1000.0,
            content: Content::Embedded { font: self.font, ops: self.ops.trim_end().to_string(), actual_text: None },
        }
    }
}

impl Subset {
    fn add(&mut self, id: u16, text: &str, width: f32) -> u16 {
        let cid = self.glyphs.remap(id);
        self.text.push(text.to_string());
        self.widths.push(width);
        cid
    }

    /// A name no other font in the document has: the `ABCDEF+` tag of a subset.
    fn tag(&self, nth: usize) -> String {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ nth as u64;
        for id in self.glyphs.remapped_gids() {
            h = (h ^ u64::from(id)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        (0..6u32).map(|i| char::from(b'A' + ((h >> (i * 8)) % 26) as u8)).collect()
    }

    fn to_unicode(&self) -> String {
        let mut s = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let mapped: Vec<(usize, &String)> = self.text.iter().enumerate().filter(|(_, t)| !t.is_empty()).collect();
        for block in mapped.chunks(100) {
            let _ = writeln!(s, "{} beginbfchar", block.len());
            for (cid, text) in block {
                let _ = writeln!(s, "<{cid:04X}> <{}>", utf16_hex(text));
            }
            s.push_str("endbfchar\n");
        }
        s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        s
    }
}

/// UTF-16BE as hex digits.
pub(crate) fn utf16_hex(text: &str) -> String {
    let mut s = String::with_capacity(text.len() * 4);
    for unit in text.encode_utf16() {
        let _ = write!(s, "{unit:04X}");
    }
    s
}

fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut o = format!("<< {dict}/Length {} >>\nstream\n", data.len()).into_bytes();
    o.extend_from_slice(data);
    o.extend_from_slice(b"\nendstream");
    o
}

/// PDF objects per embedded font: Type 0 font, CID font, descriptor, font file, ToUnicode map.
pub(crate) const OBJECTS_PER_FONT: u32 = 5;

impl FontSet {
    pub fn new(source: Box<dyn FontSource>) -> FontSet {
        FontSet { source: Some(source), state: RefCell::default() }
    }

    /// Width of `text` in points when set in `font` at `size` points, with the glyphs that will
    /// be drawn.
    pub fn text_width(&self, font: Font, size: f32, text: &str) -> f32 {
        let Some(source) = self.source_for(text) else { return crate::text_width(font, size, text) };
        let state = &mut *self.state.borrow_mut();
        let units: f32 = if text.chars().any(needs_shaping) {
            state.line(source, font, text).iter().map(|r| state.width(font, r)).sum()
        } else {
            // The same widths without building the runs: wrapping measures long text many times.
            let twin = state.twin_for(source, font, text);
            text.chars()
                .map(|c| match state.slot(source, font, c, twin, None) {
                    Some(Slot::Standard) => f32::from(font.char_width(c)),
                    Some(Slot::Face(f)) => {
                        let id = state.glyph(f, c).unwrap_or(0);
                        state.faces.get_mut(f).map_or(0.0, |f| f.advance(id))
                    }
                    Some(Slot::Missing(f)) => state.faces.get_mut(f).map_or(0.0, |f| f.advance(0)),
                    None => 0.0,
                })
                .sum()
        };
        units * size / 1000.0
    }

    /// The source, when `text` needs it.
    fn source_for(&self, text: &str) -> Option<&dyn FontSource> {
        self.source.as_deref().filter(|_| text.chars().any(|c| win_ansi_byte(c).is_none()))
    }

    /// `text` as pieces to draw, or `None` when the standard font shows all of it.
    pub(crate) fn pieces(&self, font: Font, size: f32, text: &str) -> Option<Vec<Piece>> {
        let source = self.source_for(text)?;
        let state = &mut *self.state.borrow_mut();
        let mut out = Vec::new();
        let mut x = 0.0;
        for run in state.line(source, font, text) {
            let width = state.width(font, &run);
            match run {
                Run::Standard(t) => out.push(Piece { x: x * size / 1000.0, content: Content::Standard(t) }),
                Run::Face(face, glyphs) => state.show(face, &glyphs, x, size, &mut out),
                Run::Missing(face, t) => {
                    if let Some((embedded, _)) = state.cid(face, 0, "") {
                        let ops = format!("<{}> Tj", "0000".repeat(t.chars().count()));
                        out.push(Piece { x: x * size / 1000.0, content: Content::Embedded { font: embedded, ops, actual_text: Some(t) } });
                    }
                }
            }
            x += width;
        }
        Some(out)
    }

    /// Number of embedded fonts in use.
    pub(crate) fn embedded(&self) -> usize {
        self.state.borrow().subsets.len()
    }

    /// The PDF objects of embedded font `i`, numbered from `id`; `id` itself is the font.
    pub(crate) fn objects(&self, i: usize, id: u32) -> Vec<(u32, Vec<u8>)> {
        let state = self.state.borrow();
        let Some(subset) = state.subsets.get(i) else { return Vec::new() };
        let Some(face) = state.faces.get(subset.face) else { return Vec::new() };
        let Some(font) = face.font() else { return Vec::new() };
        let k = 1000.0 / face.upem;
        let metrics = font.metrics(Size::unscaled(), LocationRef::default());
        let postscript: String = font
            .localized_strings(StringId::POSTSCRIPT_NAME)
            .english_or_first()
            .map(|s| s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(60).collect())
            .unwrap_or_default();
        let name = format!("{}+{}", subset.tag(i), if postscript.is_empty() { "Font" } else { &postscript });
        let bytes = subsetter::subset(&face.data, face.index, &subset.glyphs).unwrap_or_default();
        // CFF outlines are embedded as the bare table, TrueType ones as a font file.
        let cff = FontRef::new(&bytes).ok().and_then(|f| f.table_data(Tag::new(b"CFF "))).map(|d| d.as_bytes().to_vec());
        let (kind, map, key, file) = match cff {
            Some(cff) => ("CIDFontType0", "", "FontFile3", stream("/Subtype /CIDFontType0C ", &cff)),
            None => ("CIDFontType2", " /CIDToGIDMap /Identity", "FontFile2", stream(&format!("/Length1 {} ", bytes.len()), &bytes)),
        };
        let bounds = metrics.bounds.unwrap_or_default();
        let italic = metrics.italic_angle;
        let widths: Vec<String> = subset.widths.iter().map(|w| n(*w)).collect();
        let [cid_font, descriptor, font_file, to_unicode] = [id + 1, id + 2, id + 3, id + 4];
        vec![
            (
                id,
                format!("<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{cid_font} 0 R] /ToUnicode {to_unicode} 0 R >>")
                    .into_bytes(),
            ),
            (
                cid_font,
                format!(
                    "<< /Type /Font /Subtype /{kind} /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {descriptor} 0 R /DW 1000 /W [0 [{}]]{map} >>",
                    widths.join(" ")
                )
                .into_bytes(),
            ),
            (
                descriptor,
                format!(
                    "<< /Type /FontDescriptor /FontName /{name} /Flags {} /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV 80 /{key} {font_file} 0 R >>",
                    if italic == 0.0 { 4 } else { 4 | 64 },
                    n(bounds.x_min * k),
                    n(bounds.y_min * k),
                    n(bounds.x_max * k),
                    n(bounds.y_max * k),
                    n(italic),
                    n(metrics.ascent * k),
                    n(metrics.descent * k),
                    n(metrics.cap_height.unwrap_or(metrics.ascent) * k)
                )
                .into_bytes(),
            ),
            (font_file, file),
            (to_unicode, stream("", subset.to_unicode().as_bytes())),
        ]
    }
}

#[cfg(test)]
mod tests;
