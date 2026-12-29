//! Word counts and validation shared with the package reader.
use super::{NONE, Package, ZoneRec};
pub const SKY_WIDTH: usize = 256;
pub const SKY_HEIGHT: usize = 128;
pub const CUBE: usize = 16;
pub const SKY: usize = SKY_WIDTH * SKY_HEIGHT;
pub const ENV: usize = SKY + 6 * CUBE * CUBE;
pub fn layers(b: &ZoneRec) -> usize {
    1 + b.switches.iter().filter(|&&i| i != NONE).count()
}
pub fn probes(b: &ZoneRec) -> usize {
    b.counts.into_iter().map(|v| v as usize).product()
}
pub fn words(b: &ZoneRec) -> usize {
    ENV + layers(b) * (2 * (b.side as usize).pow(2) + 6 * probes(b))
}
pub fn valid(p: &Package) -> bool {
    let mut offset = 0;
    let mut seen = std::collections::HashSet::new();
    for b in &p.lighting {
        let name = |i: u32| p.names.get(i as usize).is_some_and(|s| !s.is_empty());
        if !name(b.zone)
            || !seen.insert(p.name(b.zone))
            || b.offset as usize != offset
            || !b.side.is_power_of_two()
            || b.side > 4096
            || !b.origin.iter().all(|x| x.is_finite())
            || !(0.05..=1000.).contains(&b.spacing)
            || b.counts.contains(&0)
            || b.counts.into_iter().map(f64::from).product::<f64>() > 65536.
            || b.switches.iter().any(|&i| i != NONE && !name(i))
            || b.switches[1] != NONE && (b.switches[0] == NONE || p.name(b.switches[0]) == p.name(b.switches[1]))
        {
            return false;
        }
        offset += words(b);
        if offset > p.light_data.len() {
            return false;
        }
    }
    offset == p.light_data.len()
}
