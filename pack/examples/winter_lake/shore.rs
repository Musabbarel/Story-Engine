use super::*;

fn ice(g: &mut Glb) {
    let mut scratches = vec![0f32; 1024 * 1024];
    for k in 0..118 {
        let x = noise(k, 2) * 1024.;
        let y = noise(k, 3) * 1024.;
        let a = noise(k, 7) * TAU;
        for i in 0..1350 {
            let t = i as f32 / 1350.;
            let (s, c) = (a + t * (0.25 + noise(k, 8) * 1.5)).sin_cos();
            for d in [0., 3.] {
                let r = 120. + noise(k, 5) * 750. + d;
                let ix = (x + c * r).floor() as i32 & 1023;
                let iy = (y + s * r).floor() as i32 & 1023;
                scratches[(iy * 1024 + ix) as usize] = (1. - (t * 2. - 1.).abs()) * noise(k, 6) * 0.79;
            }
        }
    }
    let m = texture(g, "ice", 1024, |x, y| {
        let a = x as f32 * TAU / 1024.;
        let b = y as f32 * TAU / 1024.;
        let wave = (3. * a + (5. * b).sin()).sin() * (4. * b + a.cos()).cos();
        let grain = noise(x, y);
        let t = scratches[(y * 1024 + x) as usize];
        let base = v(38., 83., 109.) * (0.92 + 0.18 * wave + 0.12 * grain) + V::splat(117. * t);
        [base.x as u8, base.y as u8, base.z as u8, 255]
    });
    g.materials[m]["pbrMetallicRoughness"]["roughnessFactor"] = json!(0.19);
    let mut s = Shape::default();
    s.grid(1, 1, |u, t| (v(62. * u - 31., 0., 18. - 48. * t), u * 9., t * 7.));
    let id = s.mesh(g, "ice", m);
    g.node(json!({"name":"ice","mesh":id,"extras":{"kind":"building"}}));
}
fn trees(g: &mut Glb, wood: usize, snow: usize) {
    let needles = texture(g, "snowy bough", 512, |x, y| {
        let d = (x as f32 / 256. - 1.).abs();
        let t = y as f32 / 512.;
        let tier = (t * 9. + d * 2. + noise(y / 13, x / 17) * 0.3).fract();
        let edge = (1. - 0.92 * t) * (0.61 + 0.39 * tier) + noise(x / 4, y / 5) * 0.12;
        if d > edge {
            return [0; 4];
        }
        let cap = (t * 3. + d * 0.73 + noise(x / 19, y / 24) * 0.41 + noise(x / 48, y / 43) * 0.35).rem_euclid(1.);
        let color = if cap < 0.54 && tier > 0.08 { [205, 224, 239] } else { [26, 60, 62] };
        tint(color, 0.71 + 0.32 * noise(x, y))
    });
    g.materials[needles]["alphaMode"] = json!("MASK");
    g.materials[needles]["doubleSided"] = json!(true);
    let mut meshes = vec![];
    for k in 0..3 {
        let mut trunk = Shape::default();
        let mut leaf = Shape::default();
        let h = 5. + k as f32 * 1.1;
        trunk.tube(-V::Y * 0.18, V::Y * h, 0.104, 0, 7);
        for j in 0..12 {
            let t = j as f32 / 12.;
            for l in 0..7 {
                let a = j as f32 * 2.4 + l as f32 * TAU / 7. + noise(j, k);
                let dir = v(a.cos(), 0., a.sin());
                let len = (1. - t) * (1.07 + noise(j, l) * 0.86) + 0.18;
                let y = h * (0.14 + t * 0.87) + noise(j, l) * 0.31;
                leaf.grid(4, 3, |u, b| {
                    let side = 2. * u - 1.;
                    (
                        v(0., y + 0.43, 0.)
                            + len
                                * (dir * b + dir.cross(V::Y) * side * 0.48
                                    - V::Y
                                        * (b * (0.16 + noise(l, j) * 0.43)
                                            + 0.12 * side.abs()
                                            + 0.06 * (b * 5.).sin()
                                            + 0.05 * (10. * u).sin())),
                        u,
                        b,
                    )
                });
            }
        }
        let a = g.prim(&trunk.p, &trunk.uv, &trunk.idx, Some(wood));
        let b = g.prim(&leaf.p, &leaf.uv, &leaf.idx, Some(needles));
        meshes.push(g.mesh(&format!("spruce{k}"), vec![a, b]));
    }
    let mut bare = Shape::default();
    bare.tube(-V::Y * 0.1, V::Y * 4., 0.077, 0, 6);
    for i in 0..13 {
        let a = i as f32 * 2.4;
        let d = v(a.sin(), 0.72, a.cos());
        let start = V::Y * (1.1 + i as f32 * 0.22);
        let end = start + d * (1.35 - i as f32 * 0.065);
        bare.tube(start, end, 0.031, 0, 4);
        for j in 1..=2 {
            let p = start.lerp(end, j as f32 * 0.45);
            bare.tube(p, p + v(-d.z * 0.31, 0.61, d.x * 0.31), 0.016, 0, 3);
        }
    }
    meshes.push(bare.mesh(g, "birch", wood));
    for i in 0..36 {
        let k = if i % 6 == 0 { 3 } else { i % 3 };
        let x = (i % 12) as f32 * 2.4 - 13. + noise(i, 7) * 1.7;
        let z = -7. - (i / 12) as f32 * 4.4 - noise(i, 11) * 2.;
        let size = 0.62 + 0.71 * noise(i, 9);
        let q = Quat::from_rotation_y(noise(i, 5) * TAU);
        g.node(json!({"name":format!("tree{i}"),"mesh":meshes[k as usize],"translation":[x,0.12,z],
            "rotation":q.to_array(),"scale":[size,size,size],"extras":{"kind":"plant"}}));
    }
    for i in 0..15 {
        let mut hill = Shape::default();
        let x = (i % 5) as f32 * 12. - 24.;
        hill.oval(v(x, -1.5, -23. - (i / 5) as f32 * 11.), v(13., 4. + noise(i, 8) * 9., 8.), 0, 18);
        let id = hill.mesh(g, "ridge", snow);
        g.node(json!({"name":format!("ridge{i}"),"mesh":id}));
    }
}
pub fn lake() -> Vec<u8> {
    let mut g = Glb::default();
    ice(&mut g);
    let snow = texture(&mut g, "snow", 256, |x, y| tint([224, 236, 253], 0.94 + 0.06 * noise(x, y)));
    let wood = texture(&mut g, "larch", 512, |x, y| {
        tint([146, 90, 58], 0.82 + 0.19 * noise(x, y) + 0.17 * (x as f32 * 0.18 + (y as f32 * 0.48).sin()).sin())
    });
    let mut bank = Shape::default();
    bank.grid(80, 36, |u, t| {
        let x = 48. * u - 24.;
        let z = -4.8 - 18. * t + (x * 0.74).sin() * 0.76;
        (
            v(x, -0.18 + (t * 12.).min(1.) * (0.74 + 0.19 * (x * 1.63 + z).cos() + 0.13 * (z * 2.).sin()), z),
            u * 16.,
            t * 8.,
        )
    });
    let id = bank.mesh(&mut g, "shore", snow);
    g.node(json!({"name":"shore","mesh":id,"extras":{"kind":"building"}}));
    trees(&mut g, wood, snow);
    let mut bench = Shape::default();
    for z in [-0.69, -0.54, -0.39] {
        bench.tube(v(-2.72, 0.39, z), v(-0.61, 0.39, z), 0.089, 0, 12);
    }
    for x in [-2.43, -0.91] {
        for y in [0.09, 0.25] {
            bench.tube(v(x, y, -0.88), v(x, y, -0.23), 0.1, 0, 10);
        }
    }
    let id = bench.mesh(&mut g, "log bench", wood);
    g.node(json!({"name":"bench","mesh":id}));
    let enamel =
        texture(
            &mut g,
            "enamel",
            128,
            |_, y| {
                if (1..6).contains(&y) { [36, 119, 97, 255] } else { [202, 203, 192, 255] }
            },
        );
    let mut flask = Shape::default();
    flask.lathe(
        v(-0.94, 0.47, -0.4),
        Quat::IDENTITY,
        v(0.061, 0.33, 0.061),
        0,
        24,
        &[(0., 0.98), (0.09, 1.), (0.76, 1.), (0.82, 0.72), (0.84, 0.84), (0.99, 0.83), (1., 0.01)],
    );
    let id = flask.mesh(&mut g, "flask", enamel);
    g.node(json!({"name":"flask","mesh":id}));
    g.bytes()
}
