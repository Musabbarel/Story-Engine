//! The packer's break material numbers and the engine's enum agree.

use story_engine::fracture::Material;
use story_engine_pack::checks::BREAK_MATERIALS;

#[test]
fn every_break_material_number_means_its_name() {
    // The packer stores the index in `BREAK_MATERIALS` plus one.
    for (i, name) in BREAK_MATERIALS.iter().enumerate() {
        let material = Material::from_code(i as u32 + 1).expect("a known number");
        assert_eq!(format!("{material:?}").to_lowercase(), *name);
    }
    assert_eq!(Material::from_code(BREAK_MATERIALS.len() as u32 + 1), None);
}
