//! Built-in scenes: the sample courtyard for `story-engine run` and the stress grid for `story-engine bench`.

use glam::{Mat4, Quat, Vec2, Vec3};

use crate::core::error::{self, EngineError};
use crate::render::{
    Camera, DrawItem, DrawList, MaterialDesc, MaterialHandle, MeshHandle, Renderer, Texture, TextureArrayDesc,
    TextureData, Vertex,
};

/// Builds a right-handed CCW box centered at the origin with `uv = (0, 0)` at the top-left of each face.
pub fn build_box_mesh(half: Vec3, uv_scale: Vec2) -> (Vec<Vertex>, Vec<u32>) {
    let (hx, hy, hz) = (half.x, half.y, half.z);
    let (su, sv) = (uv_scale.x, uv_scale.y);
    let faces: [([Vec3; 4], Vec3); 6] = [
        // +Z front
        ([Vec3::new(-hx, hy, hz), Vec3::new(-hx, -hy, hz), Vec3::new(hx, -hy, hz), Vec3::new(hx, hy, hz)], Vec3::Z),
        // -Z back
        (
            [Vec3::new(hx, hy, -hz), Vec3::new(hx, -hy, -hz), Vec3::new(-hx, -hy, -hz), Vec3::new(-hx, hy, -hz)],
            Vec3::NEG_Z,
        ),
        // +X right
        ([Vec3::new(hx, hy, hz), Vec3::new(hx, -hy, hz), Vec3::new(hx, -hy, -hz), Vec3::new(hx, hy, -hz)], Vec3::X),
        // -X left
        (
            [Vec3::new(-hx, hy, -hz), Vec3::new(-hx, -hy, -hz), Vec3::new(-hx, -hy, hz), Vec3::new(-hx, hy, hz)],
            Vec3::NEG_X,
        ),
        // +Y top
        ([Vec3::new(-hx, hy, -hz), Vec3::new(-hx, hy, hz), Vec3::new(hx, hy, hz), Vec3::new(hx, hy, -hz)], Vec3::Y),
        // -Y bottom
        (
            [Vec3::new(-hx, -hy, hz), Vec3::new(-hx, -hy, -hz), Vec3::new(hx, -hy, -hz), Vec3::new(hx, -hy, hz)],
            Vec3::NEG_Y,
        ),
    ];

    let uvs = [Vec2::new(0.0, 0.0), Vec2::new(0.0, sv), Vec2::new(su, sv), Vec2::new(su, 0.0)];
    let uv2s = [Vec2::new(0.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(1.0, 1.0), Vec2::new(1.0, 0.0)];

    let mut verts = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (corners, normal) in faces {
        let base = verts.len() as u32;
        for i in 0..4 {
            verts.push(Vertex::new(corners[i], normal, uvs[i], uv2s[i]));
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (verts, indices)
}

/// Builds a curved 3D dome-patch facing `+Z` with an exact triangle count `tri_count >= 1`.
pub fn build_curved_patch_mesh(tri_count: u32) -> (Vec<Vertex>, Vec<u32>) {
    let tri_count = tri_count.max(1);
    let cells_needed = tri_count.div_ceil(2);
    let cols = (cells_needed as f32).sqrt().ceil().max(1.0) as u32;
    let rows = cells_needed.div_ceil(cols).max(1);

    let mut verts = Vec::with_capacity(((cols + 1) * (rows + 1)) as usize);
    for r in 0..=rows {
        let vf = r as f32 / rows as f32;
        let y = (0.5 - vf) * 1.6;
        for c in 0..=cols {
            let uf = c as f32 / cols as f32;
            let x = (uf - 0.5) * 1.6;
            // Smooth spherical bulge toward +Z so normals vary continuously across the surface.
            let r2 = (x * x + y * y).min(1.28);
            let z = 0.45 * (1.0 - r2 * 0.6);
            let normal = Vec3::new(x * 0.65, y * 0.65, 1.0).normalize();
            verts.push(Vertex::new(Vec3::new(x, y, z), normal, Vec2::new(uf * 2.0, vf * 2.0), Vec2::new(uf, vf)));
        }
    }

    let stride = cols + 1;
    let mut indices = Vec::with_capacity((tri_count * 3) as usize);
    let mut emitted = 0u32;
    'outer: for r in 0..rows {
        for c in 0..cols {
            let tl = r * stride + c;
            let bl = (r + 1) * stride + c;
            let br = (r + 1) * stride + c + 1;
            let tr = r * stride + c + 1;
            indices.extend_from_slice(&[tl, bl, br]);
            emitted += 1;
            if emitted == tri_count {
                break 'outer;
            }
            indices.extend_from_slice(&[tl, br, tr]);
            emitted += 1;
            if emitted == tri_count {
                break 'outer;
            }
        }
    }
    debug_assert_eq!(indices.len(), (tri_count * 3) as usize);
    (verts, indices)
}

/// Built-in low-poly night courtyard sample scene for `story-engine run --headless`.
#[doc(hidden)]
pub struct SampleScene {
    box_unit: MeshHandle,
    ground_mesh: MeshHandle,
    dome_mesh: MeshHandle,
    mat_ground: MaterialHandle,
    mat_facade: MaterialHandle,
    mat_gradient: MaterialHandle,
    mat_bollard: MaterialHandle,
    pub camera: Camera,
}

impl SampleScene {
    /// `DrawList` capacity that `populate` needs.
    pub const MAX_DRAWS: usize = 14;

    pub fn build(renderer: &mut Renderer) -> Result<Self, EngineError> {
        let tex_bytes = generate_sample_textures_64x64x4();
        let tex_array = renderer.create_texture_array(&TextureArrayDesc {
            width: 64,
            height: 64,
            data: TextureData::Rgba8 { layers: 4, pixels: &tex_bytes, generate_mips: true },
            srgb: true,
        })?;

        let (unit_v, unit_i) = build_box_mesh(Vec3::splat(0.5), Vec2::ONE);
        let box_unit = renderer.create_mesh(&unit_v, &unit_i)?;

        let (gnd_v, gnd_i) = build_box_mesh(Vec3::new(9.0, 0.15, 11.0), Vec2::new(6.0, 6.0));
        let ground_mesh = renderer.create_mesh(&gnd_v, &gnd_i)?;

        let (dome_v, dome_i) = build_curved_patch_mesh(98);
        let dome_mesh = renderer.create_mesh(&dome_v, &dome_i)?;

        let mat_ground = renderer.create_material(&MaterialDesc {
            texture: Some(Texture { array: tex_array, layer: 0 }),
            base_color: [0.85, 0.90, 1.0],
            ..MaterialDesc::default()
        })?;
        let mat_facade = renderer.create_material(&MaterialDesc {
            texture: Some(Texture { array: tex_array, layer: 1 }),
            base_color: [1.0, 1.0, 1.0],
            ..MaterialDesc::default()
        })?;
        let mat_gradient = renderer.create_material(&MaterialDesc {
            texture: Some(Texture { array: tex_array, layer: 2 }),
            base_color: [1.05, 0.95, 0.85],
            ..MaterialDesc::default()
        })?;
        let mat_bollard = renderer.create_material(&MaterialDesc {
            texture: Some(Texture { array: tex_array, layer: 3 }),
            base_color: [1.0, 0.88, 0.72],
            ..MaterialDesc::default()
        })?;

        let camera = Camera::perspective(
            Vec3::new(0.0, 1.35, 4.2),
            Vec3::new(0.0, 0.55, -5.0),
            Vec3::Y,
            55.0f32.to_radians(),
            renderer.aspect(),
            0.2,
            60.0,
        );

        Ok(Self { box_unit, ground_mesh, dome_mesh, mat_ground, mat_facade, mat_gradient, mat_bollard, camera })
    }

    /// Camera of the live view: a circle around the pillar.
    pub fn orbit(&self, angle: f32, aspect: f32) -> Camera {
        let eye = Vec3::new(angle.sin() * 9.0, 2.6, -4.5 + angle.cos() * 9.0);
        Camera::perspective(eye, Vec3::new(0.0, 0.2, -4.5), Vec3::Y, 55f32.to_radians(), aspect, 0.2, 60.0)
    }

    /// Populates `draws` for `frame_index` without allocating.
    pub fn populate(&self, frame_index: u32, draws: &mut DrawList) -> Result<(), EngineError> {
        draws.clear();

        // 1. Tiled cobblestone ground plane.
        draws.push(DrawItem::new(
            self.ground_mesh,
            self.mat_ground,
            Mat4::from_translation(Vec3::new(0.0, -1.25, -4.5)),
        ))?;

        // 2. Far background apartment block (partially occluded by midground & foreground).
        draws.push(DrawItem::new(
            self.box_unit,
            self.mat_facade,
            Mat4::from_scale_rotation_translation(Vec3::new(4.8, 4.4, 2.2), Quat::IDENTITY, Vec3::new(0.2, 1.0, -10.5)),
        ))?;

        // 3. Midground left building with asymmetric facade texture (roof top, lit windows top, cyan sign left, door bottom).
        draws.push(DrawItem::new(
            self.box_unit,
            self.mat_facade,
            Mat4::from_scale_rotation_translation(
                Vec3::new(3.0, 3.2, 2.4),
                Quat::from_rotation_y(0.24),
                Vec3::new(-2.1, 0.45, -5.8),
            ),
        ))?;

        // 4. Midground right curved dome/monument showing smooth gradient + 4x4 Bayer dithering.
        draws.push(DrawItem::new(
            self.dome_mesh,
            self.mat_gradient,
            Mat4::from_scale_rotation_translation(
                Vec3::new(1.8, 1.8, 1.8),
                Quat::from_rotation_y(-0.30),
                Vec3::new(2.15, 0.45, -5.3),
            ),
        ))?;

        // 5. Foreground pillar closer to camera, overlapping the left facade to verify depth testing.
        let angle = (frame_index as f32) * 0.02;
        draws.push(DrawItem::new(
            self.box_unit,
            self.mat_gradient,
            Mat4::from_scale_rotation_translation(
                Vec3::new(0.85, 1.9, 0.85),
                Quat::from_rotation_y(0.35 + angle),
                Vec3::new(-0.75, -0.20, -2.4),
            ),
        ))?;

        // 6. Six identical `(box_unit, mat_bollard)` street bollards -> automatically instanced into 1 draw call!
        for i in 0..6 {
            let side = if i % 2 == 0 { -1.35 } else { 1.35 };
            let z = -1.2 - (i / 2) as f32 * 2.1;
            draws.push(DrawItem::new(
                self.box_unit,
                self.mat_bollard,
                Mat4::from_scale_rotation_translation(
                    Vec3::new(0.32, 0.65, 0.32),
                    Quat::IDENTITY,
                    Vec3::new(side, -0.82, z),
                ),
            ))?;
        }

        // 7. Three objects outside the camera frustum (behind / far side) to exercise CPU frustum culling.
        for pos in [Vec3::new(0.0, 0.0, 12.0), Vec3::new(0.0, 0.0, 18.0), Vec3::new(45.0, 0.0, -4.0)] {
            draws.push(DrawItem::new(self.box_unit, self.mat_bollard, Mat4::from_translation(pos)))?;
        }

        Ok(())
    }
}

fn generate_sample_textures_64x64x4() -> Vec<u8> {
    let (w, h) = (64usize, 64usize);
    let layer_bytes = w * h * 4;
    let mut out = vec![0u8; layer_bytes * 4];

    // Layer 0: Night stone cobblestone tiles.
    for y in 0..h {
        for x in 0..w {
            let mortar = (x % 16 == 0) || (y % 16 == 0);
            let checker = ((x / 16) + (y / 16)) & 1;
            let (r, g, b) = if mortar {
                (26, 30, 42)
            } else if checker == 0 {
                (58, 66, 86)
            } else {
                (44, 52, 70)
            };
            let idx = (y * w + x) * 4;
            out[idx..idx + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }

    // Layer 1: Asymmetric building facade:
    // - Top (y < 8): dark slate cornice
    // - Upper windows (y 12..26): warm amber lit windows
    // - Left neon sign (x 6..18, y 32..44): bright cyan-teal sign
    // - Bottom doorway (x 25..39, y 38..64): dark wood door with bright threshold at very bottom
    for y in 0..h {
        for x in 0..w {
            let grad = 88u8.saturating_sub((y as u8) / 2);
            let mut rgb = [grad, grad + 10, grad + 26];
            if y < 8 {
                rgb = [28, 32, 46];
            } else if (12..26).contains(&y) && ((10..24).contains(&x) || (40..54).contains(&x)) {
                rgb = [245, 195, 95];
            } else if (32..44).contains(&y) && (6..18).contains(&x) {
                rgb = [60, 225, 210];
            } else if y >= 38 && (25..39).contains(&x) {
                rgb = if y >= 60 { [150, 140, 130] } else { [55, 36, 26] };
            }
            let idx = layer_bytes + (y * w + x) * 4;
            out[idx..idx + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }

    // Layer 2: Smooth diagonal tonal gradient to showcase ordered Bayer dithering & 5-bit quantization.
    for y in 0..h {
        for x in 0..w {
            let t = (x + y) as f32 / ((w + h - 2) as f32);
            let r = (36.0 + t * 180.0) as u8;
            let g = (48.0 + t * 155.0) as u8;
            let b = (78.0 + t * 130.0) as u8;
            let idx = 2 * layer_bytes + (y * w + x) * 4;
            out[idx..idx + 4].copy_from_slice(&[r, g, b, 255]);
        }
    }

    // Layer 3: Street bollard / crate with bright warm reflector band near the top.
    for y in 0..h {
        for x in 0..w {
            let border = !(4..60).contains(&x) || !(4..60).contains(&y);
            let reflector = (10..18).contains(&y);
            let rgb = if reflector {
                [240, 170, 70]
            } else if border {
                [48, 42, 38]
            } else {
                [96, 82, 68]
            };
            let idx = 3 * layer_bytes + (y * w + x) * 4;
            out[idx..idx + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }

    out
}

/// Stress benchmark scene: renders exact `triangles` visible triangles across exact `draws` draw calls.
#[doc(hidden)]
pub struct StressScene {
    pub camera: Camera,
    pub draws: DrawList,
}

impl StressScene {
    /// Camera of the live view: a circle around the wall of patches.
    pub fn orbit(angle: f32, aspect: f32) -> Camera {
        let center = Vec3::new(0.0, 0.0, -11.0);
        let eye = center + Vec3::new(angle.sin() * 14.0, 2.0, angle.cos() * 14.0);
        Camera::perspective(eye, center, Vec3::Y, 55f32.to_radians(), aspect, 0.5, 120.0)
    }

    pub fn build(renderer: &mut Renderer, triangles: u32, draw_calls: u32) -> Result<Self, EngineError> {
        if draw_calls == 0 || triangles < draw_calls {
            return Err(EngineError::new(
                error::BAD_VALUE,
                "--triangles / --draws",
                format!("triangles={triangles}, draws={draw_calls}"),
                "draws >= 1 and triangles >= draws",
            ));
        }

        // Build 4 texture arrays (8 layers each = 32 textured layer variants) to exercise realistic binding + sampling.
        let tex_bytes = generate_stress_textures_32x32x8();
        let mut tex_handles = Vec::with_capacity(4);
        for _ in 0..4 {
            tex_handles.push(renderer.create_texture_array(&TextureArrayDesc {
                width: 32,
                height: 32,
                data: TextureData::Rgba8 { layers: 8, pixels: &tex_bytes, generate_mips: true },
                srgb: true,
            })?);
        }

        let base_tris = triangles / draw_calls;
        let extra = triangles % draw_calls;
        let (v_base, i_base) = build_curved_patch_mesh(base_tris);
        let mesh_base = renderer.create_mesh(&v_base, &i_base)?;
        let mesh_plus = if extra > 0 {
            let (vp, ip) = build_curved_patch_mesh(base_tris + 1);
            Some(renderer.create_mesh(&vp, &ip)?)
        } else {
            None
        };

        let aspect = renderer.aspect();
        let fov_y = 55.0f32.to_radians();
        let camera = Camera::perspective(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, -20.0),
            Vec3::Y,
            fov_y,
            aspect,
            0.5,
            120.0,
        );

        let mut list = DrawList::with_capacity(draw_calls as usize);
        let cols = 25u32;
        let rows = 10u32;
        let per_slice = cols * rows; // 250 objects per depth layer; 500 draws = 2 depth slices, all inside frustum!
        let tan_half_y = (fov_y * 0.5).tan();

        for i in 0..draw_calls {
            let tex = tex_handles[(i as usize) % tex_handles.len()];
            let layer = (i / 4) % 8;
            let hue = (i as f32 * 0.618_034).fract();
            let mat = renderer.create_material(&MaterialDesc {
                texture: Some(Texture { array: tex, layer }),
                // For `story-engine run`, whose camera goes around the back.
                double_sided: true,
                base_color: [0.55 + 0.45 * hue, 0.60 + 0.35 * (1.0 - hue), 0.75],
                ..MaterialDesc::default()
            })?;

            let slice = i / per_slice;
            let in_slice = i % per_slice;
            let col = in_slice % cols;
            let row = in_slice / cols;

            let z = -8.0 - (slice as f32) * 5.0 - ((col + row) % 3) as f32 * 0.6;
            let half_h = (-z) * tan_half_y;
            let half_w = half_h * aspect;
            let fx = if cols > 1 { (col as f32 / (cols - 1) as f32) * 2.0 - 1.0 } else { 0.0 };
            let fy = if rows > 1 { (row as f32 / (rows - 1) as f32) * 2.0 - 1.0 } else { 0.0 };

            let scale = (-z) * 0.065;
            let transform = Mat4::from_scale_rotation_translation(
                Vec3::splat(scale),
                Quat::from_rotation_y((i as f32 * 0.13).sin() * 0.35),
                Vec3::new(fx * half_w, fy * half_h, z),
            );
            let mesh = if i < extra { mesh_plus.expect("extra > 0") } else { mesh_base };
            list.push(DrawItem::new(mesh, mat, transform))?;
        }

        Ok(Self { camera, draws: list })
    }
}

fn generate_stress_textures_32x32x8() -> Vec<u8> {
    let (w, h, layers) = (32usize, 32usize, 8usize);
    let mut out = vec![0u8; w * h * layers * 4];
    for l in 0..layers {
        for y in 0..h {
            for x in 0..w {
                let c = (((x / 4) ^ (y / 4)) & 1) as u8;
                let base = 70 + (l as u8) * 18;
                let r = base.saturating_add(c * 45);
                let g = (base / 2 + (y as u8) * 2).saturating_add(c * 30);
                let b = (110 + (x as u8) * 2).saturating_add(c * 25);
                let idx = (l * w * h + y * w + x) * 4;
                out[idx..idx + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
    }
    out
}
