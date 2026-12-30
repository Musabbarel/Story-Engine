use super::Rect;
use crate::core::error::{self, EngineError};
use ab_glyph::{Font as _, FontRef, GlyphId, ScaleFont};
use std::collections::HashMap;

pub const DEFAULT_FONT: &[u8] = include_bytes!("DejaVuSans.ttf");

#[derive(Clone, Copy, Debug)]
pub enum Size {
    Small,
    Body,
    Subtitle,
    /// Subtitles for who needs them larger.
    SubtitleLarge,
    Large,
}
impl Size {
    pub fn px(self) -> f32 {
        [24., 32., 46., 60., 92.][self as usize]
    }
    pub fn line_height(self) -> f32 {
        (self.px() * 1.25).ceil()
    }
}
#[derive(Clone, Copy, Default)]
pub(super) struct Glyph {
    pub uv: Rect,
    pub offset: [f32; 2],
    pub advance: f32,
    pub id: u16,
}
pub struct Font<'a> {
    face: FontRef<'a>,
    glyphs: HashMap<char, [Glyph; 5]>,
    fallback: [Glyph; 5],
    pixels: Vec<u8>,
    pub(super) scale: f32,
    seen: Vec<u64>,
}
const WIDTH: usize = 4096;
impl<'a> Font<'a> {
    pub fn load(bytes: &'a [u8], height: u32, cyrillic: bool) -> Result<Self, EngineError> {
        let invalid = || {
            EngineError::new(
                error::UI_FONT,
                "UI atlas",
                format!("{} bytes, height {height}", bytes.len()),
                "1..=4320 px, atlas <=4096x8192",
            )
        };
        if !(1..=4320).contains(&height) {
            return Err(invalid());
        }
        let face = FontRef::try_from_slice(bytes).map_err(|_| invalid())?;
        let scale = height as f32 / 1080.;
        let mut pixels = vec![0; WIDTH * 32];
        // White sample and a hollow missing-glyph box, independent of font coverage.
        pixels[0] = 255;
        for y in 1..25 {
            for x in 2..18 {
                if !(4..16).contains(&x) || !(3..23).contains(&y) {
                    pixels[y * WIDTH + x] = 255;
                }
            }
        }
        let mut fallback = [Glyph::default(); 5];
        let mut glyphs = HashMap::new();
        let (mut x, mut y, mut row) = (1usize, 27usize, 0usize);
        for size in [Size::Small, Size::Body, Size::Subtitle, Size::SubtitleLarge, Size::Large] {
            let i = size as usize;
            let px = size.px();
            fallback[i] = Glyph { uv: Rect(2., 1., 16., 24.), offset: [0., px * 0.15], advance: px * 0.55, id: 0 };
            let font = face.as_scaled(px * scale);
            for c in (' '..='~')
                .chain('\u{a0}'..='\u{17f}')
                .chain('\u{2000}'..='\u{206f}')
                .chain('\u{2190}'..='\u{21ff}')
                .chain(('\u{400}'..='\u{4ff}').filter(|_| cyrillic))
            {
                let id = font.glyph_id(c);
                if id.0 == 0 {
                    continue;
                }
                let mut g = Glyph { id: id.0, advance: font.h_advance(id) / scale, ..Glyph::default() };
                if let Some(outline) = font.outline_glyph(id.with_scale(px * scale)) {
                    let b = outline.px_bounds();
                    let (w, h) = (b.width() as usize, b.height() as usize);
                    if w > WIDTH - 2 || h > 8190 {
                        return Err(invalid());
                    }
                    if x + w + 1 > WIDTH {
                        x = 1;
                        y += row + 2;
                        row = 0;
                    }
                    if y + h + 1 > 8192 {
                        return Err(invalid());
                    }
                    row = row.max(h);
                    pixels.resize(pixels.len().max((y + h + 1) * WIDTH), 0);
                    outline.draw(|dx, dy, a| {
                        pixels[(y + dy as usize) * WIDTH + x + dx as usize] = (a * 255.).round() as u8
                    });
                    g.uv = Rect(x as f32, y as f32, w as f32, h as f32);
                    g.offset = [b.min.x / scale, (font.ascent() + b.min.y) / scale];
                    x += w + 2;
                }
                glyphs.entry(c).or_insert([Glyph::default(); 5])[i] = g;
            }
        }
        if glyphs.is_empty() {
            return Err(invalid());
        }
        Ok(Self { face, glyphs, fallback, pixels, scale, seen: vec![0; 0x110000 / 64] })
    }
    pub fn atlas(&self) -> (&[u8], usize, usize) {
        (&self.pixels, WIDTH, self.pixels.len() / WIDTH)
    }
    pub fn contains(&self, c: char) -> bool {
        self.glyphs.contains_key(&c)
    }
    pub fn missing(&self) -> impl Iterator<Item = char> + '_ {
        self.seen.iter().enumerate().filter(|(_, bits)| **bits != 0).flat_map(|(word, &bits)| {
            (0..64)
                .filter_map(move |i| if bits & (1 << i) != 0 { char::from_u32((word * 64 + i) as u32) } else { None })
        })
    }
    pub(super) fn report(&mut self, c: char) {
        let n = c as usize;
        let word = &mut self.seen[n / 64];
        *word |= 1 << (n % 64);
    }
    pub(super) fn glyph(&self, c: char, size: Size) -> Glyph {
        self.glyphs.get(&c).unwrap_or(&self.fallback)[size as usize]
    }
    pub(super) fn kern(&self, prev: u16, g: Glyph, size: Size) -> f32 {
        if prev == 0 || g.id == 0 { 0. } else { self.face.as_scaled(size.px()).kern(GlyphId(prev), GlyphId(g.id)) }
    }
    pub fn width(&self, text: &str, size: Size) -> f32 {
        let mut prev = 0;
        text.chars()
            .map(|c| {
                let g = self.glyph(c, size);
                let k = self.kern(prev, g, size);
                prev = g.id;
                k + g.advance
            })
            .sum()
    }
    /// Pixel-width wrapping in virtual units. Always consumes at least one scalar.
    pub fn lines<'s>(&'s self, mut text: &'s str, size: Size, width: f32) -> impl Iterator<Item = &'s str> {
        std::iter::from_fn(move || {
            text = text.trim_start_matches(' ');
            if text.is_empty() {
                return None;
            }
            let (mut x, mut prev, mut space) = (0., 0, None);
            for (i, c) in text.char_indices() {
                if c == '\n' {
                    let line = &text[..i];
                    text = &text[i + 1..];
                    return Some(line.trim_end_matches(' '));
                }
                if c == ' ' {
                    space = Some(i)
                }
                let g = self.glyph(c, size);
                x += self.kern(prev, g, size) + g.advance;
                prev = g.id;
                if x > width && i > 0 {
                    let (line, rest) = text.split_at(space.unwrap_or(i));
                    text = rest;
                    return Some(line.trim_end_matches(' '));
                }
            }
            Some(std::mem::take(&mut text).trim_end_matches(' '))
        })
    }
}
