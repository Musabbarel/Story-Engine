//! PNG/JPEG decoding, mipmaps in linear light, BC1/BC3/BC5 encoding and decoding.

use std::io::Cursor;

use story_engine::core::error;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::Report;
use crate::package::{MaterialRec, NONE, Package, TextureRec};
use crate::source::Model;
use crate::{checks, profile::Profile};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Color,
    Normal,
    Emissive,
}

/// Top-left first RGBA8.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Size from the header only, so an oversized image is refused before it is decoded.
pub fn dimensions(data: &[u8]) -> Result<(u32, u32), String> {
    if data.starts_with(b"\x89PNG") {
        let r = png::Decoder::new(Cursor::new(data)).read_info().map_err(|e| e.to_string())?;
        Ok((r.info().width, r.info().height))
    } else if data.starts_with(&[0xFF, 0xD8]) {
        let mut d = JpegDecoder::new(ZCursor::new(data));
        d.decode_headers().map_err(|e| format!("{e:?}"))?;
        let (w, h) = d.dimensions().ok_or("no size")?;
        Ok((w as u32, h as u32))
    } else {
        Err("not PNG or JPEG".into())
    }
}

/// Call after `dimensions` accepted the size.
pub fn decode(data: &[u8]) -> Result<Pixels, String> {
    let (width, height) = dimensions(data)?;
    let rgba = if data.starts_with(b"\x89PNG") {
        let mut d = png::Decoder::new(Cursor::new(data));
        d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = d.read_info().map_err(|e| e.to_string())?;
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
        let pixels = buf[..info.buffer_size()].chunks_exact(info.color_type.samples());
        match info.color_type {
            png::ColorType::Rgba => pixels.flat_map(|p| [p[0], p[1], p[2], p[3]]).collect(),
            png::ColorType::Rgb => pixels.flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
            png::ColorType::Grayscale => pixels.flat_map(|p| [p[0], p[0], p[0], 255]).collect(),
            png::ColorType::GrayscaleAlpha => pixels.flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
            png::ColorType::Indexed => return Err("palette was not expanded".into()),
        }
    } else {
        let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
        JpegDecoder::new_with_options(ZCursor::new(data), options).decode().map_err(|e| format!("{e:?}"))?
    };
    let rgba: Vec<u8> = rgba;
    if rgba.len() == width as usize * height as usize * 4 {
        Ok(Pixels { width, height, rgba })
    } else {
        Err("decoded size differs from the header".into())
    }
}

fn to_linear(v: u8) -> f32 {
    let c = f32::from(v) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb(c: f32) -> u8 {
    let v = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Box filter to half size. Colour is averaged in linear light, normals are renormalised.
fn halve(p: &Pixels, role: Role) -> Pixels {
    let (width, height) = ((p.width / 2).max(1), (p.height / 2).max(1));
    let lut: [f32; 256] = std::array::from_fn(|i| to_linear(i as u8));
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0.0f32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let sx = (x * 2 + dx).min(p.width - 1);
                let sy = (y * 2 + dy).min(p.height - 1);
                let at = ((sy * p.width + sx) * 4) as usize;
                for (k, s) in sum.iter_mut().enumerate() {
                    let v = p.rgba[at + k];
                    *s += match role {
                        Role::Normal => f32::from(v) / 127.5 - 1.0,
                        _ if k < 3 => lut[usize::from(v)],
                        _ => f32::from(v),
                    } * 0.25;
                }
            }
            if role == Role::Normal {
                let len = sum[..3].iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
                rgba.extend([0, 1, 2].map(|k| ((sum[k] / len + 1.0) * 127.5).round() as u8));
                rgba.push(255);
            } else {
                rgba.extend([to_srgb(sum[0]), to_srgb(sum[1]), to_srgb(sum[2]), sum[3].round() as u8]);
            }
        }
    }
    Pixels { width, height, rgba }
}

/// Share of texels that pass the alpha test.
pub fn coverage(rgba: &[u8], cutoff: f32, scale: f32) -> f32 {
    let pass =
        rgba.as_chunks::<4>().0.iter().filter(|p| (f32::from(p[3]) * scale).min(255.0) >= cutoff * 255.0).count();
    pass as f32 / (rgba.len() / 4).max(1) as f32
}

/// All mip levels. With `cutoff` > 0 the alpha of each level is scaled so the same share of
/// texels passes the test as in the source, or cut-out leaves thin out in the distance.
pub fn mips(top: Pixels, role: Role, cutoff: f32) -> Vec<Pixels> {
    let target = coverage(&top.rgba, cutoff, 1.0);
    let mut plain = vec![top];
    while let Some(p) = plain.last().filter(|p| p.width > 1 || p.height > 1) {
        let next = halve(p, role);
        plain.push(next);
    }
    if cutoff > 0.0 {
        for level in plain.iter_mut().skip(1) {
            let (mut lo, mut hi) = (0.0f32, 8.0f32);
            for _ in 0..16 {
                let mid = (lo + hi) * 0.5;
                if coverage(&level.rgba, cutoff, mid) < target { lo = mid } else { hi = mid }
            }
            for px in level.rgba.as_chunks_mut::<4>().0 {
                px[3] = (f32::from(px[3]) * hi).round().min(255.0) as u8;
            }
        }
    }
    plain
}

fn to565(c: [f32; 3]) -> u16 {
    let q = |v: f32, max: f32| (v.clamp(0.0, 255.0) / 255.0 * max).round() as u16;
    q(c[0], 31.0) << 11 | q(c[1], 63.0) << 5 | q(c[2], 31.0)
}

fn from565(c: u16) -> [u8; 3] {
    let (r, g, b) = ((c >> 11) as u8 & 31, (c >> 5) as u8 & 63, c as u8 & 31);
    [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2]
}

fn palette(c0: u16, c1: u16, four: bool) -> [[u8; 3]; 4] {
    let (a, b) = (from565(c0), from565(c1));
    let mix = |wa: u32, wb: u32, div: u32| {
        std::array::from_fn(|k| ((u32::from(a[k]) * wa + u32::from(b[k]) * wb) / div) as u8)
    };
    if four { [a, b, mix(2, 1, 3), mix(1, 2, 3)] } else { [a, b, mix(1, 1, 2), [0; 3]] }
}

/// Endpoints and indices for one colour block, with the squared error.
fn fit(px: &[[f32; 3]; 16], a: [f32; 3], b: [f32; 3]) -> (u16, u16, u32, f32) {
    let (mut c0, mut c1) = (to565(a), to565(b));
    if c0 < c1 {
        std::mem::swap(&mut c0, &mut c1);
    }
    let pal = palette(c0, c1, true);
    // c0 == c1 selects the three colour mode, where only index 0 is safe.
    let n = if c0 == c1 { 1 } else { 4 };
    let (mut bits, mut total) = (0u32, 0.0);
    for (i, p) in px.iter().enumerate() {
        let error = |c: &[u8; 3]| (0..3).map(|k| (p[k] - f32::from(c[k])).powi(2)).sum::<f32>();
        let best = (0..n).min_by(|&x, &y| error(&pal[x]).total_cmp(&error(&pal[y]))).unwrap_or(0);
        bits |= (best as u32) << (i * 2);
        total += error(&pal[best]);
    }
    (c0, c1, bits, total)
}

fn encode_color(block: &[[u8; 4]; 16]) -> [u8; 8] {
    let px: [[f32; 3]; 16] = std::array::from_fn(|i| std::array::from_fn(|k| f32::from(block[i][k])));
    let mean: [f32; 3] = std::array::from_fn(|k| px.iter().map(|p| p[k]).sum::<f32>() / 16.0);
    // Principal axis of the colours by power iteration.
    let mut cov = [[0.0f32; 3]; 3];
    for p in &px {
        for r in 0..3 {
            for c in 0..3 {
                cov[r][c] += (p[r] - mean[r]) * (p[c] - mean[c]);
            }
        }
    }
    let widest = (0..3).max_by(|&a, &b| cov[a][a].total_cmp(&cov[b][b])).unwrap_or(0);
    let mut axis = cov[widest];
    for _ in 0..8 {
        let next: [f32; 3] = std::array::from_fn(|r| (0..3).map(|c| cov[r][c] * axis[c]).sum());
        let len = next.iter().map(|v| v * v).sum::<f32>().sqrt();
        if len < 1e-6 {
            break;
        }
        axis = next.map(|v| v / len);
    }
    let len2 = axis.iter().map(|v| v * v).sum::<f32>().max(1e-6);
    let along = |p: &[f32; 3]| (0..3).map(|k| (p[k] - mean[k]) * axis[k]).sum::<f32>() / len2;
    let (lo, hi) = px.iter().map(along).fold((f32::MAX, f32::MIN), |(a, b), t| (a.min(t), b.max(t)));
    let at = |t: f32| std::array::from_fn(|k| mean[k] + axis[k] * t);
    let mut best = fit(&px, at(hi), at(lo));
    // Least squares: the best endpoints for the chosen indices.
    for _ in 0..2 {
        let (mut aa, mut bb, mut ab, mut ax, mut bx) = (0.0f32, 0.0, 0.0, [0.0f32; 3], [0.0f32; 3]);
        for (i, p) in px.iter().enumerate() {
            let a = [1.0, 0.0, 2.0 / 3.0, 1.0 / 3.0][(best.2 >> (i * 2) & 3) as usize];
            let b = 1.0 - a;
            (aa, bb, ab) = (aa + a * a, bb + b * b, ab + a * b);
            for k in 0..3 {
                ax[k] += a * p[k];
                bx[k] += b * p[k];
            }
        }
        let det = aa * bb - ab * ab;
        if det.abs() < 1e-6 {
            break;
        }
        let a = std::array::from_fn(|k| (ax[k] * bb - bx[k] * ab) / det);
        let b = std::array::from_fn(|k| (bx[k] * aa - ax[k] * ab) / det);
        let refined = fit(&px, a, b);
        if refined.3 >= best.3 {
            break;
        }
        best = refined;
    }
    let mut out = [0; 8];
    out[..2].copy_from_slice(&best.0.to_le_bytes());
    out[2..4].copy_from_slice(&best.1.to_le_bytes());
    out[4..].copy_from_slice(&best.2.to_le_bytes());
    out
}

fn ramp(a0: u8, a1: u8) -> [u8; 8] {
    let (a, b) = (u32::from(a0), u32::from(a1));
    std::array::from_fn(|i| {
        let i = i as u32;
        match i {
            0 => a0,
            1 => a1,
            _ if a0 > a1 => (((8 - i) * a + (i - 1) * b) / 7) as u8,
            6 => 0,
            7 => 255,
            _ => (((6 - i) * a + (i - 1) * b) / 5) as u8,
        }
    })
}

/// One BC4 block of channel `c`.
fn encode_channel(block: &[[u8; 4]; 16], c: usize) -> [u8; 8] {
    let (lo, hi) = block.iter().fold((255, 0), |(a, b), p| (p[c].min(a), p[c].max(b)));
    let values = ramp(hi, lo);
    let mut bits = 0u64;
    for (i, p) in block.iter().enumerate() {
        let best = (0..8).min_by_key(|&k| values[k].abs_diff(p[c])).unwrap_or(0);
        bits |= (best as u64) << (i * 3);
    }
    let mut out = [0; 8];
    out[0] = hi;
    out[1] = lo;
    out[2..].copy_from_slice(&bits.to_le_bytes()[..6]);
    out
}

/// `format`: 1, 3 or 5. Edge texels are repeated to fill 4x4 blocks.
pub fn encode(p: &Pixels, format: u32, out: &mut Vec<u8>) {
    for by in 0..p.height.div_ceil(4) {
        for bx in 0..p.width.div_ceil(4) {
            let block: [[u8; 4]; 16] = std::array::from_fn(|i| {
                let x = (bx * 4 + i as u32 % 4).min(p.width - 1);
                let y = (by * 4 + i as u32 / 4).min(p.height - 1);
                let at = ((y * p.width + x) * 4) as usize;
                [p.rgba[at], p.rgba[at + 1], p.rgba[at + 2], p.rgba[at + 3]]
            });
            match format {
                1 => out.extend(encode_color(&block)),
                3 => {
                    out.extend(encode_channel(&block, 3));
                    out.extend(encode_color(&block));
                }
                _ => {
                    out.extend(encode_channel(&block, 0));
                    out.extend(encode_channel(&block, 1));
                }
            }
        }
    }
}

/// Back to RGBA8. BC5 returns X and Y in red and green; blue is 0.
pub fn decode_bc(data: &[u8], format: u32, width: u32, height: u32) -> Vec<u8> {
    let mut out = vec![0; (width * height * 4) as usize];
    let size = if format == 1 { 8 } else { 16 };
    for (n, block) in data.chunks_exact(size).take((width.div_ceil(4) * height.div_ceil(4)) as usize).enumerate() {
        let mut texels = [[0u8, 0, 0, 255]; 16];
        let mut channel = |b: &[u8], c: usize| {
            let values = ramp(b[0], b[1]);
            let mut bits = [0; 8];
            bits[..6].copy_from_slice(&b[2..8]);
            let bits = u64::from_le_bytes(bits);
            texels.iter_mut().enumerate().for_each(|(i, t)| t[c] = values[(bits >> (i * 3) & 7) as usize]);
        };
        match format {
            3 => channel(&block[..8], 3),
            5 => {
                channel(&block[..8], 0);
                channel(&block[8..], 1);
            }
            _ => {}
        }
        if format != 5 {
            let b = &block[size - 8..];
            let (c0, c1) = (u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]]));
            let pal = palette(c0, c1, format == 3 || c0 > c1);
            let bits = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
            for (i, t) in texels.iter_mut().enumerate() {
                t[..3].copy_from_slice(&pal[(bits >> (i * 2) & 3) as usize]);
            }
        }
        let (bx, by) = (n as u32 % width.div_ceil(4), n as u32 / width.div_ceil(4));
        for (i, t) in texels.iter().enumerate() {
            let (x, y) = (bx * 4 + i as u32 % 4, by * 4 + i as u32 / 4);
            if x < width && y < height {
                let at = ((y * width + x) * 4) as usize;
                out[at..at + 4].copy_from_slice(t);
            }
        }
    }
    out
}

/// Peak signal to noise ratio over the first `channels` of RGBA8, 99 when identical.
pub fn psnr(a: &[u8], b: &[u8], channels: usize) -> f64 {
    let pairs = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0);
    let sum: u64 = pairs.map(|(x, y)| (0..channels).map(|k| u64::from(x[k].abs_diff(y[k])).pow(2)).sum::<u64>()).sum();
    let mse = sum as f64 / (a.len() / 4 * channels).max(1) as f64;
    if mse == 0.0 { 99.0 } else { 10.0 * (255.0f64 * 255.0 / mse).log10() }
}

/// Encodes every used image once per role and writes the materials.
pub fn build(model: &Model, out: &mut Package, report: &mut Report) {
    let textures = plan(model, report);
    let mut ids = Vec::new();
    for t in &textures {
        let image = &model.images[t.image];
        let pixels = match decode(&image.data) {
            Ok(p) => p,
            Err(e) => {
                report.error(error::IMAGE_INVALID, &image.name, e, "a PNG or JPEG file");
                continue;
            }
        };
        let transparent = pixels.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
        let format = match t.role {
            Role::Normal => 5,
            Role::Color if transparent || t.cutoff > 0.0 => 3,
            _ => 1,
        };
        let (width, height) = (pixels.width, pixels.height);
        let chain = mips(pixels, t.role, t.cutoff);
        let offset = out.texture_data.len();
        let mut first_mip = 0;
        for (i, level) in chain.iter().enumerate() {
            encode(level, format, &mut out.texture_data);
            if i == 0 {
                first_mip = out.texture_data.len();
            }
        }
        let decoded = decode_bc(&out.texture_data[offset..first_mip], format, width, height);
        let db = psnr(
            &chain[0].rgba,
            &decoded,
            match format {
                1 => 3,
                3 => 4,
                _ => 2,
            },
        );
        let label = ["", "BC1", "", "BC3", "", "BC5"][format as usize];
        report.stats.textures.push((image.name.clone(), label, width, height, db));
        let name = out.intern(&image.name);
        ids.push(((t.image, t.role), out.textures.len() as u32));
        out.textures.push(TextureRec {
            name,
            format,
            width,
            height,
            mips: chain.len() as u32,
            offset: offset as u32,
            len: (out.texture_data.len() - offset) as u32,
            srgb: u32::from(t.role != Role::Normal),
        });
    }
    materials(model, out, &ids);
}

/// Keep material slots stable even when check skips texture encoding.
pub(crate) fn materials(model: &Model, out: &mut Package, ids: &[((usize, Role), u32)]) {
    let id =
        |image: Option<usize>, role| image.and_then(|i| ids.iter().find(|x| x.0 == (i, role))).map_or(NONE, |x| x.1);
    for m in &model.materials {
        let name = out.intern(&m.name);
        out.materials.push(MaterialRec {
            name,
            base: id(m.base_image, Role::Color),
            normal: id(m.normal_image, Role::Normal),
            emissive_map: id(m.emissive_image, Role::Emissive),
            base_color: m.base_color,
            emissive: m.emissive,
            metallic: m.metallic,
            roughness: m.roughness,
            alpha_cutoff: m.alpha_cutoff,
            flags: u32::from(m.double_sided)
                | u32::from(m.alpha_cutoff > 0.0) << 1
                | u32::from(m.unlit) << 2
                | u32::from(m.blend) << 3,
        });
    }
}

struct Planned {
    image: usize,
    role: Role,
    cutoff: f32,
    detail: bool,
}

/// The textures to encode. Reports size problems, so `check` runs it without encoding.
fn plan(model: &Model, report: &mut Report) -> Vec<Planned> {
    // Materials of an object marked `detail_texture` may use the larger size.
    let props = checks::props(&model.nodes);
    let mut detail: Vec<bool> = model
        .materials
        .iter()
        .map(|m| m.extras.get("detail_texture").and_then(checks::boolean) == Some(true))
        .collect();
    for (n, _) in model.nodes.iter().zip(&props).filter(|(n, p)| {
        p.detail_texture
            || (report.profile == Profile::Detailed
                && matches!(
                    p.kind.as_deref().unwrap_or(if n.skin.is_some() { "character" } else { "prop" }),
                    "character" | "building"
                ))
    }) {
        for prim in n.mesh.iter().flat_map(|&m| &model.meshes[m].prims) {
            if let Some(m) = prim.material {
                detail[m] = true;
            }
        }
    }
    let mut list: Vec<Planned> = Vec::new();
    for (m, material) in model.materials.iter().enumerate() {
        let uses = [
            (material.base_image, Role::Color),
            (material.normal_image, Role::Normal),
            (material.emissive_image, Role::Emissive),
        ];
        for (image, role) in uses {
            let Some(image) = image else { continue };
            let cutoff = if role == Role::Color { material.alpha_cutoff } else { 0.0 };
            match list.iter_mut().find(|t| t.image == image && t.role == role) {
                Some(t) => {
                    t.cutoff = t.cutoff.max(cutoff);
                    t.detail |= detail[m];
                }
                None => list.push(Planned { image, role, cutoff, detail: detail[m] }),
            }
        }
    }
    list.retain(|t| {
        let image = &model.images[t.image];
        let limit = report.profile.texture(t.detail);
        match dimensions(&image.data) {
            Err(e) => {
                report.error(error::IMAGE_INVALID, &image.name, e, "a PNG or JPEG file");
                false
            }
            Ok((w, h)) if !w.is_power_of_two() || !h.is_power_of_two() || w > limit || h > limit => {
                let fix = if t.detail {
                    "resize to a power of two".to_string()
                } else {
                    let large = report.profile.texture(true);
                    format!("resize to a power of two, or set extras detail_texture=true ({large}x{large})")
                };
                report.error(error::TEXTURE_SIZE, &image.name, format!("{w}x{h}"), format!("{limit}x{limit}; {fix}"));
                false
            }
            Ok(_) => true,
        }
    });
    list
}

/// Size checks without encoding, for `check`.
pub fn check(model: &Model, report: &mut Report) {
    plan(model, report);
}
