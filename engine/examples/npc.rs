//! NPC example: four people on a small street. Writes a top-down plot of their paths.
//! Run: cargo run --release -p angine-engine --example npc
use angine_engine::core::error::AngineError;
use angine_engine::core::event::EventQueue;
use angine_engine::core::pool::WhenFull;
use angine_engine::npc::{CharacterNames, Names, NpcEvent, NpcInput, NpcSet, Npcs};
use angine_engine::physics::{Bodies, BodiesConfig, BodyDesc, Collider, Pose, Scene, Shape, StaticWorld, Triangle};
use glam::Vec3;

/// Plot size in pixels and pixels per metre.
const SIZE: (usize, usize) = (960, 512);
const SCALE: f32 = 30.0;

/// (min x, min z, max x, max z) of each building and crate.
const WALLS: [[f32; 4]; 6] = [
    [-15.5, -12.0, -8.5, -3.5],
    [-5.5, -12.0, 0.8, -3.5],
    [3.2, -12.0, 15.5, -3.5],
    [-15.5, 3.5, 4.5, 9.0],
    [7.5, 3.5, 15.5, 9.0],
    [-4.5, -0.9, -3.3, 0.3],
];

fn pixel(x: f32, z: f32) -> (i64, i64) {
    let mid = (SIZE.0 as f32 * 0.5, SIZE.1 as f32 * 0.6);
    ((x * SCALE + mid.0) as i64, (z * SCALE + mid.1) as i64)
}

fn dot(image: &mut [u8], (x, y): (i64, i64), radius: i64, colour: [u8; 3]) {
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let (x, y) = (x + dx, y + dy);
            if (0..SIZE.0 as i64).contains(&x) && (0..SIZE.1 as i64).contains(&y) {
                let at = (y as usize * SIZE.0 + x as usize) * 3;
                image[at..at + 3].copy_from_slice(&colour);
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Loading. The action lists normally come from `anim::Character::actions()`.
    let soldier = [("idle", 1.0), ("walk", 1.0), ("run", 0.6), ("talk", 2.0), ("turn", 0.5), ("flinch", 0.4)];
    let citizen = [("idle", 1.0), ("walk", 1.0), ("run", 0.6), ("talk", 2.0), ("turn", 0.5), ("duck", 1.5)];
    let characters =
        [CharacterNames { name: "soldier", actions: &soldier }, CharacterNames { name: "citizen", actions: &citizen }];
    let names = Names { characters: &characters, noises: &["shot"] };
    let set = NpcSet::load_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/npcs"), &names)
        .map_err(|errors| errors.iter().map(AngineError::to_string).collect::<Vec<_>>().join("\n"))?;
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut npcs = Npcs::new(set, &mut bodies)?;

    let [a, b, c, d] = [(-16.0, -12.0), (-16.0, 9.0), (16.0, 9.0), (16.0, -12.0)].map(|(x, z)| Vec3::new(x, 0.0, z));
    let ground = [Triangle::new(a, b, c), Triangle::new(a, c, d)];
    let mut walls = Vec::new();
    for (i, [x0, z0, x1, z1]) in WALLS.into_iter().enumerate() {
        let half = Vec3::new((x1 - x0) * 0.5, 1.5, (z1 - z0) * 0.5);
        let at = Vec3::new((x0 + x1) * 0.5, 1.5, (z0 + z1) * 0.5);
        walls.push(Collider::new(i as u32, Shape::cuboid(half)?, Pose::at(at)));
    }
    let world = StaticWorld::build(&ground, &walls);
    for error in npcs.check(Scene { world: &world, moving: bodies.colliders() }) {
        println!("{error}");
    }

    let mut image = vec![235u8; SIZE.0 * SIZE.1 * 3];
    for [x0, z0, x1, z1] in WALLS {
        let (from, to) = (pixel(x0, z0), pixel(x1, z1));
        for y in from.1..to.1 {
            for x in from.0..to.0 {
                dot(&mut image, (x, y), 0, [110, 110, 110]);
            }
        }
    }
    // A 6 kg box in the street: whoever walks into it pushes it.
    let shape = Shape::cuboid(Vec3::splat(0.1))?;
    let start = Vec3::new(9.0, 0.1, 0.0);
    let parcel = BodyDesc::dynamic(shape, 750.0, Pose::at(start))?;
    let parcel = bodies.spawn(&parcel).expect("room in the pool");
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let colours = [[200, 40, 40], [30, 110, 200], [30, 150, 60], [190, 120, 0]];
    let input = NpcInput { player: Vec3::new(0.0, 0.0, 2.0), view: Vec3::new(0.0, 8.0, 0.0), view_dir: Vec3::NEG_Y };
    for _ in 0..60 * 45 {
        // Once per fixed 60 Hz step: bodies first, then the characters.
        bodies.step(&world, &mut impacts);
        npcs.step(&world, &mut bodies, &input);
        impacts.drain().for_each(drop);
        let at = bodies.get(parcel).expect("never removed").center();
        dot(&mut image, pixel(at.x, at.z), 1, [120, 60, 160]);
        for event in npcs.events.drain() {
            if let NpcEvent::Arrived { npc, point } = event {
                println!("npc {npc} arrived at point {point}");
            }
        }
        for i in 0..npcs.len() {
            let p = npcs.position(i);
            dot(&mut image, pixel(p.x, p.z), 1, colours[i % colours.len()]);
        }
    }
    for i in 0..npcs.len() {
        let p = npcs.position(i);
        dot(&mut image, pixel(p.x, p.z), 6, colours[i % colours.len()]);
        println!("npc {i}: {} at {p:.2}", npcs.action_name(i, npcs.anim(i).action));
    }
    dot(&mut image, pixel(input.player.x, input.player.z), 6, [0, 0, 0]);
    let at = bodies.get(parcel).expect("never removed").center();
    dot(&mut image, pixel(at.x, at.z), 4, [120, 60, 160]);
    println!("parcel moved {:.2} m", at.distance(start));

    let out = concat!(env!("CARGO_MANIFEST_DIR"), "/../target/shots");
    std::fs::create_dir_all(out)?;
    let file = std::fs::File::create(format!("{out}/npc_paths.png"))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), SIZE.0 as u32, SIZE.1 as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header()?.write_image_data(&image)?;
    Ok(())
}
