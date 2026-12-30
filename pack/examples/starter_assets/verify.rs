use glam::{Vec2, Vec3, vec3};
use std::{fs, path::Path};
use story_engine::{
    core::{
        event::EventQueue,
        measure::{self, Scopes},
        pool::WhenFull,
    },
    fps::{LevelView, level},
    physics::{
        Bodies, BodiesConfig, Character, CharacterConfig, CharacterInput, Layers, Overlap, Pose, Radians, Scene, Shape,
    },
    render::{self, Camera, DrawList, Environment, RenderConfig, Renderer, Shadow, Sky, Sun},
};
use story_engine_pack::{bake, build};
type Result = std::result::Result<(), Box<dyn std::error::Error>>;

#[global_allocator]
static COUNT: measure::CountingAlloc = measure::CountingAlloc;

#[test]
fn through_door() -> Result {
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../sample/starter/level.glb"))
}
pub fn walk(path: &Path) -> Result {
    let (pkg, report) = build(path, false);
    assert!(report.ok() && report.warnings.is_empty(), "{report}");
    let p = pkg.unwrap();
    let world = level::statics(&p, Layers::DEFAULT)?;
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let (_fractures, nodes) = level::breakables(&p, &mut bodies, 128)?;
    assert_eq!(nodes.len(), 2);
    for name in ["window", "crate"] {
        assert!(nodes.contains(&level::spawn(&p, name)?.node))
    }
    for name in ["item_cup", "item_pistol", "item_grenade", "item_sword"] {
        level::prop(&p, &mut bodies, name, 400.)?;
    }
    let (_, hinge) = level::door(&p, &mut bodies, "door", Radians::from_degrees(95.))?;
    let (feet, yaw) = level::spawn_pose(&p, "player")?;
    assert_eq!(yaw, 0.);
    let config = CharacterConfig::default();
    let capsule = Shape::capsule(config.radius, config.height)?;
    let scene = Scene { world: &world, moving: bodies.colliders() };
    let mut previous = None;
    for name in ["player", "guard", "route_01", "route_02", "route_03", "route_04", "guard"] {
        let at = level::spawn_pose(&p, name)?.0 + Vec3::Y * (config.height * 0.5 + 0.001);
        assert_eq!(scene.overlap(&capsule, Pose::at(at), Layers::ALL, &mut [Overlap::NONE]), 0, "{name}");
        if let Some(start) = previous {
            let delta: Vec3 = at - start;
            assert!(
                scene.sweep(&capsule, Pose::at(start), delta.normalize(), delta.length(), Layers::ALL).is_none(),
                "route blocked before {name}"
            );
        }
        if name != "player" {
            previous = Some(at);
        }
    }
    let mut player = Character::new(CharacterConfig::default(), feet, &mut bodies)?;
    let mut guard = Character::new(CharacterConfig::default(), level::spawn_pose(&p, "guard")?.0, &mut bodies)?;
    measure::section_begin();
    for tick in 0..350 {
        level::drive_door(&mut bodies, hinge, tick >= 150);
        bodies.step(&world, &mut impacts);
        for _ in impacts.drain() {}
        guard.step(&world, &mut bodies, CharacterInput::default());
        player.step(&world, &mut bodies, CharacterInput { walk: Vec2::NEG_Y, ..Default::default() });
        if tick == 149 {
            assert!((-2.7..-2.45).contains(&player.position.z), "closed {:?}", player.position)
        }
    }
    let allocations = measure::section_end();
    println!(
        "{} static colliders, {} breakables, feet {}, {allocations} allocations",
        p.colliders.len(),
        nodes.len(),
        player.position
    );
    assert_eq!(allocations, 0);
    assert!(player.ground().is_some() && (-8.6..-8.45).contains(&player.position.z));
    Ok(())
}
pub fn shots(path: &Path, dir: &Path) -> Result {
    fs::create_dir_all(dir)?;
    let settings = bake::Settings { threads: 3, sky: vec3(0.44, 0.54, 0.72), samples: 16, ..bake::Settings::preview() };
    let (p, r) = bake::build(path, settings, None);
    assert!(r.ok() && r.warnings.is_empty(), "{r}");
    let p = p.unwrap();
    let (feet, _) = level::spawn_pose(&p, "player")?;
    let pak = Path::new("target/starter.pak");
    fs::create_dir_all("target")?;
    p.save(pak)?;
    let size = (960, 540);
    let mut renderer = Renderer::headless(
        size,
        &RenderConfig { native: true, anti_alias: true, pipeline_cache: None, ..Default::default() },
    )?;
    let validation = renderer.validation();
    renderer.load_level(pak)?;
    let mut env = Environment {
        sun: Some(Sun { direction: vec3(-0.65, 1., 0.55), color: vec3(1.2, 1.04, 0.78) }),
        shadow: Some(Shadow::Sun { radius: 24., strength: 0.9 }),
        sky: Some(Sky {
            zenith: vec3(0.15, 0.43, 0.88),
            horizon: vec3(0.93, 0.85, 0.68),
            texture: None,
            stars: 0.,
            moon: None,
        }),
        ..Default::default()
    };
    let mut draws = DrawList::with_capacity(1024);
    let mut scopes = Scopes::default();
    let eye = feet + Vec3::Y * 1.62;
    for (name, from, to) in [
        ("player", eye, eye - Vec3::Z),
        ("room", vec3(-1.76, 1.62, -3.55), vec3(0.65, 1., -6.5)),
        ("above", vec3(0., 25., 10.), Vec3::ZERO),
    ] {
        let camera = Camera::perspective(from, to, Vec3::Y, 65f32.to_radians(), renderer.aspect(), 0.05, 100.);
        if name == "player" {
            let start = std::time::Instant::now();
            let loaded = loop {
                if let Some(l) = renderer.take_level() {
                    break l?;
                }
                assert!(start.elapsed().as_secs() < 60);
                renderer.draw(size, &camera, &env, &draws, &render::Layers::default(), &mut scopes)?;
            };
            let view = LevelView::new(loaded, |_| false);
            view.light(&mut env);
            view.fixed(&mut draws)?;
        }
        renderer.draw(size, &camera, &env, &draws, &render::Layers::default(), &mut scopes)?;
        renderer.save_png(&dir.join(format!("starter-{name}.png")))?;
    }
    drop(renderer);
    println!("Vulkan validation {validation}, {} messages", render::validation_messages());
    assert_eq!(render::validation_messages(), 0);
    Ok(())
}
