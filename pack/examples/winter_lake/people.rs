use super::*;

fn knit(g: &mut Glb, k: usize) -> usize {
    let coat = [[197, 48, 42], [227, 137, 37], [26, 93, 114]][k];
    let wool = [[248, 189, 66], [30, 91, 101], [204, 59, 41]][k];
    let colors = [
        coat,
        wool,
        [237, 219, 179],
        [35, 47, 71],
        [49, 32, 33],
        [217, 177, 139],
        [242, 238, 215],
        [27, 28, 38],
        [181, 201, 214],
        [148, 68, 57],
        [228, 144, 114],
        [21, 36, 51],
        [128, 87, 56],
        [100, 62, 44],
        [236, 194, 143],
        [255, 255, 255],
    ];
    texture(g, "winter wool", 512, |x, y| {
        let row = (y / 32) as usize;
        let mut c = colors[row];
        let stitch = (x % 8) as i32 - 4;
        let t = (y + stitch.unsigned_abs()) % 8;
        if row <= 2 && (y % 32 == 7 || y % 32 == 24 || (row == 1 && (y % 32).abs_diff(16) == (x % 16).abs_diff(8))) {
            c = colors[6];
        }
        let light =
            if row <= 3 { 0.76 + 0.24 * (t as f32 / 7.) + 0.08 * noise(x, y) } else { 0.97 + 0.03 * noise(x, y) };
        tint(c, light)
    })
}
pub fn actor(k: usize) -> Vec<u8> {
    let mut g = Glb::default();
    let m = knit(&mut g, k);
    let mut s = Shape::default();
    let (hip, shoulder, head) = match k {
        0 => (v(0., 0.16, 0.), v(-0.22, 0.55, -0.2), v(-0.26, 0.76, -0.2)),
        1 => (v(0., 0.5, 0.), v(0.02, 0.91, 0.15), v(0.01, 1.12, 0.22)),
        _ => (v(0., 0.55, 0.), v(0., 1., 0.08), v(0., 1.22, 0.13)),
    };
    for sign in [-1., 1.] {
        let thigh = hip + V::X * sign * 0.097;
        let (knee, foot) = match k {
            0 => (v(sign * 0.21, 0.22 + sign * 0.09, 0.38), v(sign * 0.3, 0.12, 0.77)),
            1 if sign > 0. => (v(0.16, 0.1, 0.21), v(0.16, 0.11, -0.22)),
            1 => (v(-0.18, 0.49, 0.44), v(-0.18, 0.12, 0.53)),
            _ => (v(sign * 0.13, 0.55, 0.42), v(sign * 0.18, 0.13, 0.51)),
        };
        s.tube(thigh, knee, 0.104, 3, 14);
        s.tube(knee, foot, 0.083, 3, 14);
        s.oval(knee, V::splat(0.091), 3, 10);
        s.oval(foot + V::Z * 0.058, v(0.075, 0.083, 0.145), 7, 14);
        s.tube(foot + v(0., -0.094, -0.065), foot + v(0., -0.094, 0.205), 0.016, 8, 8);
        for z in [0., 0.12] {
            s.tube(foot + v(0., -0.09, z), foot + v(0., -0.035, z), 0.013, 8, 6);
        }
        for j in 0..3 {
            s.tube(
                foot + v(-0.041, 0.068, 0.035 + j as f32 * 0.027),
                foot + v(0.041, 0.068, 0.035 + j as f32 * 0.027),
                0.006,
                6,
                5,
            );
        }
    }
    s.bone = 1;
    let axis = shoulder - hip;
    let rot = Quat::from_rotation_arc(V::Y, axis.normalize());
    s.lathe(
        hip,
        rot,
        v(0.212, axis.length(), 0.16),
        0,
        24,
        &[
            (-0.16, 0.2),
            (-0.15, 1.),
            (0.02, 1.04),
            (0.34, 0.94),
            (0.61, 1.),
            (0.86, 1.05),
            (1., 0.85),
            (1.08, 0.48),
            (1.08, 0.02),
        ],
    );
    for j in 0..5 {
        s.oval(hip + axis * (j as f32 * 0.17 + 0.06) + rot * V::Z * 0.159, V::splat(0.017), 11, 7);
    }
    for sign in [-1., 1.] {
        let arm = shoulder + v(sign * 0.18, -0.035, 0.);
        let (elbow, hand) = match k {
            0 if sign < 0. => (v(-0.58, 0.32, -0.21), v(-0.69, 0.068, -0.19)),
            0 => (v(0.16, 0.35, -0.08), v(0.38, 0.073, -0.04)),
            1 => (v(0.21 * sign, 0.69, 0.36), v(0.13 * sign, 0.56, 0.59)),
            _ => (v(sign * 0.245, 0.76, 0.17), v(sign * 0.055, 0.723, 0.32)),
        };
        s.tube(arm, elbow, 0.092, 0, 14);
        s.oval(arm, V::splat(0.092), 0, 10);
        s.oval(elbow, V::splat(0.084), 0, 10);
        s.tube(elbow, hand, 0.078, 0, 12);
        s.oval(hand, v(0.064, 0.065, 0.084), 1, 10);
        s.oval(hand + v(-sign * 0.05, 0.02, 0.022), V::splat(0.032), 1, 7);
    }
    s.tube(shoulder + v(-0.08, 0.034, 0.11), shoulder + v(-0.12, -0.23, 0.19), 0.053, 1, 10);
    s.oval(shoulder + V::Y * 0.055, v(0.159, 0.091, 0.153), 1, 20);
    s.bone = 2;
    s.oval(head, v(0.129, 0.161, 0.125), 5, 24);
    s.oval(head - v(0., -0.015, 0.053), v(0.137, 0.153, 0.108), 4, 16);
    for sign in [-1., 1.] {
        s.oval(head + v(0.125 * sign, -0.016, 0.), v(0.027, 0.043, 0.029), 5, 9);
        s.oval(head + v(0.047 * sign, 0.003, 0.117), v(0.019, 0.014, 0.009), 6, 10);
        s.oval(head + v(0.045 * sign, 0.003, 0.124), v(0.009, 0.013, 0.006), 7, 9);
        s.oval(head + v(0.045 * sign, 0.026, 0.117), v(0.024, 0.006, 0.007), 4, 8);
        s.oval(head + v(0.071 * sign, -0.028, 0.1), v(0.023, 0.014, 0.006), 10, 9);
        s.oval(head + v(sign * 0.111, 0.015, 0.051), v(0.021, 0.051, 0.039), 4, 10);
    }
    s.oval(head + v(0., -0.022, 0.125), v(0.017, 0.023, 0.019), 5, 10);
    s.oval(head + v(0., -0.062, 0.11), v(0.031, 0.006, 0.009), 9, 10);
    s.lathe(
        head,
        Quat::IDENTITY,
        v(0.147, 0.19, 0.145),
        1,
        24,
        &[(0.24, 0.96), (0.3, 1.04), (0.53, 1.04), (0.54, 0.93), (0.78, 0.86), (0.96, 0.6), (1.05, 0.14), (1.06, 0.01)],
    );
    s.oval(head + V::Y * 0.236, V::splat(0.049), 2, 12);
    // Match the engine's -Z front view, including the pivot for the head turn.
    let front = v(-1., 1., -1.);
    for p in &mut s.p {
        *p = (V::from_array(*p) * front).to_array();
    }
    let head = head * front;
    let mut prim = g.prim(&s.p, &s.uv, &s.idx, Some(m));
    let view = g.view(&s.joint);
    let weights = g.floats(&[1., 0., 0., 0.].repeat(s.p.len()), 4, "VEC4");
    prim["attributes"]["WEIGHTS_0"] = json!(weights);
    let mesh = g.mesh("skater", vec![prim]);
    g.node(json!({"name":"root","children":[1]}));
    g.nodes.push(json!({"name":"coat","children":[2]}));
    g.nodes.push(json!({"name":"head"}));
    g.skins.push(json!({"name":"skater","joints":[0,1,2]}));
    g.node(json!({"name":"skater","mesh":mesh,"skin":0}));
    let time = g.floats(&[0., 0.8, 1.6, 2.4, 3.2], 1, "SCALAR");
    let rise = g.floats(&[0., 0., 0., 0., 0.009, 0., 0., 0.014, 0., 0., 0.005, 0., 0., 0., 0.], 3, "VEC3");
    let turns = [0., 0.13, 0.18, 0.06, 0.].map(|a| Quat::from_rotation_y(a * [-1., 0.6, 1.][k]));
    let rotation = g.floats(&turns.map(|q| q.to_array()).concat(), 4, "VEC4");
    let offset = g.floats(&turns.map(|q| (head - q * head).to_array()).concat(), 3, "VEC3");
    g.animations.push(json!({"name":"idle","samplers":[{"input":time,"output":rise},{"input":time,"output":rotation},{"input":time,"output":offset}],
        "channels":[{"sampler":0,"target":{"node":1,"path":"translation"}},{"sampler":1,"target":{"node":2,"path":"rotation"}},{"sampler":2,"target":{"node":2,"path":"translation"}}]}));
    let mut doc = g.json();
    let a = doc["accessors"].as_array_mut().unwrap();
    let id = a.len();
    a.push(json!({"bufferView":view,"componentType":5121,"type":"VEC4","count":s.p.len()}));
    doc["meshes"][mesh]["primitives"][0]["attributes"]["JOINTS_0"] = json!(id);
    g.bytes_of(&doc)
}
