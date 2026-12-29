use super::*;
use crate::core::measure;
fn camera(x: f32) -> Camera {
    let eye = Vec3::new(x, 0., 5.);
    Camera::perspective(eye, eye - Vec3::Z, Vec3::Y, 1., 1.78, 0.01, 100.)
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
        assert!(a.pos.iter().all(|v| (*v - cam.eye).abs().cmple(Vec3::new(8., 5., 8.)).all()));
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
        assert!(p.pos.iter().all(|v| v.y >= -0.1))
    }
    assert!(p.pos.iter().any(|v| v.y == -0.1));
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
