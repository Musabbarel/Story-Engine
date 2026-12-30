//! Walk around the winter lake: the sample scene of `winter_lake` on the first-person kit (`story_engine::fps`).
//! Run: cargo run --release -p story-engine-pack --example lake_walk
//! Own flags, before or after those of the kit: `--render WxH|native` (default native), `--aa`, `--no-mirror`,
//! `--view X,Z,YAW,PITCH` (start there; metres and degrees). Resolution and edge smoothing are fixed when the
//! renderer starts, so they are flags, not keys.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use glam::{Mat4, Quat, Vec3, vec3};
use story_engine::anim::{Character, Palette, Player, Update};
use story_engine::core::error::EngineError;
use story_engine::core::event::EventQueue;
use story_engine::core::input::{ActionMap, StepInput};
use story_engine::core::measure::{CountingAlloc, Scopes};
use story_engine::core::pool::WhenFull;
use story_engine::fps::level::{fail, node_pose};
use story_engine::fps::{About, FirstPerson, Pad, Walker, camera, run_with};
use story_engine::package::Package;
use story_engine::particles::{Batches, Effect, Instance, Particles};
use story_engine::physics::{Bodies, BodiesConfig, Collider, Pose, Shape, StaticWorld, Triangle};
use story_engine::render::*;
use story_engine::ui::{Align, DEFAULT_FONT, Font, Rect, Size, Ui, WHITE};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const BINDINGS: &str = r#"(
    actions: { "jump": [Key(Space), Pad(South)], "run": [Key(ShiftLeft), Pad(LeftThumb)],
        "crouch": [Key(ControlLeft), Key(KeyC), Pad(East)], "mirror": [Key(KeyM), Pad(North)],
        "reset": [Key(F5), Pad(Select)], "pause": [Key(Escape), Pad(Start)] },
    axes: { "move_x": [Keys(neg: KeyA, pos: KeyD), Pad(axis: LeftStickX)],
        "move_y": [Keys(neg: KeyS, pos: KeyW), Pad(axis: LeftStickY)],
        "look_x": [MouseX()], "look_y": [MouseY()],
        "stick_x": [Pad(axis: RightStickX)], "stick_y": [Pad(axis: RightStickY)] },
)"#;
const MODELS: [&str; 4] = ["lake", "fallen", "kneeling", "seated"];
/// Feet position and turn of the three people, in the order of `MODELS[1..]`.
const PEOPLE: [(Vec3, f32); 3] =
    [(vec3(0.26, 0.0, 0.48), -0.72), (vec3(1.68, 0.0, -0.04), -1.35), (vec3(-1.58, 0.0, -0.48), 0.35)];
const START: [f32; 4] = [0.0, 4.5, 0.0, -12.0];
/// The player stays in this rectangle (x, z): where there are ice, shore and trees to see.
const AREA: [(f32, f32); 2] = [(-15.0, 15.0), (-19.0, 10.0)];
const ICE: Mirror = Mirror { reflectance: 0.12, roughness: 0.04, distortion: 0.0 };
const FOV: f32 = 1.05;
/// Small dry flakes around the eye: `effects/snow.ron` is too coarse to stand in.
const SNOW: &str = "(emission: Burst(900), shape: Weather((7.,4.,7.)), direction: (0.,-1.,0.), life: (6.,10.), \
    speed: (0.4,0.9), curl: 0.35, wind: (0.06,0.,0.), layer: 1, priority: 0, fade: (4.,9.), \
    size: [(0.,0.018),(1.,0.028)], colour: [(0.,(0.84,0.92,1.,0.8))])";

/// The package of a sample model, packed again only when the GLB is newer.
fn packed(name: &str) -> Result<PathBuf, EngineError> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("pack is in the workspace");
    let glb = root.join(format!("sample/winter_lake/{name}.glb"));
    let dir = root.join("target/lake_walk");
    let pak = dir.join(format!("{name}.pak"));
    let time = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
    if time(&pak).is_none_or(|t| Some(t) < time(&glb)) {
        std::fs::create_dir_all(&dir).map_err(|e| fail(name, e.to_string(), "a writable target folder"))?;
        let report = story_engine_pack::pack(&glb, &pak);
        if !report.ok() {
            return Err(fail(name, report.to_string(), "a model that packs"));
        }
    }
    Ok(pak)
}

/// Ice, shore, bench, trunks, people and the walls around them.
fn statics(lake: &Package) -> Result<StaticWorld, EngineError> {
    let mut triangles = Vec::new();
    let mut solids = Vec::new();
    let mut solid = |half: Vec3, at: Vec3| -> Result<(), EngineError> {
        solids.push(Collider::new(solids.len() as u32, Shape::cuboid(half)?, Pose::at(at)));
        Ok(())
    };
    let [(x0, x1), (z0, z1)] = AREA;
    let (mid, half) = (vec3((x0 + x1) / 2.0, 0.0, (z0 + z1) / 2.0), vec3((x1 - x0) / 2.0, 0.0, (z1 - z0) / 2.0));
    solid(vec3(half.x + 1.0, 0.5, half.z + 1.0), mid - Vec3::Y * 0.5)?;
    for x in [x0 - 0.5, x1 + 0.5] {
        solid(vec3(0.5, 3.0, half.z + 1.0), vec3(x, 3.0, mid.z))?;
    }
    for z in [z0 - 0.5, z1 + 0.5] {
        solid(vec3(half.x + 1.0, 3.0, 0.5), vec3(mid.x, 3.0, z))?;
    }
    solid(vec3(1.06, 0.24, 0.34), vec3(-1.66, 0.24, -0.55))?;
    for (at, _) in PEOPLE {
        solid(vec3(0.32, 0.6, 0.32), at + Vec3::Y * 0.6)?;
    }
    for (i, node) in lake.nodes.iter().enumerate() {
        let name = lake.name(node.name);
        let (world, pose, scale) = node_pose(lake, i as u32);
        if name.starts_with("tree") {
            solid(vec3(0.11, 1.5, 0.11) * vec3(scale.x, 1.0, scale.z), pose.position() + Vec3::Y * 1.5)?;
        } else if name == "shore" {
            for instance in lake.instances.iter().filter(|n| n.node == i as u32 && n.flags & 2 == 0) {
                let mesh = &lake.meshes[instance.mesh as usize];
                let points = lake.mesh_vertices(mesh);
                for t in lake.mesh_indices(mesh).as_chunks::<3>().0 {
                    let [a, b, c] = t.map(|i| world.transform_point3(points[i as usize].pos.into()));
                    triangles.push(Triangle::new(a, b, c));
                }
            }
        }
    }
    Ok(StaticWorld::build(&triangles, &solids))
}

/// Everything that moves in a step, without a renderer.
struct Player3d {
    statics: StaticWorld,
    bodies: Bodies,
    walker: Walker,
    start: [f32; 4],
}

impl Player3d {
    fn new(lake: &Package, start: [f32; 4]) -> Result<Self, EngineError> {
        let mut bodies = Bodies::new(BodiesConfig::default());
        let walker = Self::walker(start, &mut bodies)?;
        Ok(Self { statics: statics(lake)?, bodies, walker, start })
    }

    fn walker([x, z, yaw, pitch]: [f32; 4], bodies: &mut Bodies) -> Result<Walker, EngineError> {
        // Above the shore, so that a start there falls onto it.
        let mut walker = Walker::new(vec3(x, 0.9, z), 2.6, 4.5, bodies)?;
        walker.turn(yaw.to_radians(), pitch.to_radians());
        Ok(walker)
    }

    fn step(&mut self, pad: Pad) {
        if pad.pressed("reset") {
            self.bodies = Bodies::new(BodiesConfig::default());
            self.walker = Self::walker(self.start, &mut self.bodies).expect("it was built once");
        }
        self.walker.look(pad);
        self.walker.walk(pad, &self.statics, &mut self.bodies);
    }
}

struct Loaded {
    levels: Vec<Level>,
    /// The three people; `Player` holds the clip.
    people: Vec<Player>,
    ice: MaterialHandle,
}

struct Lake {
    map: ActionMap,
    packages: [PathBuf; 4],
    player: Player3d,
    mirror: bool,
    /// What the ice was last set to.
    shown: Option<bool>,
    loaded: Option<Loaded>,
    arrived: Vec<Level>,
    events: EventQueue<story_engine::anim::AnimEvent>,
    snow: Particles<'static>,
    snowfall: story_engine::particles::Id<'static>,
    flakes: (Vec<Instance>, Vec<Instance>),
    sprites: Option<TextureArrayHandle>,
    ui: Ui<'static>,
    ui_size: (u32, u32),
    draws: DrawList,
    env: Environment,
    camera: Option<Camera>,
    gpu_ms: f64,
    /// The runner reads the GPU times itself for its report without a window.
    headless: bool,
    info: String,
}

fn evening() -> Environment {
    Environment {
        sky: Some(Sky {
            zenith: vec3(0.09, 0.17, 0.46),
            horizon: vec3(0.68, 0.51, 0.61),
            stars: 0.2,
            texture: None,
            moon: Some(Moon { direction: vec3(-0.23, 0.12, -1.0), color: vec3(2.0, 1.55, 0.91), radius: 0.034 }),
        }),
        fog: Some(Fog { density: 0.009, falloff: 0.06, height: 0.0 }),
        ambient_sky: vec3(0.24, 0.32, 0.56),
        ambient_ground: vec3(0.09, 0.13, 0.25),
        sun: Some(Sun { direction: vec3(-0.74, 0.38, 0.58), color: vec3(1.14, 0.73, 0.44) }),
        shadow: Some(Shadow::Sun { radius: 12.0, strength: 0.87 }),
        ..Default::default()
    }
}

/// A soft and a round dot: layers 0 and 1 of the snow effect.
fn sprites(renderer: &mut Renderer) -> Result<TextureArrayHandle, EngineError> {
    const SIDE: u32 = 16;
    let mut pixels = Vec::new();
    for layer in 0..2 {
        for i in 0..SIDE * SIDE {
            let p = vec3((i % SIDE) as f32 + 0.5, (i / SIDE) as f32 + 0.5, 0.0) / SIDE as f32 * 2.0;
            let round = (1.0 - (p - vec3(1.0, 1.0, 0.0)).length_squared()).max(0.0);
            let alpha = if layer == 0 { round * round } else { round.sqrt() };
            pixels.extend([255, 255, 255, (alpha * 255.0) as u8]);
        }
    }
    renderer.create_texture_array(&TextureArrayDesc {
        width: SIDE,
        height: SIDE,
        srgb: true,
        data: TextureData::Rgba8 { layers: 2, pixels: &pixels, generate_mips: true },
    })
}

impl Lake {
    fn new(start: [f32; 4], mirror: bool, headless: bool, info: String) -> Result<Lake, Vec<EngineError>> {
        let one = |e| vec![e];
        let mut packages: [PathBuf; 4] = Default::default();
        for (path, name) in packages.iter_mut().zip(MODELS) {
            *path = packed(name).map_err(one)?;
        }
        let lake = Package::load(&packages[0]).map_err(one)?;
        let font = Font::load(DEFAULT_FONT, 1080, false).map_err(one)?;
        let effect = Effect::parse("snowfall", SNOW)?;
        let mut snow = Particles::default();
        let snowfall = snow
            .start(std::sync::Arc::new(effect), Vec3::ZERO, 7)
            .ok_or_else(|| vec![fail("snow", "no free emitter", "one emitter")])?;
        Ok(Lake {
            map: ActionMap::from_ron_str(BINDINGS, "input.ron").map_err(one)?,
            player: Player3d::new(&lake, start).map_err(one)?,
            packages,
            mirror,
            shown: None,
            loaded: None,
            arrived: Vec::with_capacity(4),
            events: EventQueue::new(8, WhenFull::RecycleOldest),
            snow,
            snowfall,
            flakes: (Vec::with_capacity(4096), Vec::with_capacity(4096)),
            sprites: None,
            ui: Ui::new(font, 1920, 4096),
            ui_size: (0, 0),
            draws: DrawList::with_capacity(1024),
            env: evening(),
            camera: None,
            gpu_ms: 0.0,
            headless,
            info,
        })
    }

    /// Takes the levels as they arrive, in the order they were asked for.
    fn collect(&mut self, renderer: &mut Renderer) -> Result<(), EngineError> {
        if self.loaded.is_some() {
            return Ok(());
        }
        while let Some(level) = renderer.take_level() {
            self.arrived.push(level?);
        }
        if self.arrived.len() < MODELS.len() {
            return Ok(());
        }
        let levels = std::mem::take(&mut self.arrived);
        let mut people = Vec::new();
        for (i, level) in levels[1..].iter().enumerate() {
            let skin = level.skins.first().ok_or_else(|| fail(MODELS[i + 1], "no skin", "a skinned person"))?;
            let clip = level.package.clip(0, skin)?;
            let idle = Character::parse("skater", r#"(actions:[(name:"idle",clip:"idle")])"#, &[("idle", &clip)], &[])
                .map_err(|mut e| e.remove(0))?;
            let mut player = Player::new(i as u32, idle.action("idle").expect("defined above"));
            // Not all three in step.
            player.seek(0.72 + i as f64 * 0.9);
            people.push(player);
        }
        let lake = &levels[0];
        let ice = lake.package.materials.iter().position(|m| lake.package.name(m.name) == "ice");
        let ice = lake.materials[ice.ok_or_else(|| fail("lake", "no material `ice`", "the sample lake"))?];
        self.loaded = Some(Loaded { levels, people, ice });
        Ok(())
    }

    fn fill(&mut self, alpha: f32) -> Result<(), EngineError> {
        let Some(loaded) = &self.loaded else { return Ok(()) };
        for item in &loaded.levels[0].items {
            self.draws.push(DrawItem { casts_shadow: true, ..*item })?;
        }
        let mut palette = Palette::default();
        for ((level, player), (at, turn)) in loaded.levels[1..].iter().zip(&loaded.people).zip(PEOPLE) {
            player.render(alpha, &mut palette);
            let pose = Some(self.draws.push_pose(&palette)?);
            let place = Mat4::from_rotation_translation(Quat::from_rotation_y(turn + std::f32::consts::PI), at);
            for item in &level.items {
                self.draws.push(DrawItem { pose, transform: place * item.transform, casts_shadow: true, ..*item })?;
            }
        }
        for (x, z, radius) in [
            (-2.43, -0.55, 0.46),
            (-0.91, -0.55, 0.46),
            (-1.58, -0.3, 0.75),
            (0.26, 0.48, 0.76),
            (-0.27, 1.04, 0.43),
            (1.56, 0.0, 0.7),
        ] {
            let blob = BlobShadow { position: vec3(x, 0.003, z), normal: Vec3::Y, radius, strength: 0.68 };
            self.draws.push_blob(blob)?;
        }
        Ok(())
    }

    fn hud(&mut self, fps: u32) {
        self.ui.clear();
        let on = if self.mirror { "M: ayna açık" } else { "M: ayna kapalı" };
        let keys = [
            ("Yürü", "WASD, fare"),
            ("Koş / zıpla / eğil", "Shift / Boşluk / C"),
            (on, "M"),
            ("Başa dön", "F5"),
            ("Duraklat", "Esc"),
        ];
        self.ui.keys("Tuşlar", &keys);
        let mut buffer = [0u8; 96];
        let mut out = &mut buffer[..];
        // Without a window the report has the GPU times.
        let _ = match self.headless {
            true => write!(out, "{}", self.info),
            false => write!(out, "{fps} FPS   GPU {:.1} ms   {}", self.gpu_ms, self.info),
        };
        let written = 96 - out.len();
        let safe = self.ui.safe();
        let line = Rect(safe.0, safe.1 + safe.3 - 40.0, safe.2, 40.0);
        let text = std::str::from_utf8(&buffer[..written]).unwrap_or("");
        self.ui.text(line, text, Size::Body, Align::Left, WHITE);
    }
}

impl FirstPerson for Lake {
    fn action_map(&self) -> &ActionMap {
        &self.map
    }

    fn step(&mut self, input: &StepInput) {
        let pad = Pad { map: &self.map, input: *input };
        self.mirror ^= pad.pressed("mirror");
        self.player.step(pad);
        if let Some(loaded) = &mut self.loaded {
            for person in &mut loaded.people {
                person.step(Update::Full, &mut self.events);
            }
        }
        let eye = self.player.walker.eye();
        self.snow.follow(self.snowfall, eye);
        self.snow.step(eye);
    }

    fn text(&self, key: &str) -> &str {
        match key {
            "menu.title" => "Duraklatıldı",
            "menu.continue" => "Devam",
            "menu.reset" => "Başa dön",
            "menu.volume" => "Ses",
            "menu.sensitivity" => "Fare hızı",
            "menu.invert" => "Ters bakış",
            "menu.dither" => "Titreme deseni",
            "menu.fullscreen" => "Tam ekran",
            "menu.quit" => "Çıkış",
            "menu.frame_limit" => "Kare sınırı",
            "menu.crouch_toggle" => "Eğilme kilidi",
            "menu.camera_dip" => "Kamera sarsıntısı",
            "menu.loading" => "Yükleniyor",
            _ => "?",
        }
    }

    fn position(&self) -> Vec3 {
        self.player.walker.player.position
    }

    fn set_save_dir(&mut self, _: &Path) -> Result<(), EngineError> {
        Ok(())
    }

    fn set_camera_effects(&mut self, _: bool) {}

    fn open_audio(&mut self, _: &story_engine::audio::Audio) {}

    fn sounds(&mut self, _: &mut story_engine::audio::Audio) {}

    fn load(&mut self, renderer: &mut Renderer) -> Result<(), EngineError> {
        for path in &self.packages {
            renderer.load_level(path)?;
        }
        self.sprites = Some(sprites(renderer)?);
        Ok(())
    }

    fn ready(&self) -> bool {
        self.loaded.is_some()
    }

    fn ui(&mut self) -> &mut Ui<'static> {
        &mut self.ui
    }

    fn prepare(&mut self, renderer: &mut Renderer, size: (u32, u32), alpha: f32) -> Result<(), EngineError> {
        self.collect(renderer)?;
        if size != self.ui_size && size.0 > 0 && size.1 > 0 {
            self.ui = Ui::new(Font::load(DEFAULT_FONT, size.1, false)?, size.0, 4096);
            renderer.set_ui_textures(&self.ui.font, &[])?;
            self.ui_size = size;
        }
        if let Some(loaded) = &self.loaded
            && self.shown != Some(self.mirror)
        {
            renderer.set_mirror(loaded.ice, self.mirror.then_some(ICE))?;
            self.shown = Some(self.mirror);
        }
        self.draws.clear();
        self.env.time += 1.0 / 60.0;
        self.fill(alpha)?;
        let walker = &self.player.walker;
        let eye = walker.eye_between(alpha);
        let view = camera::camera(eye, walker.view(), FOV, renderer.aspect(), 150.0);
        let batches = self.snow.pack(&view, alpha);
        self.flakes.0.clear();
        self.flakes.0.extend_from_slice(batches.alpha);
        self.flakes.1.clear();
        self.flakes.1.extend_from_slice(batches.additive);
        self.camera = Some(view);
        Ok(())
    }

    fn present(
        &mut self,
        renderer: &mut Renderer,
        size: (u32, u32),
        hud_fps: Option<u32>,
        scopes: &mut Scopes,
    ) -> Result<Outcome, EngineError> {
        if !self.headless
            && let Some(times) = renderer.take_gpu_times()
        {
            self.gpu_ms += (times.total_ms - self.gpu_ms) * 0.05;
        }
        if let Some(fps) = hud_fps {
            self.hud(fps);
        }
        let Some(camera) = &self.camera else { return Ok(Outcome::Skipped) };
        let batches = Batches { alpha: &self.flakes.0, additive: &self.flakes.1 };
        let layers = Layers {
            ui: Some(&self.ui),
            particles: self.sprites.map(|sprites| ParticleLayer { batches: &batches, sprites }),
        };
        renderer.draw_layers(size, camera, &self.env, &self.draws, &layers, scopes)
    }
}

struct Own {
    render: Option<(u32, u32)>,
    anti_alias: bool,
    mirror: bool,
    view: [f32; 4],
}

/// Takes this program's flags; the rest is for the kit.
fn own_flags(args: impl Iterator<Item = String>) -> Result<(Own, Vec<String>), EngineError> {
    let mut own = Own { render: None, anti_alias: false, mirror: true, view: START };
    let mut rest = Vec::new();
    let mut args = args;
    while let Some(a) = args.next() {
        let bad = |got: &str, usage: &str| {
            EngineError::new(story_engine::core::error::BAD_VALUE, &a, format!("`{got}`"), usage)
        };
        match a.as_str() {
            "--aa" => own.anti_alias = true,
            "--no-mirror" => own.mirror = false,
            "--render" => {
                let v = args.next().unwrap_or_default();
                let size = v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                own.render = size.filter(|&(w, h)| w > 0 && h > 0);
                if own.render.is_none() && v != "native" {
                    return Err(bad(&v, "WxH or native"));
                }
            }
            "--view" => {
                let v = args.next().unwrap_or_default();
                let numbers: Vec<f32> = v.split(',').filter_map(|n| n.parse().ok()).collect();
                own.view = numbers.try_into().map_err(|_| bad(&v, "X,Z,YAW,PITCH"))?;
            }
            _ => rest.push(a),
        }
    }
    Ok((own, rest))
}

fn main() -> ExitCode {
    let (own, rest) = match own_flags(std::env::args().skip(1)) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let mut render = RenderConfig {
        native: own.render.is_none(),
        anti_alias: own.anti_alias,
        smooth_textures: true,
        mirror_scale: 0.5,
        shadow_size: 2048,
        ..Default::default()
    };
    render.internal_size = own.render.unwrap_or(render.internal_size);
    let size = own.render.map_or_else(|| "native".to_owned(), |(w, h)| format!("{w}x{h}"));
    let info = format!("{size}{}", if own.anti_alias { " + AA" } else { "" });
    let headless = rest.iter().any(|a| a == "--headless");
    let about = About { binary: "lake_walk", title: "Kış gölü", game_id: "lake-walk", version: "0.1", render };
    run_with(about, rest.into_iter(), || Lake::new(own.view, own.mirror, headless, info))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Holds "forward" from `start` for `seconds` and gives the feet at the end.
    fn walk(start: [f32; 4], seconds: u32) -> Vec3 {
        let lake = Package::load(&packed("lake").unwrap()).unwrap();
        let map = ActionMap::from_ron_str(BINDINGS, "input.ron").unwrap();
        let mut player = Player3d::new(&lake, start).unwrap();
        let mut input = story_engine::core::input::InputSampler::new(map.clone());
        let key = story_engine::core::input::Key::KeyW;
        input.apply(story_engine::core::input::RawEvent::Key { key, down: true });
        for _ in 0..seconds * 60 {
            player.step(Pad { map: &map, input: input.sample() });
        }
        player.walker.player.position
    }

    #[test]
    fn the_player_stays_on_the_ground_in_the_scene() {
        for yaw in [0.0, 90.0, 180.0, 270.0] {
            let at = walk([5.0, 5.0, yaw, 0.0], 12);
            let [(x0, x1), (z0, z1)] = AREA;
            assert!(at.x > x0 && at.x < x1 && at.z > z0 && at.z < z1 && at.y > -0.05, "{yaw}: {at}");
        }
    }

    #[test]
    fn the_shore_is_climbed_and_the_bench_is_not_passed() {
        let shore = walk([6.0, 0.0, 0.0, 0.0], 3);
        assert!(shore.z < -6.0 && shore.y > 0.2, "{shore}");
        let bench = walk([-2.3, 3.0, 0.0, 0.0], 4);
        assert!(bench.z > -0.3, "{bench}");
    }

    #[test]
    fn own_flags_are_taken_and_the_rest_kept() {
        let args = ["--headless", "--render", "854x480", "--view", "1,2,3,4", "--no-mirror"];
        let (own, rest) = own_flags(args.into_iter().map(String::from)).unwrap();
        assert_eq!((own.render, own.mirror, own.view), (Some((854, 480)), false, [1.0, 2.0, 3.0, 4.0]));
        assert_eq!(rest, ["--headless"]);
        assert!(own_flags(["--render", "big"].into_iter().map(String::from)).is_err());
    }
}
