use super::*;
use std::sync::Arc;

/// One entry per bone in skeleton order. Empty channels inherit the rest value.
#[derive(Default, Clone)]
pub struct Tracks {
    pub translation: Vec<(f32, Vec3)>,
    pub rotation: Vec<(f32, Quat)>,
    pub scale: Vec<(f32, Vec3)>,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Compression {
    pub source_bytes: usize,
    pub packed_bytes: usize,
    pub max_joint_error_mm: f32,
}

struct Channel<T> {
    times: Arc<[f32]>,
    values: Box<[T]>,
}
impl<T: Copy + PartialEq> Channel<T> {
    fn pack(keys: &[(f32, T)], rest: T, times: &mut Vec<Arc<[f32]>>, stats: &mut Compression) -> Self {
        stats.source_bytes += keys.len() * (4 + size_of::<T>());
        let keys = match keys.first() {
            Some((_, v)) if keys.iter().all(|k| k.1 == *v) => &keys[..usize::from(*v != rest)],
            _ => keys,
        };
        let values: Box<[T]> = keys.iter().map(|k| k.1).collect();
        stats.packed_bytes += size_of_val(&*values);
        let timed = if keys.len() > 1 { keys } else { &[] };
        let grid =
            times.iter().find(|a| a.iter().copied().eq(timed.iter().map(|k| k.0))).cloned().unwrap_or_else(|| {
                let a: Arc<[f32]> = timed.iter().map(|k| k.0).collect();
                stats.packed_bytes += 4 * a.len();
                times.push(a.clone());
                a
            });
        Self { times: grid, values }
    }
    fn sample(&self, t: f32, index: &mut usize, rest: T, mix: fn(T, T, f32) -> T) -> T {
        let a = &self.times;
        if a.is_empty() {
            return self.values.first().copied().unwrap_or(rest);
        }
        if t <= a[0] {
            *index = 0;
            return self.values[0];
        }
        let last = a.len() - 1;
        if t >= a[last] {
            *index = last - 1;
            return self.values[last];
        }
        let mut i = *index;
        if t >= a[i + 1] {
            i += 1
        }
        if t < a[i] || t >= a[i + 1] {
            i = a.partition_point(|v| *v <= t) - 1
        }
        *index = i;
        mix(self.values[i], self.values[i + 1], (t - a[i]) / (a[i + 1] - a[i]))
    }
}

struct Joint {
    translation: Channel<Vec3>,
    rotation: Channel<Quat>,
    scale: Channel<Vec3>,
}
#[derive(Clone)]
pub struct Clip {
    pub(super) rig: Skeleton,
    joints: Arc<[Joint]>,
    pub(super) duration: i64,
    stats: Compression,
}

// Integer clock makes 60 Hz, decimal event times and loop boundaries agree.
pub(super) const HZ: i64 = 60_000_000;
pub(super) fn ticks(seconds: f64) -> i64 {
    (seconds * HZ as f64).round() as i64
}
pub(super) type Cursor = [[usize; 3]; MAX_BONES];

impl Clip {
    pub fn new(rig: &Skeleton, duration: f64, tracks: &[Tracks]) -> Result<Self, EngineError> {
        let length = ticks(duration);
        let duration = duration as f32;
        if !(1..=i64::MAX / 4).contains(&length) || tracks.len() != rig.bones.len() {
            return Err(EngineError::new(
                ANIM_CLIP,
                "clip",
                format!("{duration}s, {} tracks", tracks.len()),
                format!("positive duration, {} tracks", rig.bones.len()),
            ));
        }
        fn valid<T>(keys: &[(f32, T)], d: f32, check: fn(T) -> bool) -> bool
        where
            T: Copy,
        {
            keys.iter().all(|(t, v)| (0.0..=d).contains(t) && check(*v)) && keys.windows(2).all(|k| k[0].0 < k[1].0)
        }
        let mut stats = Compression::default();
        let mut times = Vec::new();
        let mut joints = Vec::with_capacity(tracks.len());
        for (b, k) in rig.bones.iter().zip(tracks) {
            if !valid(&k.translation, duration, Vec3::is_finite)
                || !valid(&k.rotation, duration, Quat::is_normalized)
                || !valid(&k.scale, duration, Vec3::is_finite)
            {
                return Err(EngineError::new(ANIM_CLIP, &b.name, "TRS", ANIM_CLIP.fix));
            }
            joints.push(Joint {
                translation: Channel::pack(&k.translation, b.rest.translation, &mut times, &mut stats),
                rotation: Channel::pack(&k.rotation, b.rest.rotation, &mut times, &mut stats),
                scale: Channel::pack(&k.scale, b.rest.scale, &mut times, &mut stats),
            });
        }
        let mut clip = Self { rig: rig.clone(), joints: joints.into(), duration: length, stats };
        clip.stats.max_joint_error_mm = clip.measure_error(tracks, duration);
        Ok(clip)
    }
    // Compare in model space so a parent's angular error counts at the fingertips.
    fn measure_error(&self, tracks: &[Tracks], duration: f32) -> f32 {
        fn raw<T: Copy>(keys: &[(f32, T)], t: f32, rest: T, mix: fn(T, T, f32) -> T) -> T {
            let i = keys.partition_point(|k| k.0 <= t);
            if i == 0 {
                return keys.first().map_or(rest, |k| k.1);
            }
            let (start, a) = keys[i - 1];
            let Some(&(end, b)) = keys.get(i) else { return a };
            mix(a, b, (t - start) / (end - start))
        }
        let mut times = vec![0.0, duration];
        for k in tracks {
            times.extend(k.translation.iter().map(|k| k.0));
            times.extend(k.rotation.iter().map(|k| k.0));
            times.extend(k.scale.iter().map(|k| k.0));
        }
        times.sort_unstable_by(f32::total_cmp);
        times.dedup();
        let mut cursor = [[0; 3]; MAX_BONES];
        let mut source = [Transform::IDENTITY; MAX_BONES];
        let mut packed = source;
        let mut a = [Mat4::IDENTITY; MAX_BONES];
        let mut b = a;
        let mut worst = 0.0f32;
        for t in times.iter().copied().chain(times.windows(2).map(|w| w[0] + (w[1] - w[0]) * 0.5)) {
            for (i, k) in tracks.iter().enumerate() {
                let r = self.rig.bones[i].rest;
                source[i] = Transform {
                    translation: raw(&k.translation, t, r.translation, Vec3::lerp),
                    rotation: raw(&k.rotation, t, r.rotation, Quat::lerp),
                    scale: raw(&k.scale, t, r.scale, Vec3::lerp),
                };
            }
            self.sample(t, &mut cursor, &mut packed, u64::MAX, 1.0);
            self.rig.globals(&source, &mut a);
            self.rig.globals(&packed, &mut b);
            for i in 0..tracks.len() {
                worst = worst.max(a[i].w_axis.distance(b[i].w_axis));
            }
        }
        worst * 1000.0
    }
    pub fn compression(&self) -> Compression {
        self.stats
    }
    pub(super) fn sample(&self, t: f32, cursor: &mut Cursor, pose: &mut Pose, mask: u64, weight: f32) {
        for (i, j) in self.joints.iter().enumerate() {
            if mask & (1 << i) == 0 {
                continue;
            }
            let r = self.rig.bones[i].rest;
            let c = &mut cursor[i];
            let p = Transform {
                translation: j.translation.sample(t, &mut c[0], r.translation, Vec3::lerp),
                rotation: j.rotation.sample(t, &mut c[1], r.rotation, Quat::lerp),
                scale: j.scale.sample(t, &mut c[2], r.scale, Vec3::lerp),
            };
            pose[i] = if weight == 1.0 { p } else { pose[i].mix(p, weight) };
        }
    }
}
