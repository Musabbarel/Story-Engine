//! Skins and clips of a package as `anim` types.

use glam::{Mat4, Quat, Vec3, Vec4};

use super::{ChannelRec, NONE, Package};
use crate::anim::{Bone, Clip, Skeleton, Socket, Tracks, Transform};
use crate::core::error::{self, AngineError};

/// A skin whose joints are in an order that `Skeleton` accepts.
pub struct PackageSkin {
    pub skeleton: Skeleton,
    /// Node of each bone.
    pub nodes: Vec<u32>,
    /// Bone by joint number, as in the skin vertices of the package.
    pub remap: Vec<u8>,
    /// Place of the skeleton in the scene: what its root bones hang from.
    pub root: Mat4,
}

impl Package {
    pub fn skin_count(&self) -> usize {
        self.joints.last().map_or(0, |j| j.skin as usize + 1)
    }

    /// Plain nodes below a joint whose name starts with `socket_`.
    fn sockets(&self, joints: &[u32]) -> Vec<Socket> {
        let mut out = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let Some(name) = self.name(n.name).strip_prefix("socket_") else { continue };
            let Some(bone) = joints.iter().position(|&j| j == n.parent) else { continue };
            let t = self.local(i as u32);
            let offset = Mat4::from_scale_rotation_translation(t.scale, t.rotation, t.translation);
            out.push(Socket { name: name.into(), bone, offset });
        }
        out
    }

    fn local(&self, node: u32) -> Transform {
        let n = &self.nodes[node as usize];
        let rotation = Quat::from_array(n.r).normalize();
        Transform { translation: Vec3::from(n.t), rotation, scale: Vec3::from(n.s) }
    }

    /// World matrix of a node in the pose of the file.
    pub fn node_world(&self, node: u32) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        let mut at = node;
        while at != NONE {
            let t = self.local(at);
            m = Mat4::from_scale_rotation_translation(t.scale, t.rotation, t.translation) * m;
            at = self.nodes[at as usize].parent;
        }
        m
    }

    /// A node `socket_NAME` directly below a joint becomes the socket `NAME`. E0430 when a joint hangs from another one through a node that is no joint, or when root joints hang from
    /// different nodes.
    pub fn skin(&self, skin: usize) -> Result<PackageSkin, AngineError> {
        let joints: Vec<_> = self.joints.iter().filter(|j| j.skin as usize == skin).collect();
        // Nodes are parent-first, so sorting by node puts parents first here too.
        let mut order: Vec<usize> = (0..joints.len()).collect();
        order.sort_by_key(|&i| joints[i].node);
        let nodes: Vec<u32> = order.iter().map(|&i| joints[i].node).collect();
        let bone_of = |node: u32| nodes.iter().position(|&n| n == node);
        let unsupported = |node: u32, what: &str, limit: &str| {
            let name = self.name(self.nodes[node as usize].name);
            Err(AngineError::new(error::SKIN_UNSUPPORTED, format!("skin {skin}, joint {name}"), what, limit))
        };
        let mut root = None;
        let mut bones = Vec::with_capacity(joints.len());
        for (i, &node) in nodes.iter().enumerate() {
            let above = self.nodes[node as usize].parent;
            let parent = if above == NONE { None } else { bone_of(above) };
            if parent.is_none() {
                let mut up = above;
                while up != NONE {
                    if bone_of(up).is_some() {
                        return unsupported(node, "a node between two joints", "joints directly below joints");
                    }
                    up = self.nodes[up as usize].parent;
                }
                if *root.get_or_insert(above) != above {
                    return unsupported(node, "another parent than the first root joint", "one common parent");
                }
            }
            let inverse_bind = Mat4::from_cols_array(&joints[order[i]].inverse_bind);
            let name = self.name(self.nodes[node as usize].name).to_owned();
            bones.push(Bone { name, parent, rest: self.local(node), inverse_bind });
        }
        let mut remap = vec![0; joints.len()];
        for (bone, &joint) in order.iter().enumerate() {
            remap[joint] = bone as u8;
        }
        let root = root.filter(|&n| n != NONE).map_or(Mat4::IDENTITY, |n| self.node_world(n));
        Ok(PackageSkin { skeleton: Skeleton::new(bones, self.sockets(&nodes))?, nodes, remap, root })
    }

    /// Names of the clips, by clip number.
    pub fn clip_names(&self) -> impl Iterator<Item = &str> {
        let mut next = 0;
        self.channels.iter().filter_map(move |c| {
            let first = c.clip == next;
            next += u32::from(first);
            first.then(|| self.name(c.clip_name))
        })
    }

    /// Clip number `clip` for a skin. Channels of nodes that are not its bones are left out.
    pub fn clip(&self, clip: usize, skin: &PackageSkin) -> Result<Clip, AngineError> {
        let channels = || self.channels.iter().filter(|c| c.clip as usize == clip);
        let times = |c: &ChannelRec| &self.anim[c.first_time as usize..][..c.count as usize];
        let mut tracks = vec![Tracks::default(); skin.nodes.len()];
        for c in channels() {
            let Some(bone) = skin.nodes.iter().position(|&n| n == c.node) else { continue };
            let track = &mut tracks[bone];
            let width = if c.path == 1 { 4 } else { 3 };
            let values = &self.anim[c.first_value as usize..][..c.count as usize * width];
            let (times, step) = (times(c), c.step == 1);
            match c.path {
                0 => track.translation = keys(times, values, step, Vec3::from_slice),
                1 => track.rotation = keys(times, values, step, |v| Quat::from_vec4(Vec4::from_slice(v)).normalize()),
                _ => track.scale = keys(times, values, step, Vec3::from_slice),
            }
        }
        let end = channels().filter_map(|c| times(c).last().copied()).fold(1.0 / 60.0, f32::max);
        Clip::new(&skin.skeleton, f64::from(end), &tracks)
    }
}

/// `anim` blends between keys, so a held value gets a second key right before the next one.
fn keys<T: Copy>(times: &[f32], values: &[f32], step: bool, read: impl Fn(&[f32]) -> T) -> Vec<(f32, T)> {
    let width = values.len() / times.len().max(1);
    let mut out: Vec<(f32, T)> = Vec::with_capacity(times.len() * 2);
    for (&t, v) in times.iter().zip(values.chunks_exact(width.max(1))) {
        if let Some(&(before, held)) = out.last().filter(|_| step) {
            let just_before = t - 1e-4;
            if just_before > before {
                out.push((just_before, held));
            }
        }
        out.push((t, read(v)));
    }
    out
}
