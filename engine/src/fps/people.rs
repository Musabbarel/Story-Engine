//! The animated bodies of NPCs.

use glam::{Mat4, Quat, Vec3};

use super::level::Rig;
use super::sound::Cues;
use crate::anim::{AnimEvent, LookAt, Palette, Player, Update};
use crate::core::error::AngineError;
use crate::core::event::EventQueue;
use crate::npc::{NpcEvent, Npcs};

/// One NPC's animation; index as in `Npcs`.
pub struct Person {
    pub player: Player,
    pub action: u16,
    /// Position and yaw before the last step, for drawing between steps.
    pub previous: (Vec3, f32),
    pub dead: bool,
}

/// A `Person` per NPC, idle. The rig needs the action `idle`; `death` is played if it has one.
pub fn people(npcs: &Npcs, rig: &Rig) -> Result<Vec<Person>, AngineError> {
    let idle = rig
        .character
        .action("idle")
        .ok_or_else(|| super::level::fail("person actions", "no idle", "an action idle"))?;
    Ok((0..npcs.len())
        .map(|i| Person {
            player: Player::new(i as u32, idle),
            action: u16::MAX,
            previous: (npcs.position(i), npcs.anim(i).yaw),
            dead: false,
        })
        .collect())
}

/// Before `Npcs::step`.
pub fn remember(people: &mut [Person], npcs: &Npcs) {
    for (i, a) in people.iter_mut().enumerate() {
        a.previous = (npcs.position(i), npcs.anim(i).yaw);
    }
}

/// After the step's damage: clips, head turn and death. Footsteps go into `cues` as `step_sound`.
pub fn animate(
    people: &mut [Person],
    npcs: &mut Npcs,
    rig: &Rig,
    events: &mut EventQueue<AnimEvent>,
    footstep_event: Option<usize>,
    step_sound: usize,
    cues: &mut Cues,
) {
    while let Some(e) = npcs.events.drain().next() {
        if let NpcEvent::Died { npc } = e {
            let actor = &mut people[usize::from(npc)];
            actor.dead = true;
            if let Some(a) = rig.character.action("death") {
                actor.player.play(a);
                actor.player.set_speed(1.0);
            }
        }
    }
    let bones = (rig.skeleton.bone("neck"), rig.skeleton.bone("head"));
    for (i, actor) in people.iter_mut().enumerate() {
        if !actor.dead {
            let anim = npcs.anim(i);
            if anim.action != actor.action {
                actor.action = anim.action;
                if let Some(a) = rig.character.action(npcs.action_name(i, anim.action)) {
                    actor.player.play(a);
                }
            }
            actor.player.set_speed(f64::from(anim.rate));
            actor.player.look = match bones {
                (Some(neck), Some(head)) => Some(LookAt {
                    neck,
                    head,
                    // Character space: undo the body's yaw.
                    direction: anim.look.map_or(Vec3::ZERO, |d| Quat::from_rotation_y(-anim.yaw) * d),
                    yaw_limit: 1.2,
                    pitch_limit: 0.6,
                    response: 8.0,
                }),
                _ => None,
            };
        }
        actor.player.step(Update::Full, events);
        let at = npcs.position(i);
        // Markers of a clip blended out after a stop are still steps; a corpse makes none.
        let feet = events.drain().filter(|e| Some(e.event) == footstep_event).count();
        if feet > 0 && !actor.dead {
            cues.push(step_sound, at);
        }
    }
}

/// (index, model matrix, bone palette, dead) of every person between the last two steps.
pub fn poses(
    people: &[Person],
    npcs: &Npcs,
    armature: Mat4,
    alpha: f32,
    mut emit: impl FnMut(usize, Mat4, &Palette, bool),
) {
    let mut palette = Palette::default();
    for (i, a) in people.iter().enumerate() {
        let (from, from_yaw) = a.previous;
        let turn = (npcs.anim(i).yaw - from_yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        let model = Mat4::from_rotation_translation(
            Quat::from_rotation_y(from_yaw + turn * alpha),
            from.lerp(npcs.position(i), alpha),
        );
        a.player.render(alpha, &mut palette);
        emit(i, model * armature, &palette, a.dead);
    }
}
