//! glTF/GLB reader. Everything the later steps need is copied into [`Model`]; hostile files are
//! rejected before the `gltf` accessors touch them.

use std::fs;
use std::path::{Component, Path};

use angine_engine::core::error;
use glam::Mat4;
use serde_json::{Map, Value};

use crate::Report;

/// Largest glTF or buffer file accepted.
const MAX_INPUT: u64 = 256 << 20;

#[derive(Default)]
pub struct Model {
    pub lights: Vec<(usize, crate::bake::Light)>,
    pub meshes: Vec<SrcMesh>,
    /// Parents before children.
    pub nodes: Vec<Node>,
    pub materials: Vec<Material>,
    pub images: Vec<Image>,
    pub skins: Vec<Skin>,
    pub clips: Vec<Clip>,
}

#[derive(Clone)]
pub struct SrcMesh {
    pub name: String,
    pub prims: Vec<Prim>,
}

#[derive(Clone)]
pub struct Prim {
    pub positions: Vec<[f32; 3]>,
    /// Empty when the file has none.
    pub normals: Vec<[f32; 3]>,
    pub uv0: Vec<[f32; 2]>,
    pub uv1: Vec<[f32; 2]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub material: Option<usize>,
}

impl Prim {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    pub t: [f32; 3],
    pub r: [f32; 4],
    pub s: [f32; 3],
    pub world: Mat4,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    /// Raw custom properties.
    pub extras: Map<String, Value>,
}

#[derive(Clone, Default)]
pub struct Material {
    pub name: String,
    pub base_image: Option<usize>,
    pub normal_image: Option<usize>,
    pub emissive_image: Option<usize>,
    pub base_color: [f32; 4],
    pub emissive: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
    /// 0 when not alpha tested.
    pub alpha_cutoff: f32,
    /// See-through; the opacity is the alpha of `base_color` and its image.
    pub blend: bool,
    pub double_sided: bool,
    pub unlit: bool,
    pub extras: Map<String, Value>,
}

pub struct Image {
    pub name: String,
    /// The PNG or JPEG file bytes.
    pub data: Vec<u8>,
}

pub struct Skin {
    pub name: String,
    /// (node index, inverse bind matrix)
    pub joints: Vec<(usize, [f32; 16])>,
}

pub struct Clip {
    pub name: String,
    pub channels: Vec<Channel>,
}

pub struct Channel {
    pub node: usize,
    /// 0 translation, 1 rotation, 2 scale.
    pub path: u32,
    pub step: bool,
    pub times: Vec<f32>,
    /// 3 or 4 floats per time.
    pub values: Vec<f32>,
}

fn extras(raw: &gltf::json::Extras, report: &mut Report, object: &str) -> Map<String, Value> {
    let Some(raw) = raw else { return Map::new() };
    match serde_json::from_str(raw.get()) {
        Ok(Value::Object(m)) => m,
        Ok(_) | Err(_) => {
            report.warn(error::EXTRAS_INVALID, object, "extras is not an object", "name/value pairs");
            Map::new()
        }
    }
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut n) = (0u32, 0);
    for c in text.bytes().take_while(|&c| c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(v);
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

/// A `data:` URI or a file below the glTF's folder.
pub(crate) fn load_uri(dir: &Path, uri: &str) -> Result<Vec<u8>, String> {
    if let Some(data) = uri.strip_prefix("data:") {
        return data.split_once(";base64,").and_then(|d| base64(d.1)).ok_or_else(|| "bad data URI".into());
    }
    let path = Path::new(uri);
    if !path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err(format!("`{uri}` leaves the asset folder"));
    }
    read_capped(&dir.join(path))
}

fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    let size = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    if size > MAX_INPUT {
        return Err(format!("{}: {size} bytes", path.display()));
    }
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Every accessor must lie inside its buffer view, and every view inside its buffer.
fn check_accessors(doc: &gltf::Document, buffers: &[Vec<u8>]) -> Result<(), String> {
    for v in doc.views() {
        let end = v.offset().checked_add(v.length());
        if end.is_none_or(|e| e > buffers[v.buffer().index()].len()) {
            return Err(format!("bufferView {} is outside its buffer", v.index()));
        }
    }
    let mut total = 0usize;
    for a in doc.accessors() {
        let bad = || format!("accessor {} is outside its bufferView", a.index());
        let Some(view) = a.view().filter(|_| a.sparse().is_none()) else {
            return Err(format!("accessor {} is sparse or has no data", a.index()));
        };
        let stride = view.stride().unwrap_or(a.size());
        let end = a
            .count()
            .checked_sub(1)
            .and_then(|n| n.checked_mul(stride))
            .and_then(|n| n.checked_add(a.offset() + a.size()));
        if stride < a.size() || end.is_none_or(|e| e > view.length()) {
            return Err(bad());
        }
        total = total.saturating_add(a.count());
    }
    // Many accessors over one view would otherwise expand without limit.
    if total > 20_000_000 { Err(format!("{total} accessor elements")) } else { Ok(()) }
}

/// The `gltf` readers assume these types and panic on others.
fn check_types(doc: &gltf::Document) -> Result<(), String> {
    use gltf::Semantic as S;
    use gltf::accessor::DataType::{F32, I8, I16, U8, U16, U32};
    use gltf::accessor::Dimensions::{self as D, Mat4 as M4, Scalar, Vec2, Vec3, Vec4};
    let want = |a: gltf::Accessor<'_>, d: &[D], t: &[gltf::accessor::DataType]| {
        if d.contains(&a.dimensions()) && t.contains(&a.data_type()) {
            Ok(())
        } else {
            Err(format!("accessor {} has type {:?} {:?}", a.index(), a.data_type(), a.dimensions()))
        }
    };
    for p in doc.meshes().flat_map(|m| m.primitives()) {
        if let Some(i) = p.indices() {
            want(i, &[Scalar], &[U8, U16, U32])?;
        }
        for (semantic, a) in p.attributes() {
            match semantic {
                S::Positions | S::Normals => want(a, &[Vec3], &[F32])?,
                S::TexCoords(_) => want(a, &[Vec2], &[F32, U8, U16])?,
                S::Joints(_) => want(a, &[Vec4], &[U8, U16])?,
                S::Weights(_) => want(a, &[Vec4], &[F32, U8, U16])?,
                _ => {}
            }
        }
    }
    for i in doc.skins().filter_map(|s| s.inverse_bind_matrices()) {
        want(i, &[M4], &[F32])?;
    }
    for c in doc.animations().flat_map(|a| a.channels().collect::<Vec<_>>()) {
        use gltf::animation::Property as P;
        want(c.sampler().input(), &[Scalar], &[F32])?;
        let out = c.sampler().output();
        match c.target().property() {
            P::Translation | P::Scale => want(out, &[Vec3], &[F32])?,
            P::Rotation => want(out, &[Vec4], &[F32, I8, U8, I16, U16])?,
            P::MorphTargetWeights => {}
        }
    }
    Ok(())
}

pub fn read(path: &Path, report: &mut Report) -> Option<Model> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let bytes = match read_capped(path) {
        Ok(b) => b,
        Err(e) => {
            report.error(error::PACK_INPUT_UNREADABLE, "", e, "a readable .glb or .gltf up to 256 MB");
            return None;
        }
    };
    let gltf = match gltf::Gltf::from_slice(&bytes) {
        Ok(g) => g,
        Err(e) => {
            report.error(error::GLTF_INVALID, "", e.to_string(), "valid glTF 2.0");
            return None;
        }
    };
    let doc = gltf.document;
    let mut blob = gltf.blob;
    let mut buffers = Vec::new();
    for b in doc.buffers() {
        let data = match b.source() {
            gltf::buffer::Source::Bin => blob.take().ok_or_else(|| "missing binary chunk".to_owned()),
            gltf::buffer::Source::Uri(u) => load_uri(dir, u),
        };
        match data {
            Ok(d) if d.len() >= b.length() => buffers.push(d),
            Ok(d) => {
                report.error(error::GLTF_INVALID, "", format!("buffer {} bytes", d.len()), format!("{}", b.length()))
            }
            Err(e) => report.error(error::PACK_INPUT_UNREADABLE, "", e, "the buffer named by the glTF"),
        }
    }
    if !report.ok() {
        return None;
    }
    if let Err(e) = check_accessors(&doc, &buffers).and_then(|()| check_types(&doc)) {
        report.error(error::GLTF_INVALID, "", e, "data inside the buffers");
        return None;
    }
    let mut model = Model::default();
    let get = |b: gltf::Buffer<'_>| buffers.get(b.index()).map(Vec::as_slice);

    for img in doc.images() {
        let name = img.name().map_or_else(|| format!("image{}", img.index()), str::to_owned);
        let data = match img.source() {
            gltf::image::Source::View { view, .. } => {
                Ok(buffers[view.buffer().index()][view.offset()..view.offset() + view.length()].to_vec())
            }
            gltf::image::Source::Uri { uri, .. } => load_uri(dir, uri),
        };
        let data = data.unwrap_or_else(|e| {
            report.error(error::PACK_INPUT_UNREADABLE, &name, e, "the image named by the glTF");
            Vec::new()
        });
        model.images.push(Image { name, data });
    }

    for m in doc.materials() {
        // The default material has no index and is represented by `None`.
        if m.index().is_none() {
            continue;
        }
        let name = m.name().map_or_else(|| format!("material{}", model.materials.len()), str::to_owned);
        let pbr = m.pbr_metallic_roughness();
        if pbr.metallic_roughness_texture().is_some() || m.occlusion_texture().is_some() {
            report.warn(error::PACK_UNSUPPORTED, &name, "metal/roughness or occlusion texture ignored", "factors only");
        }
        let image = |t: gltf::Texture<'_>| t.source().index();
        let alpha_cutoff = match m.alpha_mode() {
            gltf::material::AlphaMode::Opaque => 0.0,
            gltf::material::AlphaMode::Mask => m.alpha_cutoff().unwrap_or(0.5),
            gltf::material::AlphaMode::Blend => 0.0,
        };
        let extras = extras(m.extras(), report, &name);
        model.materials.push(Material {
            base_image: pbr.base_color_texture().map(|t| image(t.texture())),
            normal_image: m.normal_texture().map(|t| image(t.texture())),
            emissive_image: m.emissive_texture().map(|t| image(t.texture())),
            base_color: pbr.base_color_factor(),
            emissive: m.emissive_factor(),
            metallic: pbr.metallic_factor(),
            roughness: pbr.roughness_factor(),
            alpha_cutoff,
            blend: m.alpha_mode() == gltf::material::AlphaMode::Blend,
            double_sided: m.double_sided(),
            unlit: m.unlit(),
            extras,
            name,
        });
    }

    for mesh in doc.meshes() {
        let name = mesh.name().map_or_else(|| format!("mesh{}", mesh.index()), str::to_owned);
        let mut prims = Vec::new();
        for p in mesh.primitives() {
            if p.mode() != gltf::mesh::Mode::Triangles {
                report.error(error::GLTF_INVALID, &name, format!("{:?} primitive", p.mode()), "triangles");
                continue;
            }
            if p.morph_targets().next().is_some() {
                report.warn(error::PACK_UNSUPPORTED, &name, "morph targets ignored", "skin animation");
            }
            let r = p.reader(get);
            let Some(positions) = r.read_positions() else {
                report.error(error::GLTF_INVALID, &name, "no POSITION", "positions");
                continue;
            };
            let positions: Vec<[f32; 3]> = positions.collect();
            let count = positions.len();
            let indices: Vec<u32> =
                r.read_indices().map_or_else(|| (0..count as u32).collect(), |i| i.into_u32().collect());
            let prim = Prim {
                normals: r.read_normals().map(Iterator::collect).unwrap_or_default(),
                uv0: r.read_tex_coords(0).map(|t| t.into_f32().collect()).unwrap_or_default(),
                uv1: r.read_tex_coords(1).map(|t| t.into_f32().collect()).unwrap_or_default(),
                joints: r.read_joints(0).map(|j| j.into_u16().collect()).unwrap_or_default(),
                weights: r.read_weights(0).map(|w| w.into_f32().collect()).unwrap_or_default(),
                material: p.material().index(),
                positions,
                indices,
            };
            let lengths = [prim.normals.len(), prim.uv0.len(), prim.uv1.len(), prim.joints.len(), prim.weights.len()];
            let finite = prim.positions.iter().chain(&prim.normals).all(|v| v.iter().all(|x| x.is_finite()))
                && prim.uv0.iter().chain(&prim.uv1).all(|v| v.iter().all(|x| x.is_finite()));
            if prim.indices.is_empty()
                || prim.indices.len() % 3 != 0
                || prim.indices.iter().any(|&i| i as usize >= count)
                || lengths.iter().any(|&l| l != 0 && l != count)
                || !finite
            {
                report.error(
                    error::GLTF_INVALID,
                    &name,
                    "bad indices, attribute counts or non-finite values",
                    "a clean triangle list",
                );
                continue;
            }
            prims.push(prim);
        }
        model.meshes.push(SrcMesh { name, prims });
    }

    // Breadth first from the scene roots, so parents come first and cycles end.
    let Some(scene) = doc.default_scene().or_else(|| doc.scenes().next()) else {
        report.error(error::GLTF_INVALID, "", "no scene", "a scene with nodes");
        return None;
    };
    let mut order: Vec<(gltf::Node<'_>, Option<usize>)> = scene.nodes().map(|n| (n, None)).collect();
    let mut slot = vec![None; doc.nodes().len()];
    let mut at = 0;
    while at < order.len() {
        let (node, _) = order[at].clone();
        if slot[node.index()].is_some() {
            report.error(error::GLTF_INVALID, node.name().unwrap_or("node"), "node reached twice", "a tree");
            return None;
        }
        slot[node.index()] = Some(at);
        order.extend(node.children().map(|c| (c, Some(at))));
        at += 1;
    }
    for (node, parent) in &order {
        let name = node.name().map_or_else(|| format!("node{}", node.index()), str::to_owned);
        let (t, r, s) = node.transform().decomposed();
        let local = Mat4::from_cols_array_2d(&node.transform().matrix());
        let world = parent.map_or(local, |p| model.nodes[p].world * local);
        if !world.is_finite() {
            report.error(error::GEOMETRY_INVALID, &name, "non-finite transform", "finite values");
        }
        let extras = extras(node.extras(), report, &name);
        crate::bake::read_light(&doc, node.index(), world, &mut model, report, &name);
        model.nodes.push(Node {
            parent: *parent,
            t,
            r,
            s,
            world,
            mesh: node.mesh().map(|m| m.index()),
            skin: node.skin().map(|s| s.index()),
            extras,
            name,
        });
    }

    for skin in doc.skins() {
        let name = skin.name().map_or_else(|| format!("skin{}", skin.index()), str::to_owned);
        let binds: Vec<[f32; 16]> = skin
            .reader(get)
            .read_inverse_bind_matrices()
            .map(|m| m.map(|m| Mat4::from_cols_array_2d(&m).to_cols_array()).collect())
            .unwrap_or_default();
        let mut joints = Vec::new();
        for (i, j) in skin.joints().enumerate() {
            let bind = binds.get(i).copied().unwrap_or_else(|| Mat4::IDENTITY.to_cols_array());
            match slot[j.index()] {
                Some(n) if bind.iter().all(|v| v.is_finite()) => joints.push((n, bind)),
                _ => report.error(
                    error::GLTF_INVALID,
                    &name,
                    "joint outside the scene or bad bind matrix",
                    "joints in the scene",
                ),
            }
        }
        model.skins.push(Skin { name, joints });
    }

    for a in doc.animations() {
        let name = a.name().map_or_else(|| format!("clip{}", a.index()), str::to_owned);
        let mut channels = Vec::new();
        for c in a.channels() {
            use gltf::animation::util::ReadOutputs as Out;
            let Some(node) = slot[c.target().node().index()] else { continue };
            let r = c.reader(get);
            let (Some(times), Some(out)) = (r.read_inputs(), r.read_outputs()) else {
                report.error(error::GLTF_INVALID, &name, "channel without data", "input and output");
                continue;
            };
            let times: Vec<f32> = times.collect();
            let (path, width, mut values): (u32, usize, Vec<f32>) = match out {
                Out::Translations(v) => (0, 3, v.flatten().collect()),
                Out::Rotations(v) => (1, 4, v.into_f32().flatten().collect()),
                Out::Scales(v) => (2, 3, v.flatten().collect()),
                Out::MorphTargetWeights(_) => {
                    report.warn(error::PACK_UNSUPPORTED, &name, "morph weight channel ignored", "node transforms");
                    continue;
                }
            };
            let mode = c.sampler().interpolation();
            if mode == gltf::animation::Interpolation::CubicSpline {
                // Each key is (in tangent, value, out tangent).
                report.warn(error::PACK_UNSUPPORTED, &name, "cubic spline read as linear", "linear or step");
                values = values.chunks_exact(width * 3).flat_map(|k| k[width..width * 2].to_vec()).collect();
            }
            let sorted = times.windows(2).all(|w| w[0] < w[1]);
            if times.is_empty()
                || values.len() != times.len() * width
                || !sorted
                || !times.iter().chain(&values).all(|v| v.is_finite())
            {
                report.error(
                    error::GLTF_INVALID,
                    &name,
                    "key times or values are inconsistent",
                    "rising times, one value each",
                );
                continue;
            }
            channels.push(Channel { node, path, step: mode == gltf::animation::Interpolation::Step, times, values });
        }
        model.clips.push(Clip { name, channels });
    }
    report.ok().then_some(model)
}
