//! Material description, its GPU form, and the choice of pipeline.

use crate::core::error::{self, AngineError};
use crate::render::resource::TextureArrayHandle;

/// One layer of a texture array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Texture {
    pub array: TextureArrayHandle,
    pub layer: u32,
}

/// Every option is off by default, and off costs nothing on the GPU.
/// Use as `MaterialDesc { texture: Some(t), ..Default::default() }`.
#[derive(Clone, Copy, Debug)]
pub struct MaterialDesc {
    /// `None` = white.
    pub texture: Option<Texture>,
    /// Linear tint.
    pub base_color: [f32; 3],
    /// Texels with less alpha are holes.
    pub alpha_cutoff: Option<f32>,
    /// Also draw back faces: leaves, cloth, fences.
    pub double_sided: bool,
    /// See-through: 0 = clear, 1 = solid; times the alpha of the texture. Drawn after everything solid, far to near.
    pub opacity: Option<f32>,
    /// Skips all lighting: signs, screens.
    pub unlit: bool,
    /// Linear light the surface gives off, added after lighting. It does not light other objects.
    pub emissive: [f32; 3],
    /// Multiplies `emissive`.
    pub emissive_texture: Option<Texture>,
    pub normal_map: Option<NormalMap>,
    pub reflective: Option<Reflective>,
    pub flow: Option<Flow>,
    pub wind: Option<Wind>,
    /// PS1: vertices jump between whole internal pixels.
    pub snap: bool,
    /// PS1: textures warp on large triangles.
    pub affine: bool,
    /// Replaces the textures above with your own function (docs/ai/materials.md).
    pub custom: Option<Custom>,
}

impl Default for MaterialDesc {
    fn default() -> Self {
        Self {
            texture: None,
            base_color: [1.0; 3],
            alpha_cutoff: None,
            double_sided: false,
            opacity: None,
            unlit: false,
            emissive: [0.0; 3],
            emissive_texture: None,
            normal_map: None,
            reflective: None,
            flow: None,
            wind: None,
            snap: false,
            affine: false,
            custom: None,
        }
    }
}

/// Tangent space, +y up (OpenGL style), in an array with `srgb: false`.
#[derive(Clone, Copy, Debug)]
pub struct NormalMap {
    pub texture: Texture,
    /// 1 = as painted.
    pub strength: f32,
}

/// Metal/roughness shading with highlights, and `Environment::reflection` as mirror image.
#[derive(Clone, Copy, Debug)]
pub struct Reflective {
    pub metallic: f32,
    /// 0 = mirror, 1 = matte.
    pub roughness: f32,
}

/// Scrolls texture and normal map along a direction map: water, smoke, conveyor belts.
#[derive(Clone, Copy, Debug)]
pub struct Flow {
    /// Red and green = direction in uv, 0.5 = still. In an array with `srgb: false`.
    pub map: Texture,
    /// Repeats per second.
    pub speed: f32,
    /// Distance per repeat, in uv.
    pub strength: f32,
}

/// Sways vertices in proportion to their height above the object's origin.
#[derive(Clone, Copy, Debug)]
pub struct Wind {
    /// Meters of sway per meter of height.
    pub strength: f32,
    /// Radians per second.
    pub speed: f32,
}

/// Position in `RenderConfig::custom_shaders`; from `Renderer::custom_shader(name)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustomShaderId(pub(crate) u8);

#[derive(Clone, Copy, Debug)]
pub struct Custom {
    pub shader: CustomShaderId,
    /// `None` = white.
    pub textures: [Option<Texture>; 4],
    pub params: [f32; 8],
}

// Feature bits, as in shaders/common.glsl.
pub(crate) const F_UNLIT: u32 = 1;
pub(crate) const F_ALPHA_TEST: u32 = 2;
pub(crate) const F_EMISSIVE_TEX: u32 = 4;
pub(crate) const F_NORMAL_MAP: u32 = 8;
pub(crate) const F_REFLECTIVE: u32 = 16;
pub(crate) const F_FLOW: u32 = 32;
pub(crate) const F_WIND: u32 = 64;
pub(crate) const F_SNAP: u32 = 128;
pub(crate) const F_AFFINE: u32 = 256;
pub(crate) const F_BLEND: u32 = 512;

/// What a forward pipeline can do. A material uses the first one that has all it needs.
pub(crate) struct ForwardVariant {
    pub features: u32,
    /// Alpha test happens in a depth-only draw first; the shading draw then keeps equal depth only. Much
    /// cheaper than `discard` in the full shader. Only one variant may do this.
    pub depth_first: bool,
}

/// Chosen by measurement, see docs/ai/materials.md. From cheap to dear.
pub(crate) const FORWARD_VARIANTS: [ForwardVariant; 6] = [
    ForwardVariant { features: F_UNLIT | F_EMISSIVE_TEX, depth_first: false },
    ForwardVariant { features: F_EMISSIVE_TEX | F_WIND, depth_first: false },
    ForwardVariant { features: F_EMISSIVE_TEX | F_WIND | F_NORMAL_MAP, depth_first: false },
    ForwardVariant { features: !F_ALPHA_TEST, depth_first: false },
    ForwardVariant { features: ALPHA_DEPTH_FEATURES, depth_first: true },
    ForwardVariant { features: !0, depth_first: false },
];

/// Leaves, twigs, fences.
pub(crate) const ALPHA_DEPTH_FEATURES: u32 = F_ALPHA_TEST | F_EMISSIVE_TEX | F_WIND;

/// `Material` in shaders/common.glsl, std430.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct GpuMaterial {
    base_color: [f32; 3],
    alpha_cutoff: f32,
    emissive: [f32; 3],
    normal_scale: f32,
    /// slot << 16 | layer
    tex: [u32; 4],
    metallic: f32,
    roughness: f32,
    flow_speed: f32,
    flow_strength: f32,
    params: [f32; 8],
    wind_strength: f32,
    wind_speed: f32,
    flags: u32,
    opacity: f32,
}
const _: () = assert!(size_of::<GpuMaterial>() == 112);

pub struct Material {
    /// Position in the material buffer.
    pub(crate) slot: u32,
    /// Position in the list of forward pipelines, custom ones last.
    pub(crate) pipeline: u8,
    pub(crate) double_sided: bool,
    pub(crate) unlit: bool,
    /// Has an opacity.
    pub(crate) glass: bool,
    /// The shadow pass needs the texture.
    pub(crate) alpha_shadow: bool,
    /// Factor on the bounding sphere for vertex movement.
    pub(crate) grow: f32,
    pub(crate) textures: [Option<TextureArrayHandle>; 4],
}

impl MaterialDesc {
    /// `resolve` turns a texture and "must be linear data" into its GPU reference.
    pub(crate) fn build(
        &self,
        slot: u32,
        custom_shaders: usize,
        resolve: impl Fn(Texture, bool) -> Result<u32, AngineError>,
    ) -> Result<(Material, GpuMaterial), AngineError> {
        let bad = |what: &str, limit: &str| AngineError::new(error::INVALID_MATERIAL, "create_material", what, limit);
        let textures = if let Some(c) = &self.custom {
            if c.shader.0 as usize >= custom_shaders {
                return Err(bad(&format!("custom shader {}", c.shader.0), &format!("below {custom_shaders}")));
            }
            if self.opacity.is_some() {
                return Err(bad("custom together with opacity", "a solid custom shader, or opacity without one"));
            }
            let taken = self.texture.is_some()
                || self.emissive_texture.is_some()
                || self.normal_map.is_some()
                || self.flow.is_some();
            if taken {
                let limit = "texture, emissive_texture, normal_map and flow must be None; use Custom::textures";
                return Err(bad("custom together with a built-in texture option", limit));
            }
            // The shader decides what the data means, so any array is fine.
            c.textures.map(|t| (t, false))
        } else {
            [
                (self.texture, false),
                (self.emissive_texture, false),
                (self.normal_map.map(|n| n.texture), true),
                (self.flow.map(|f| f.map), true),
            ]
        };
        let mut tex = [0; 4];
        for (out, (texture, linear)) in tex.iter_mut().zip(textures) {
            if let Some(t) = texture {
                *out = resolve(t, linear)?;
            }
        }
        let flag = |on: bool, bit: u32| if on { bit } else { 0 };
        let flags = flag(self.unlit, F_UNLIT)
            | flag(self.alpha_cutoff.is_some(), F_ALPHA_TEST)
            | flag(self.emissive_texture.is_some(), F_EMISSIVE_TEX)
            | flag(self.normal_map.is_some(), F_NORMAL_MAP)
            | flag(self.reflective.is_some(), F_REFLECTIVE)
            | flag(self.flow.is_some(), F_FLOW)
            | flag(self.wind.is_some(), F_WIND)
            | flag(self.snap, F_SNAP)
            | flag(self.affine, F_AFFINE)
            | flag(self.opacity.is_some(), F_BLEND);
        let pipeline = match &self.custom {
            Some(c) => FORWARD_VARIANTS.len() + c.shader.0 as usize,
            None => FORWARD_VARIANTS.iter().position(|v| flags & !v.features == 0).expect("the last one has all"),
        };
        let reflective = self.reflective.unwrap_or(Reflective { metallic: 0.0, roughness: 1.0 });
        let flow = self.flow.map_or((0.0, 0.0), |f| (f.speed, f.strength));
        let wind = self.wind.unwrap_or(Wind { strength: 0.0, speed: 0.0 });
        let material = Material {
            slot,
            pipeline: pipeline as u8,
            double_sided: self.double_sided,
            unlit: self.unlit,
            glass: self.opacity.is_some(),
            alpha_shadow: self.alpha_cutoff.is_some() && self.custom.is_none(),
            // The sway is at most strength * height, and the height at most the diameter.
            grow: 1.0 + 2.0 * wind.strength.abs(),
            textures: textures.map(|(t, _)| t.map(|t| t.array)),
        };
        let gpu = GpuMaterial {
            base_color: self.base_color,
            alpha_cutoff: self.alpha_cutoff.unwrap_or(0.0),
            emissive: self.emissive,
            normal_scale: self.normal_map.map_or(0.0, |n| n.strength),
            tex,
            metallic: reflective.metallic.clamp(0.0, 1.0),
            roughness: reflective.roughness.clamp(0.0, 1.0),
            flow_speed: flow.0,
            flow_strength: flow.1,
            params: self.custom.map_or([0.0; 8], |c| c.params),
            wind_strength: wind.strength,
            wind_speed: wind.speed,
            flags,
            opacity: self.opacity.unwrap_or(1.0).clamp(0.0, 1.0),
        };
        Ok((material, gpu))
    }
}
