//! Offline reference for the GPU pass. Outputs straight-alpha sRGB bytes.
use super::*;
use std::{fs::File, path::Path};

#[derive(Clone, Copy)]
pub struct Image<'a> {
    pub rgba: &'a [u8],
    pub width: usize,
    pub height: usize,
}

impl Ui<'_> {
    pub fn raster(&self, bg: Color, images: &[Image<'_>]) -> Vec<u8> {
        let [width, height] = self.extent;
        let mut out = bg.repeat(width as usize * height as usize);
        let (atlas, aw, ah) = self.font.atlas();
        for batch in &self.batches {
            let image = batch.texture.checked_sub(1).and_then(|i| images.get(i as usize)).filter(|im| {
                im.width > 0
                    && im.height > 0
                    && im.width.checked_mul(im.height).and_then(|n| n.checked_mul(4)) == Some(im.rgba.len())
            });
            let start = batch.first as usize / 6 * 4;
            for q in self.vertices[start..][..batch.count as usize / 6 * 4].as_chunks::<4>().0 {
                let (a, b) = (q[0], q[2]);
                let [cx, cy, hx, hy, r] = a.shape;
                let edge = |f: f32| (f - 0.5).ceil() as u32;
                for y in edge(a.pos[1])..edge(b.pos[1]).min(height) {
                    for x in edge(a.pos[0])..edge(b.pos[0]).min(width) {
                        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                        let sample = |i: usize, p: f32, n: usize| {
                            let t = (p - a.pos[i]) / (b.pos[i] - a.pos[i]);
                            (((a.uv[i] + t * (b.uv[i] - a.uv[i])) * n as f32) as usize).min(n.saturating_sub(1))
                        };
                        let texel = if batch.texture == 0 {
                            [255, 255, 255, atlas[sample(1, py, ah) * aw + sample(0, px, aw)]]
                        } else if let Some(im) = image {
                            let i = 4 * (sample(1, py, im.height) * im.width + sample(0, px, im.width));
                            im.rgba[i..i + 4].try_into().unwrap()
                        } else {
                            [255, 0, 255, 255]
                        };
                        let coverage = if r > 0. {
                            let dx = (px - cx).abs() - hx + r;
                            let dy = (py - cy).abs() - hy + r;
                            (r + 0.5 - dx.max(0.).hypot(dy.max(0.)) - dx.max(dy).min(0.)).clamp(0., 1.)
                        } else {
                            1.
                        };
                        let dst = &mut out[(y as usize * width as usize + x as usize) * 4..][..4];
                        let alpha = coverage * a.color[3] as f32 * texel[3] as f32 / 65025.;
                        let remain = (1. - alpha) * dst[3] as f32 / 255.;
                        let sum = alpha + remain;
                        if alpha > 0. {
                            for i in 0..3 {
                                let src = a.color[i] as f32 * texel[i] as f32 / 255.;
                                dst[i] = ((src * alpha + dst[i] as f32 * remain) / sum).round() as u8;
                            }
                            dst[3] = (sum * 255.).round() as u8;
                        }
                    }
                }
            }
        }
        out
    }
    pub fn save_png(&self, path: impl AsRef<Path>, bg: Color, images: &[Image<'_>]) -> Result<(), AngineError> {
        self.check()?;
        let path = path.as_ref();
        let write = || -> Result<(), png::EncodingError> {
            let mut enc = png::Encoder::new(File::create(path)?, self.extent[0], self.extent[1]);
            enc.set_color(png::ColorType::Rgba);
            let mut writer = enc.write_header()?;
            writer.write_image_data(&self.raster(bg, images))?;
            writer.finish()
        };
        write().map_err(|e| AngineError::new(error::UI_PNG, path.display().to_string(), e.to_string(), "writable PNG"))
    }
}
