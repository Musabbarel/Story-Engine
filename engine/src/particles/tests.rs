use super::*;
use crate::core::measure;
fn camera(x: f32) -> Camera {
    let eye = Vec3::new(x, 0., 5.);
    Camera::perspective(eye, eye - Vec3::Z, Vec3::Y, 1., 1.78, 0.01, 100.)
}
/// One axis of the live particles.
fn axis(p: &Particles<'_>, k: usize) -> Vec<f32> {
    p.pos[k].0[..p.live()].to_vec()
}
fn effect(s: &str) -> Effect {
    Effect::parse("test", s).unwrap()
}
#[test]
fn rates_and_expiry() {
    let f = effect("(emission:Rate(37),life:(2.,2.))");
    let mut p = Particles::default();
    let h = p.start(&f, Vec3::ZERO, 1).unwrap();
    for i in 1..=360 {
        p.step(&camera(0.));
        assert_eq!(p.live(), (i * 37 / 60).min(74))
    }
    assert!(p.stop(h));
    assert!(!p.follow(h, Vec3::ONE));
    assert_eq!(p.live(), 0);
    let burst = Effect::default();
    let mut b = Particles::default();
    b.start(&burst, Vec3::ZERO, 1).unwrap();
    for _ in 0..60 {
        b.step(&camera(0.));
        assert_eq!(b.live(), 1)
    }
    b.step(&camera(0.));
    assert_eq!(b.live(), 0);
    assert!(b.emitters.is_empty());
}
#[test]
fn fast_socket_and_interpolation() {
    let f = effect("(emission:Rate(600),speed:(6.,6.),frames:2,layer:5)");
    let mut p = Particles::default();
    let h = p.start(&f, Vec3::ZERO, 1).unwrap();
    p.follow(h, Vec3::X * 5.);
    p.step(&camera(0.));
    for (i, q) in p.pack(&camera(0.), 1.).alpha.iter().enumerate() {
        assert!((q.position[0] - (i + 1) as f32 * 0.5).abs() < 1e-5)
    }
    p.step(&camera(0.));
    assert!((p.pack(&camera(0.), 0.5).alpha[0].position[1] - 0.05).abs() < 1e-5);
    for _ in 0..29 {
        p.step(&camera(0.))
    }
    assert_eq!(p.pack(&camera(0.), 1.).alpha[0].layer, 6);
}
#[test]
fn moving_weather_deterministic_no_alloc() {
    let f = effect(include_str!("../../examples/particles/effects/snow.ron"));
    let (mut a, mut b) = (Particles::default(), Particles::default());
    measure::section_begin();
    for p in [&mut a, &mut b] {
        p.start(&f, Vec3::ZERO, 22).unwrap();
    }
    for i in 0..120 {
        let cam = camera(i as f32 / 3.);
        a.step(&cam);
        b.step(&cam);
        assert_eq!(a.live(), 1400);
        for (k, half) in [8., 5., 8.].into_iter().enumerate() {
            assert!(a.pos[k].0[..a.live()].iter().all(|v| (v - cam.eye[k]).abs() <= half));
        }
        assert_eq!(a.pack(&cam, 0.3).alpha, b.pack(&cam, 0.3).alpha);
    }
    assert_eq!(measure::section_end(), 0);
}
#[test]
fn budgets_and_batches() {
    let a = effect("(emission:Burst(4096),priority:0)");
    let b = effect("(emission:Burst(2),priority:3,blend:Additive)");
    let mut p = Particles::default();
    let cam = camera(0.);
    p.start(&a, Vec3::ZERO, 1).unwrap();
    p.start(&b, -Vec3::Z, 2).unwrap();
    p.step(&cam);
    assert_eq!(p.live(), CAPACITY);
    assert_eq!(p.skipped(), 2);
    let out = p.pack(&cam, 1.);
    assert_eq!(out.additive.len(), 2);
    assert_eq!(out.alpha.len(), 4094);
    let mut p = Particles::default();
    let c = Effect::default();
    for z in [1., -2., 0., -1.] {
        p.start(&c, Vec3::Z * z, 1).unwrap();
    }
    p.step(&cam);
    let out = p.pack(&cam, 1.);
    assert!(out.alpha.windows(2).all(|q| q[0].position[2] < q[1].position[2]));
}
#[test]
fn sleep_resume_floor() {
    let f = effect("(emission:Rate(60),gravity:-9.,floor:Some(-0.1))");
    let mut p = Particles::default();
    p.start(&f, Vec3::ZERO, 1).unwrap();
    p.step(&camera(0.));
    p.step(&camera(20.));
    assert_eq!(p.live(), 0);
    p.step(&camera(0.));
    assert_eq!(p.live(), 60);
    for _ in 0..120 {
        p.step(&camera(0.));
        assert!(axis(&p, 1).iter().all(|&y| y >= -0.1))
    }
    assert!(axis(&p, 1).contains(&-0.1));
}
#[test]
fn errors() {
    let e = Effect::parse("x", "(speeed:(1.,1.))").err().unwrap();
    assert_eq!(e[0].info.code, "E1000");
    assert_eq!(e[0].limit, "speed");
    let e = Effect::parse("x", "(size:[],colour:[],life:(0.,1.),frames:0,drag:-1.)").err().unwrap();
    assert_eq!(e.len(), 5);
    assert!(e.iter().all(|e| e.info.code == "E1001"));
}

const MIXED: [&str; 5] = [
    "(emission:Burst(700),shape:Weather((8.,5.,8.)),life:(1.,3.),speed:(4.,6.),direction:(0.,-1.,0.2),curl:0.8,drag:0.1)",
    "(emission:Rate(300),shape:Box((1.,1.,2.)),life:(0.4,1.6),speed:(0.5,2.),rotation:(-1.,1.),spin:(-3.,3.),\
     drag:0.4,curl:2.,gravity:-3.,wind:(0.3,0.,-0.2),floor:-0.5,frames:4,layer:7,fade:(3.,9.),\
     size:[(0.2,0.05),(0.55,0.32),(0.85,0.12)],\
     colour:[(0.15,(0.9,0.2,0.1,0.85)),(0.5,(0.4,0.7,0.3,0.5)),(0.8,(0.1,0.2,0.9,0.1))])",
    "(emission:Rate(90),blend:Additive,shape:Box((0.5,0.5,0.5)),speed:(1.,4.),gravity:-9.,\
     colour:[(0.,(1.,1.,1.,1.)),(1.,(1.,0.3,0.,0.))])",
    // At rest and in place: many equal depths.
    "(emission:Rate(200),life:(0.5,0.9),spin:(1.,2.))",
    "(emission:Rate(60),shape:Box((3.,3.,3.)),life:(2.,4.),fade:(6.,7.))",
];
/// Emitters of every kind, moved, stopped and left behind. Calls `check` after each step.
fn mixed_scene(mut check: impl FnMut(&mut Particles<'_>, &Camera, f32)) {
    let effects = MIXED.map(effect);
    let mut p = Particles::default();
    let ids: Vec<_> = (0..14)
        .map(|i| p.start(&effects[i % 5], Vec3::new((i % 7) as f32 * 0.4 - 1., 0., (i % 3) as f32), i as u64).unwrap())
        .collect();
    for step in 0..240 {
        // Runs off for a while, so that emitters sleep and wake.
        let cam = camera(if step > 150 { (step - 150) as f32 / 8. } else { step as f32 / 100. });
        p.follow(ids[1], Vec3::new(step as f32 * 0.01, 0.1, 0.));
        if step == 100 {
            assert!(p.stop(ids[6]));
        }
        p.step(&cam);
        check(&mut p, &cam, (step % 11) as f32 / 10.);
    }
}
/// The sums come from the one-particle-at-a-time code this replaced. Only effects without
/// `sin`, `cos` and `cbrt`, whose last bit is up to the system's math library.
#[test]
fn same_bytes_as_scalar_original() {
    let (mut sums, mut step) = (vec![], 0);
    mixed_scene(|p, cam, t| {
        step += 1;
        if step % 40 == 0 {
            let out = p.pack(cam, t);
            let mut bytes = vec![];
            for q in out.alpha.iter().chain(out.additive) {
                for v in [q.position[0], q.position[1], q.position[2], q.size, q.rotation] {
                    bytes.extend(v.to_le_bytes())
                }
                bytes.extend(q.colour);
                bytes.extend(q.layer.to_le_bytes());
            }
            sums.push((out.alpha.len(), out.additive.len(), crate::package::crc32(&bytes)));
        }
    });
    let original = [
        (3135, 180, 1833902488),
        (3559, 270, 1494368791),
        (3337, 270, 1344664671),
        (3433, 270, 345485513),
        (3292, 270, 3307944167),
        (2100, 0, 4144207797),
    ];
    assert_eq!(sums, original);
}
/// The build for CPUs without AVX2 gives the same bits.
#[test]
fn both_builds_agree() {
    let bits = |p: &Particles<'_>| -> Vec<u32> {
        let columns = p.pos.iter().chain(&p.prev).chain(&p.vel);
        columns.flat_map(|c| &c.0[..p.live()]).map(|v| v.to_bits()).collect()
    };
    let mut step = 0;
    mixed_scene(|p, cam, t| {
        step += 1;
        if step % 20 != 0 {
            return;
        }
        let wide = p.pack(cam, t);
        let wide = (wide.alpha.to_vec(), wide.additive.to_vec());
        p.output.fill(Instance::default());
        let split = p.place(cam, t);
        p.fill(cam, t);
        assert!(wide == (p.output[..split].to_vec(), p.output[split..p.live()].to_vec()));

        let start = [&p.pos, &p.prev, &p.vel].map(|c| c.each_ref().map(|c| c.0.clone()));
        vectorised!(p.advance(cam.eye));
        let wide = bits(p);
        for (columns, start) in [&mut p.pos, &mut p.prev, &mut p.vel].into_iter().zip(start) {
            for (c, s) in columns.iter_mut().zip(start) {
                c.0 = s
            }
        }
        p.advance(cam.eye);
        assert!(wide == bits(p));
    });
}
