//! Native-resolution, immediate UI. See docs/ai/ui.md for the upload contract.
mod font;
mod raster;
pub use raster::Image;
mod widgets;
use crate::core::error::{self, EngineError};
pub use font::{DEFAULT_FONT, Font, Size};
pub use widgets::*;

pub type Color = [u8; 4];
pub const WHITE: Color = [255; 4];
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Rect(pub f32, pub f32, pub f32, pub f32);
impl Rect {
    fn intersect(self, b: Self) -> Self {
        let x = self.0.max(b.0);
        let y = self.1.max(b.1);
        Self(x, y, (self.0 + self.2).min(b.0 + b.2) - x, (self.1 + self.3).min(b.1 + b.3) - y)
    }
    fn scaled(self, s: f32) -> Self {
        Self(self.0 * s, self.1 * s, self.2 * s, self.3 * s)
    }
}
#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
    Right,
}
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct Vertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: Color,
    /// Unclipped center, half extents and corner radius, in physical pixels.
    pub shape: [f32; 5],
}
#[derive(Debug, PartialEq)]
pub struct Batch {
    pub texture: u32,
    pub first: u32,
    pub count: u32,
}

pub struct Ui<'a> {
    pub font: Font<'a>,
    /// How [`Ui::subtitle`] draws, from the player's settings.
    pub subtitle_size: Size,
    /// Without it the text has a shadow instead.
    pub subtitle_background: bool,
    extent: [u32; 2],
    clip: Rect,
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    batches: Vec<Batch>,
    full: bool,
}
impl<'a> Ui<'a> {
    pub fn new(font: Font<'a>, width: u32, quads: usize) -> Self {
        let height = (font.scale * 1080.).round() as u32;
        let clip = Rect(0., 0., width as f32 / font.scale, 1080.);
        Self {
            font,
            subtitle_size: Size::Subtitle,
            subtitle_background: true,
            extent: [width, height],
            clip,
            vertices: Vec::with_capacity(4 * quads),
            indices: Vec::with_capacity(6 * quads),
            batches: Vec::with_capacity(quads),
            full: false,
        }
    }
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.batches.clear();
        self.full = false;
        self.clip = self.screen();
    }
    pub fn screen(&self) -> Rect {
        Rect(0., 0., self.extent[0] as f32 / self.font.scale, 1080.)
    }
    pub fn safe(&self) -> Rect {
        let w = self.screen().2;
        Rect(w * 0.05, 54., w * 0.9, 972.)
    }
    pub fn set_clip(&mut self, rect: Rect) -> Rect {
        let old = self.clip;
        self.clip = self.screen().intersect(rect);
        old
    }
    pub fn vertices(&self) -> &[Vertex] {
        &self.vertices
    }
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }
    pub fn batches(&self) -> &[Batch] {
        &self.batches
    }
    pub fn check(&self) -> Result<(), EngineError> {
        if self.full {
            return Err(EngineError::new(
                error::UI_FULL,
                "UI",
                "overflow",
                format!("{} quads", self.vertices.capacity() / 4),
            ));
        }
        Ok(())
    }
    fn quad(&mut self, r: Rect, uv: Rect, color: Color, radius: f32, texture: u32) {
        let c = self.clip.intersect(r);
        if !(c.2 > 0. && c.3 > 0. && r.2 > 0. && r.3 > 0.) {
            return;
        }
        if self.vertices.len() + 4 > self.vertices.capacity() {
            self.full = true;
            return;
        }
        let s = self.font.scale;
        let Rect(x, y, w, h) = r.scaled(s);
        let shape = [x + w / 2., y + h / 2., w / 2., h / 2., radius.max(0.).min(r.2.min(r.3) / 2.) * s];
        let n = self.vertices.len() as u32;
        for (x, y) in [(c.0, c.1), (c.0 + c.2, c.1), (c.0 + c.2, c.1 + c.3), (c.0, c.1 + c.3)] {
            self.vertices.push(Vertex {
                pos: [x * s, y * s],
                uv: [uv.0 + uv.2 * ((x - r.0) / r.2), uv.1 + uv.3 * ((y - r.1) / r.3)],
                color,
                shape,
            });
        }
        if let Some(last) = self.batches.last_mut().filter(|b| b.texture == texture) {
            last.count += 6
        } else {
            self.batches.push(Batch { texture, first: self.indices.len() as u32, count: 6 })
        }
        self.indices.extend_from_slice(&[n, n + 1, n + 2, n, n + 2, n + 3]);
    }
    pub fn rect(&mut self, r: Rect, radius: f32, color: Color) {
        let (_, w, h) = self.font.atlas();
        self.quad(r, Rect(0.5 / w as f32, 0.5 / h as f32, 0., 0.), color, radius, 0)
    }
    /// Entire texture, uniform border in virtual units and UV fraction respectively.
    pub fn nine_slice(&mut self, texture: u32, r: Rect, border: f32, inset: f32, color: Color) {
        let b = border.max(0.).min(r.2.min(r.3) * 0.5);
        let t = inset.clamp(0., 0.5);
        let xs = [r.0, r.0 + b, r.0 + r.2 - b, r.0 + r.2];
        let ys = [r.1, r.1 + b, r.1 + r.3 - b, r.1 + r.3];
        let uv = [0., t, 1. - t, 1.];
        for j in 0..3 {
            for i in 0..3 {
                self.quad(
                    Rect(xs[i], ys[j], xs[i + 1] - xs[i], ys[j + 1] - ys[j]),
                    Rect(uv[i], uv[j], uv[i + 1] - uv[i], uv[j + 1] - uv[j]),
                    color,
                    0.,
                    texture,
                )
            }
        }
    }
    /// One line. Compress horizontally only when needed to keep the full line visible.
    pub fn text(&mut self, r: Rect, text: &str, size: Size, align: Align, color: Color) {
        let width = self.font.width(text, size);
        if width <= 0. || r.2 <= 0. {
            return;
        }
        let fit = (r.2 / width).min(1.);
        let mut x = r.0
            + (r.2 - width * fit)
                * match align {
                    Align::Left => 0.,
                    Align::Center => 0.5,
                    Align::Right => 1.,
                };
        let s = self.font.scale;
        let y = r.1 + (r.3 - size.px()) / 2.;
        let (_, aw, ah) = self.font.atlas();
        let mut prev = 0;
        let old = self.set_clip(self.clip.intersect(r));
        for c in text.chars() {
            let g = self.font.glyph(c, size);
            x += self.font.kern(prev, g, size) * fit;
            let Rect(u, v, w, h) = g.uv;
            let (gw, gh) = if g.id == 0 {
                self.font.report(c);
                (size.px() * 0.46, size.px() * 0.7)
            } else {
                (w / s, h / s)
            };
            let snap = |v: f32| (v * s).round() / s;
            self.quad(
                Rect(snap(x + g.offset[0] * fit), snap(y + g.offset[1]), gw * fit, gh),
                Rect(u / aw as f32, v / ah as f32, w / aw as f32, h / ah as f32),
                color,
                0.,
                0,
            );
            x += g.advance * fit;
            prev = g.id;
        }
        self.clip = old;
    }
}

#[cfg(test)]
mod tests;
