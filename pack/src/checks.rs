//! Custom properties (`extras`), budgets and the shared skeleton.

use serde_json::{Map, Value};
use story_engine::core::error;

use crate::Report;
use crate::source::{Model, Node};

/// Extras the packer understands.
pub const EXTRAS: [&str; 32] = [
    "height_map",
    "displace_mode",
    "displace_scale",
    "subdivisions",
    "scatter_mesh",
    "scatter_density",
    "scatter_seed",
    "scatter_scale_min",
    "scatter_scale_max",
    "scatter_turn",
    "scatter_align",
    "scatter_slope",
    "scatter_spacing",
    "breakable",
    "break_grain",
    "break_material",
    "break_threshold",
    "break_pieces",
    "break_anchor",
    "break_event",
    "collider",
    "trigger",
    "light_static",
    "light_layer",
    "light_size",
    "texels_per_metre",
    "spawn",
    "zone",
    "kind",
    "detail_texture",
    "skeleton",
    "name",
];
pub(crate) fn dressing_key(key: &str) -> bool {
    matches!(key, "height_map" | "displace_mode" | "displace_scale" | "subdivisions")
        || (key.starts_with("scatter_") && EXTRAS.contains(&key))
}

pub const COLLIDERS: [&str; 6] = ["box", "sphere", "capsule", "hull", "mesh", "none"];
pub const BREAK_MATERIALS: [&str; 5] = ["glass", "wood", "concrete", "brick", "ceramic"];

/// (kind, triangles per object). Section 4 and the skill file.
pub const TRIANGLE_BUDGETS: [(&str, usize); 7] = [
    ("prop", 800),
    ("plant", 1_000),
    ("building", 3_000),
    ("hands", 3_000),
    ("character", 3_000),
    ("vehicle", 5_000),
    ("vehicle_interior", 10_000),
];
pub const SCENE_TRIANGLES: u64 = 100_000;
pub const MAX_BONES: usize = 48;
pub const MAX_MATERIALS: usize = 2;
pub const MAX_TEXTURE: u32 = 256;
pub const MAX_DETAIL_TEXTURE: u32 = 512;

const HUMANOID: &str = include_str!("../data/humanoid.ron");

/// Properties of one node after inheritance.
#[derive(Clone, Debug, Default)]
pub struct Props {
    pub zone: Option<String>,
    pub kind: Option<String>,
    pub light_static: bool,
    pub detail_texture: bool,
    pub breakable: bool,
    pub collider: Option<usize>,
    pub trigger: Option<String>,
    pub spawn: Option<String>,
}

/// Blender writes booleans as 0 and 1.
pub(crate) fn boolean(v: &Value) -> Option<bool> {
    v.as_bool().or_else(|| v.as_i64().filter(|i| (0..=1).contains(i)).map(|i| i == 1))
}

/// `zone`, `kind`, `light_static` and `detail_texture` pass down to children.
pub fn props(nodes: &[Node]) -> Vec<Props> {
    let mut out: Vec<Props> = Vec::with_capacity(nodes.len());
    for n in nodes {
        let up = n.parent.map(|p| out[p].clone()).unwrap_or_default();
        let e = &n.extras;
        let text = |k: &str| e.get(k).and_then(Value::as_str).map(str::to_owned);
        let flag = |k: &str| e.get(k).and_then(boolean);
        let named = |k: &str| {
            e.get(k).and_then(|v| {
                v.as_str().map(str::to_owned).or_else(|| (boolean(v) == Some(true)).then(|| n.name.clone()))
            })
        };
        out.push(Props {
            zone: text("zone").or(up.zone),
            kind: text("kind").or(up.kind),
            light_static: flag("light_static").unwrap_or(up.light_static),
            detail_texture: flag("detail_texture").unwrap_or(up.detail_texture),
            breakable: flag("breakable").unwrap_or(false),
            collider: text("collider").and_then(|c| COLLIDERS.iter().position(|x| *x == c)).filter(|&c| c < 5),
            trigger: named("trigger"),
            spawn: named("spawn"),
        });
    }
    out
}

pub(crate) fn closest<'a>(name: &str, known: &[&'a str]) -> &'a str {
    let distance = |b: &str| {
        let b: Vec<char> = b.chars().collect();
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in name.chars().enumerate() {
            let mut diag = row[0];
            row[0] = i + 1;
            for (j, cb) in b.iter().enumerate() {
                let cost = (diag + usize::from(ca != *cb)).min(row[j] + 1).min(row[j + 1] + 1);
                diag = row[j + 1];
                row[j + 1] = cost;
            }
        }
        row[b.len()]
    };
    known.iter().copied().min_by_key(|k| distance(k)).unwrap_or("")
}

fn check_extras(object: &str, e: &Map<String, Value>, report: &mut Report) {
    for (key, v) in e {
        let kinds: Vec<&str> = TRIANGLE_BUDGETS.iter().map(|k| k.0).collect();
        let one_of = |list: &[&str]| v.as_str().is_some_and(|s| list.contains(&s));
        let (ok, want) = match key.as_str() {
            "light_layer" => (v.as_str().is_some_and(|s| !s.is_empty()), "nonempty name".into()),
            "light_size" => (v.as_f64().is_some_and(|x| (0.0..=1000.0).contains(&x)), "0..1000".into()),
            "texels_per_metre" => (v.as_f64().is_some_and(|x| (0.01..=256.0).contains(&x)), "0.01..256".into()),
            "breakable" | "light_static" | "detail_texture" => (boolean(v).is_some(), "true or false".into()),
            "break_grain" => (one_of(&["x", "y", "z"]), "x, y or z".into()),
            "break_anchor" => (boolean(v).is_some() || v.is_string(), "true, false or a name".into()),
            "break_material" => (one_of(&BREAK_MATERIALS), format!("one of {BREAK_MATERIALS:?}")),
            "break_threshold" => (v.as_f64().is_some_and(|x| x >= 0.0 && x <= f32::MAX as f64), "a number >= 0".into()),
            "break_pieces" => (v.as_u64().is_some_and(|x| (2..=32).contains(&x)), "2..=32".into()),
            "break_event" | "zone" => (v.is_string(), "a name".into()),
            "collider" => (one_of(&COLLIDERS), format!("one of {COLLIDERS:?}")),
            "spawn" => (v.is_string() || boolean(v).is_some(), "a name or true".into()),
            // Nothing in the engine reads a trigger of the model.
            "trigger" => (
                boolean(v) == Some(false),
                "no trigger in a model: write its box in story.ron, `on: Enter(Box(min: (..), max: (..)))`".into(),
            ),
            "kind" => (one_of(&kinds), format!("one of {kinds:?}")),
            "skeleton" => (one_of(&["humanoid"]), "\"humanoid\"".into()),
            key if dressing_key(key) => continue,
            "name" => (true, String::new()),
            _ => {
                report.warn(
                    error::EXTRAS_UNKNOWN,
                    object,
                    format!("extra `{key}`"),
                    format!("did you mean `{}`?", closest(key, &EXTRAS)),
                );
                continue;
            }
        };
        if !ok {
            report.error(error::EXTRAS_INVALID, object, format!("{key} = {v}"), want);
        }
    }
}

pub fn run(model: &Model, report: &mut Report) {
    for n in &model.nodes {
        check_extras(&n.name, &n.extras, report);
    }
    for m in &model.materials {
        check_extras(&m.name, &m.extras, report);
    }
    let props = props(&model.nodes);
    let mut seen = vec![false; model.meshes.len()];
    let mut total = 0u64;
    for (n, p) in model.nodes.iter().zip(&props) {
        let Some(m) = n.mesh.filter(|_| p.trigger.is_none()) else { continue };
        let mesh = &model.meshes[m];
        let triangles: usize = mesh.prims.iter().map(|p| p.triangles()).sum();
        total += triangles as u64;
        report.stats.objects += 1;
        // One report per mesh, however often it is placed.
        if std::mem::replace(&mut seen[m], true) {
            continue;
        }
        let kind = p.kind.as_deref().unwrap_or(if n.skin.is_some() { "character" } else { "prop" });
        let limit = report.profile.triangles(kind);
        if triangles > limit {
            report.error(
                error::TRIANGLE_BUDGET,
                &n.name,
                format!("{triangles} triangles"),
                format!("{limit} for kind `{kind}`; decimate to {limit}, or set extras kind if it is another kind"),
            );
        }
        let mut materials: Vec<Option<usize>> = mesh.prims.iter().map(|p| p.material).collect();
        materials.sort_unstable();
        materials.dedup();
        if materials.len() > MAX_MATERIALS {
            report.error(
                error::MATERIAL_BUDGET,
                &n.name,
                format!("{} materials", materials.len()),
                format!("{MAX_MATERIALS}; join them into one texture atlas"),
            );
        }
    }
    report.stats.triangles = total;
    if total > SCENE_TRIANGLES {
        report.warn(
            error::SCENE_OVER_BUDGET,
            "scene",
            format!("{total} triangles"),
            format!("{SCENE_TRIANGLES} visible at once; split into zones"),
        );
    }
    for s in &model.skins {
        if s.joints.len() > MAX_BONES {
            report.error(
                error::BONE_BUDGET,
                &s.name,
                format!("{} bones", s.joints.len()),
                format!("{MAX_BONES}; delete helper and finger bones"),
            );
        }
    }
    let humanoid: Vec<String> = ron::from_str(HUMANOID).expect("data/humanoid.ron is a list of strings");
    for n in &model.nodes {
        if n.extras.get("skeleton").and_then(Value::as_str) != Some("humanoid") {
            continue;
        }
        let Some(skin) = n.skin.and_then(|s| model.skins.get(s)) else {
            report.error(error::SKELETON_MISMATCH, &n.name, "no skin", "a skinned mesh");
            continue;
        };
        let have: Vec<&str> = skin.joints.iter().map(|j| model.nodes[j.0].name.as_str()).collect();
        let missing: Vec<&str> = humanoid.iter().map(String::as_str).filter(|b| !have.contains(b)).collect();
        if !missing.is_empty() {
            report.error(
                error::SKELETON_MISMATCH,
                &n.name,
                format!("missing bones {missing:?}"),
                "every humanoid bone (pack/data/humanoid.ron)",
            );
        }
    }
}
