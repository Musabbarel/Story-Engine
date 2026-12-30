//! Renders without a window and checks pixels, counts and error paths. Needs a Vulkan 1.3 GPU.

use glam::{Mat4, Vec2, Vec3};
use story_engine::core::error::EngineError;
use story_engine::core::measure::{CountingAlloc, Scopes, section_begin, section_end};
use story_engine::render::scene::SampleScene;
use story_engine::render::*;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const SIZE: (u32, u32) = (1280, 720);
const RED: [f32; 3] = [1.0, 0.0, 0.0];
const GREEN: [f32; 3] = [0.0, 1.0, 0.0];

struct Test {
    r: Renderer,
    quad: MeshHandle,
    /// 2x2, top row red, green; bottom row blue, white.
    texture: TextureArrayHandle,
    white: TextureArrayHandle,
    camera: Camera,
    scopes: Scopes,
}

impl Test {
    fn new(max_instances: usize) -> Self {
        let config = RenderConfig { pipeline_cache: None, max_instances, ..RenderConfig::default() };
        let mut r = Renderer::headless(SIZE, &config).unwrap();
        let corner = |x: f32, y: f32| {
            let uv = Vec2::new(x + 0.5, 0.5 - y);
            Vertex::new(Vec3::new(x, y, 0.0), Vec3::Z, uv, uv)
        };
        let v = [corner(-0.5, 0.5), corner(-0.5, -0.5), corner(0.5, -0.5), corner(0.5, 0.5)];
        let quad = r.create_mesh(&v, &[0, 1, 2, 0, 2, 3]).unwrap();
        let mut array = |size, rgba8: &[u8]| {
            let data = TextureData::Rgba8 { layers: 1, pixels: rgba8, generate_mips: false };
            let desc = TextureArrayDesc { width: size, height: size, data, srgb: true };
            r.create_texture_array(&desc).unwrap()
        };
        let texture = array(2, &[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255]);
        let white = array(1, &[255; 4]);
        let camera = Camera::perspective(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y, 1.0, r.aspect(), 0.1, 100.0);
        r.post.dither = 0.0;
        Self { r, quad, texture, white, camera, scopes: Scopes::default() }
    }

    fn material(&mut self, texture_array: TextureArrayHandle, base_color: [f32; 3]) -> MaterialHandle {
        let texture = Some(Texture { array: texture_array, layer: 0 });
        self.r.create_material(&MaterialDesc { texture, base_color, unlit: true, ..Default::default() }).unwrap()
    }

    fn at(&self, material: MaterialHandle, pos: Vec3, scale: f32) -> DrawItem {
        let transform = Mat4::from_translation(pos) * Mat4::from_scale(Vec3::splat(scale));
        DrawItem::new(self.quad, material, transform)
    }

    fn draw(&mut self, items: &[DrawItem]) -> FrameStats {
        let mut list = DrawList::with_capacity(items.len());
        items.iter().for_each(|&i| list.push(i).unwrap());
        assert_eq!(
            self.r
                .draw(SIZE, &self.camera, &Environment::default(), &list, &Layers::default(), &mut self.scopes)
                .unwrap(),
            Outcome::Presented
        );
        self.r.stats()
    }

    /// Pixel at a position given in 0..1 of the output.
    fn pixel(&mut self, x: f32, y: f32) -> [u8; 3] {
        let p = self.r.read_pixels().unwrap();
        let i = ((y * 720.0) as usize * 1280 + (x * 1280.0) as usize) * 4;
        [p[i], p[i + 1], p[i + 2]]
    }
}

fn code<T>(r: Result<T, EngineError>) -> &'static str {
    r.err().expect("must fail").info.code
}

/// The brightest channel, to be independent of the tone curve.
fn hue(p: [u8; 3]) -> &'static str {
    let on = p.map(|c| c > 120);
    match on {
        [true, false, false] => "red",
        [false, true, false] => "green",
        [false, false, true] => "blue",
        [true, true, true] => "white",
        _ => "other",
    }
}

#[test]
fn texture_is_upright_and_back_faces_are_culled() {
    let mut t = Test::new(16);
    let m = t.material(t.texture, [1.0; 3]);
    let quad = t.at(m, Vec3::new(0.0, 0.0, -3.0), 1.0);
    t.draw(&[quad]);
    assert_eq!(hue(t.pixel(0.45, 0.40)), "red", "top left");
    assert_eq!(hue(t.pixel(0.55, 0.40)), "green", "top right");
    assert_eq!(hue(t.pixel(0.45, 0.60)), "blue", "bottom left");
    assert_eq!(hue(t.pixel(0.55, 0.60)), "white", "bottom right");

    let turned = DrawItem { transform: quad.transform * Mat4::from_rotation_y(std::f32::consts::PI), ..quad };
    t.draw(&[turned]);
    assert_eq!(hue(t.pixel(0.45, 0.40)), "other", "back face must not show");
}

#[test]
fn nearest_surface_wins_in_any_submission_order() {
    let mut t = Test::new(16);
    let (red, green) = (t.material(t.white, RED), t.material(t.white, GREEN));
    let near = t.at(red, Vec3::new(0.0, 0.0, -2.0), 0.5);
    let far = t.at(green, Vec3::new(0.0, 0.0, -6.0), 6.0);
    for order in [[near, far], [far, near]] {
        t.draw(&order);
        assert_eq!(hue(t.pixel(0.5, 0.5)), "red");
        assert_eq!(hue(t.pixel(0.3, 0.5)), "green");
    }
}

#[test]
fn counts_cover_instancing_culling_stale_handles_and_overflow() {
    let mut t = Test::new(4);
    let (a, b) = (t.material(t.white, RED), t.material(t.white, GREEN));
    let v = |x, z| Vec3::new(x, 0.0, z);
    // Interleaved materials still become one draw each; one item is behind the camera.
    let mixed = [
        t.at(a, v(-1.0, -5.0), 1.0),
        t.at(b, v(0.0, -5.0), 1.0),
        t.at(a, v(1.0, -9.0), 1.0),
        t.at(b, v(0.0, 5.0), 1.0),
    ];
    let expected =
        FrameStats { submitted: 4, culled: 1, instances: 3, draw_calls: 2, triangles: 6, ..FrameStats::default() };
    assert_eq!(t.draw(&mixed), expected);

    let full = [t.at(a, v(0.0, -5.0), 1.0); 6];
    let s = t.draw(&full);
    assert_eq!((s.instances, s.rejected, s.draw_calls), (4, 2, 1));

    assert!(t.r.destroy_material(b).unwrap());
    assert!(!t.r.destroy_material(b).unwrap());
    let s = t.draw(&mixed);
    assert_eq!((s.instances, s.rejected), (2, 2));
    assert!(t.r.destroy_texture_array(t.white).unwrap());
    assert_eq!(t.draw(&mixed).rejected, 4);
    assert!(t.r.destroy_mesh(t.quad).unwrap());
    assert!(!t.r.destroy_mesh(t.quad).unwrap());
    assert_eq!(t.draw(&mixed).rejected, 4);
}

#[test]
fn mesh_memory_is_reused_after_destroy() {
    let config = RenderConfig { pipeline_cache: None, max_vertices: 3, max_indices: 3, ..RenderConfig::default() };
    let mut r = Renderer::headless((64, 64), &config).unwrap();
    let v = [Vertex::new(Vec3::ZERO, Vec3::Z, Vec2::ZERO, Vec2::ZERO); 4];
    assert_eq!(code(r.create_mesh(&v, &[0, 1, 2])), "E0400");
    for _ in 0..5 {
        let m = r.create_mesh(&v[..3], &[0, 1, 2]).unwrap();
        assert_eq!(code(r.create_mesh(&v[..3], &[0, 1, 2])), "E0400");
        assert!(r.destroy_mesh(m).unwrap());
    }
}

#[test]
fn bad_input_is_refused_with_its_code() {
    let mut t = Test::new(1);
    let v = [Vertex::new(Vec3::ZERO, Vec3::Z, Vec2::ZERO, Vec2::ZERO); 3];
    assert_eq!(code(t.r.create_mesh(&[], &[])), "E0401");
    assert_eq!(code(t.r.create_mesh(&v, &[0, 1])), "E0401");
    assert_eq!(code(t.r.create_mesh(&v, &[0, 1, 3])), "E0401");
    let desc = |width, pixels| {
        let data = TextureData::Rgba8 { layers: 1, pixels, generate_mips: true };
        TextureArrayDesc { width, height: 2, data, srgb: true }
    };
    assert_eq!(code(t.r.create_texture_array(&desc(2, &[0; 15]))), "E0402");
    assert_eq!(code(t.r.create_texture_array(&desc(2, &[0; 12]))), "E0402");
    assert_eq!(code(t.r.create_texture_array(&desc(0, &[]))), "E0402");
    let missing_layer = MaterialDesc { texture: Some(Texture { array: t.white, layer: 1 }), ..Default::default() };
    assert_eq!(code(t.r.create_material(&missing_layer)), "E0403");
    // Normal maps are data, not colors.
    let normal_map = Some(NormalMap { texture: Texture { array: t.white, layer: 0 }, strength: 1.0 });
    assert_eq!(code(t.r.create_material(&MaterialDesc { normal_map, ..Default::default() })), "E0403");
    assert_eq!(code(t.r.read_pixels()), "E0406");
    let m = t.material(t.white, RED);
    let item = t.at(m, Vec3::ZERO, 1.0);
    assert_eq!(code(DrawList::with_capacity(0).push(item)), "E0404");
}

#[test]
fn sample_scene_is_deterministic_quantized_and_allocation_free() {
    let config = RenderConfig { pipeline_cache: None, ..RenderConfig::default() };
    let render = || {
        let mut r = Renderer::headless(SIZE, &config).unwrap();
        let scene = SampleScene::build(&mut r).unwrap();
        let mut draws = DrawList::with_capacity(SampleScene::MAX_DRAWS);
        let mut scopes = Scopes::default();
        for frame in 0..5 {
            section_begin();
            scene.populate(frame, &mut draws).unwrap();
            r.draw(SIZE, &scene.camera, &Environment::default(), &draws, &Layers::default(), &mut scopes).unwrap();
            assert_eq!(section_end(), 0, "allocation in frame {frame}");
        }
        assert_eq!(r.late_pipelines(), 0);
        r.read_pixels().unwrap()
    };
    let pixels = render();
    assert!(pixels == render(), "same scene, same pixels");
    // 32 levels per channel, and square 3x3 blocks at 720p.
    let row = |y: usize| &pixels[y * 1280 * 4..(y + 1) * 1280 * 4];
    for y in 0..720 {
        assert!(row(y) == row(y / 3 * 3), "row {y} differs inside its block");
        for (x, p) in row(y).as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(p[..], row(y)[x / 3 * 3 * 4..][..4], "column {x} differs inside its block");
            for &c in &p[..3] {
                let level = f32::from(c) / 255.0 * 31.0;
                assert!((level - level.round()).abs() < 0.07, "{c} is not one of 32 levels");
            }
        }
    }
}

#[test]
fn output_resize_zero_size_and_letterbox() {
    let mut t = Test::new(16);
    let m = t.material(t.white, [1.0; 3]);
    let mut list = DrawList::with_capacity(1);
    list.push(t.at(m, Vec3::new(0.0, 0.0, -1.0), 9.0)).unwrap();
    for size in [(640, 480), (1, 1), (0, 480), (640, 0), (1920, 1080), (960, 720)] {
        let outcome =
            t.r.draw(size, &t.camera, &Environment::default(), &list, &Layers::default(), &mut t.scopes).unwrap();
        let zero = size.0 == 0 || size.1 == 0;
        assert_eq!(outcome, if zero { Outcome::Skipped } else { Outcome::Presented });
        if !zero {
            assert_eq!(t.r.output_size(), size);
        }
    }
    // 960x720 is 4:3: the 2x image is 854x480 with bars all around.
    let p = t.r.read_pixels().unwrap();
    let lit = |x: usize, y: usize| p[(y * 960 + x) * 4] > 0;
    assert!(lit(53, 120) && lit(906, 599));
    assert!(!lit(52, 120) && !lit(907, 599) && !lit(480, 119) && !lit(480, 600));
    assert_eq!(validation_messages(), 0);
}

#[test]
fn mirrored_objects_show_their_front_and_double_sided_ones_both_sides() {
    let mut t = Test::new(16);
    let m = t.material(t.texture, [1.0; 3]);
    let quad = t.at(m, Vec3::new(0.0, 0.0, -3.0), 1.0);
    let with = |item: DrawItem, m: Mat4| DrawItem { transform: item.transform * m, ..item };
    t.draw(&[with(quad, Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)))]);
    // Left and right trade places, and the front is still the front.
    assert_eq!(hue(t.pixel(0.45, 0.40)), "green");
    assert_eq!(hue(t.pixel(0.55, 0.40)), "red");

    let texture = Some(Texture { array: t.texture, layer: 0 });
    let desc = MaterialDesc { texture, unlit: true, double_sided: true, ..Default::default() };
    let both = t.r.create_material(&desc).unwrap();
    let turned = Mat4::from_rotation_y(std::f32::consts::PI);
    t.draw(&[with(DrawItem { material: both, ..quad }, turned)]);
    assert_eq!(hue(t.pixel(0.45, 0.40)), "green", "seen from behind");
}

#[test]
fn block_textures_show_their_colors_and_wrong_sizes_name_the_mip() {
    let mut t = Test::new(16);
    // One solid block each: color endpoints (565) and 16 two-bit indices.
    let red = [0x00, 0xF8, 0x00, 0xF8, 0, 0, 0, 0];
    let green = [0xE0, 0x07, 0xE0, 0x07, 0, 0, 0, 0];
    // 8x8 with 4 mips: 4 + 1 + 1 + 1 blocks. Green in the largest only, to see which mip is drawn.
    let chain = [green.repeat(4), red.repeat(3)].concat();
    let array = |t: &mut Test, format, mips, srgb, layers: &[&[u8]]| {
        let data = TextureData::Blocks { format, mips, layers };
        t.r.create_texture_array(&TextureArrayDesc { width: 8, height: 8, data, srgb })
    };
    let bc1 = array(&mut t, BlockFormat::Bc1, 4, true, &[&chain, &red.repeat(7)]).unwrap();
    for (layer, z, expected) in [(0, -2.0, "green"), (0, -90.0, "red"), (1, -2.0, "red")] {
        let texture = Some(Texture { array: bc1, layer });
        let m = t.r.create_material(&MaterialDesc { texture, unlit: true, ..Default::default() }).unwrap();
        // The far one covers 2 pixels per 8 texels.
        let item = t.at(m, Vec3::new(0.0, 0.0, z), if z < -50.0 { 0.9 } else { 1.0 });
        t.draw(&[item]);
        assert_eq!(hue(t.pixel(0.5, 0.5)), expected, "layer {layer} at {z}");
    }

    // BC3: left blocks opaque, right blocks transparent.
    let (solid, clear) = ([255, 255, 0, 0, 0, 0, 0, 0], [0u8; 8]);
    let row = [solid, red, clear, red].concat();
    let bc3 = array(&mut t, BlockFormat::Bc3, 1, true, &[&row.repeat(2)]).unwrap();
    let texture = Some(Texture { array: bc3, layer: 0 });
    let desc = MaterialDesc { texture, alpha_cutoff: Some(0.5), unlit: true, ..Default::default() };
    let m = t.r.create_material(&desc).unwrap();
    let item = t.at(m, Vec3::new(0.0, 0.0, -2.0), 1.0);
    t.draw(&[item]);
    assert_eq!((hue(t.pixel(0.45, 0.5)), hue(t.pixel(0.55, 0.5))), ("red", "other"));

    let short = &chain[..chain.len() - 8];
    let e = array(&mut t, BlockFormat::Bc1, 4, true, &[&chain, short]).unwrap_err();
    assert_eq!((e.info.code, e.measured.as_str()), ("E0402", "layer 1: 0 bytes left for mip 3"));
    let long = [chain.as_slice(), &red].concat();
    assert_eq!(code(array(&mut t, BlockFormat::Bc1, 4, true, &[&long])), "E0402");
    assert_eq!(code(array(&mut t, BlockFormat::Bc1, 5, true, &[&long])), "E0402");
    assert_eq!(code(array(&mut t, BlockFormat::Bc5, 1, true, &[&[0; 64]])), "E0402");
    assert_eq!(code(array(&mut t, BlockFormat::Bc5, 1, false, &[])), "E0402");
}
