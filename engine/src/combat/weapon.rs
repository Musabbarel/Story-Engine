//! The state machine of the held item: one `step` per 60 Hz tick. It plays nothing and hits
//! nothing; `WeaponOut` says what the game has to do this step.

use serde::{Deserialize, Serialize};

use super::Rng;
use super::item::{ActionDef, Clip, ClipName, Item, Marker, Markers};
use crate::core::error::{AngineError, SAVED_STATE_INVALID};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeaponState {
    #[default]
    Holstered,
    Drawing,
    Idle,
    Using,
    Reloading,
    Holstering,
}

/// Button input of one step. Everything but `use_held` is a press edge.
#[derive(Clone, Copy, Debug, Default)]
pub struct WeaponInput {
    pub draw: bool,
    pub holster: bool,
    pub use_pressed: bool,
    pub use_held: bool,
    pub reload: bool,
    /// Markers the animation player emitted for this item since the last step.
    pub markers: Markers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeaponOut {
    /// A state began: play its clip (`Item::clip`) and sound. A new shot enters `Using` again.
    pub entered: Option<WeaponState>,
    /// Fire one shot (all pellets) now.
    pub fire: bool,
    /// Use was pressed with an empty magazine.
    pub dry: bool,
    /// Throw a casing now.
    pub eject: bool,
    /// A new swing: forget who was hit.
    pub swing_started: bool,
    /// Sweep the blade this step.
    pub swinging: bool,
    /// Consume: apply the amount now.
    pub consumed: bool,
    /// Inspect or Event action began.
    pub used: bool,
    /// Rounds moved into the magazine this step.
    pub reloaded: u16,
}

/// Camera offset from recoil, radians. Add it to the view; it returns to zero by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Recoil {
    pub pitch: f32,
    pub yaw: f32,
}

/// Share of the recoil left after one step (recovery rate 8 per second).
const RECOVER: f32 = 0.875;

/// The longest `time` a save may hold: an hour of steps.
const MAX_TIME: u32 = 60 * 60 * 60;

/// Everything of a `Weapon` that a save keeps.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct WeaponSave {
    state: WeaponState,
    time: u32,
    ammo: u16,
    reserve: u16,
    buffer: u32,
    holster_wanted: bool,
    reload_wanted: bool,
    window_open: bool,
    done: bool,
    /// Pitch, yaw.
    recoil: [f32; 2],
    rng: u64,
}

/// One held item of one owner.
#[derive(Clone, Copy, Debug)]
pub struct Weapon {
    state: WeaponState,
    /// Steps spent in `state`.
    time: u32,
    /// Rounds in the magazine, or uses left.
    ammo: u16,
    reserve: u16,
    /// Steps the waiting use press still lives.
    buffer: u32,
    holster_wanted: bool,
    reload_wanted: bool,
    window_open: bool,
    /// Per `Using`/`Reloading`: the casing went out, the rounds went in.
    done: bool,
    recoil: Recoil,
    rng: Rng,
}

impl Weapon {
    /// Holstered, with a full magazine.
    pub fn new(item: &Item, seed: u64) -> Self {
        let (ammo, reserve) = match item.action {
            ActionDef::Shoot { magazine, reserve, .. } => (magazine, reserve),
            ActionDef::Consume { uses, .. } => (uses, 0),
            _ => (0, 0),
        };
        Self {
            state: WeaponState::Holstered,
            time: 0,
            ammo,
            reserve,
            buffer: 0,
            holster_wanted: false,
            reload_wanted: false,
            window_open: false,
            done: false,
            recoil: Recoil::default(),
            rng: Rng::new(seed),
        }
    }

    pub fn save(&self) -> WeaponSave {
        WeaponSave {
            state: self.state,
            time: self.time,
            ammo: self.ammo,
            reserve: self.reserve,
            buffer: self.buffer,
            holster_wanted: self.holster_wanted,
            reload_wanted: self.reload_wanted,
            window_open: self.window_open,
            done: self.done,
            recoil: [self.recoil.pitch, self.recoil.yaw],
            rng: self.rng.state(),
        }
    }

    /// Takes over a saved state of the same `item`. A save is untrusted: every field is checked
    /// first and a bad one changes nothing (E1302).
    pub fn restore(&mut self, item: &Item, save: &WeaponSave) -> Result<(), AngineError> {
        let full = Weapon::new(item, 0).ammo;
        let bad: Vec<&str> = [
            (save.time <= MAX_TIME, "time"),
            (save.ammo <= full, "ammo"),
            (save.buffer <= item.buffer, "buffer"),
            (save.recoil.iter().all(|v| v.is_finite()), "recoil"),
        ]
        .iter()
        .filter(|c| !c.0)
        .map(|c| c.1)
        .collect();
        if !bad.is_empty() {
            return Err(AngineError::new(SAVED_STATE_INVALID, "Weapon", bad.join(", "), "a save of this item"));
        }
        *self = Weapon {
            state: save.state,
            time: save.time,
            ammo: save.ammo,
            reserve: save.reserve,
            buffer: save.buffer,
            holster_wanted: save.holster_wanted,
            reload_wanted: save.reload_wanted,
            window_open: save.window_open,
            done: save.done,
            recoil: Recoil { pitch: save.recoil[0], yaw: save.recoil[1] },
            rng: Rng::new(save.rng),
        };
        Ok(())
    }

    pub fn state(&self) -> WeaponState {
        self.state
    }

    pub fn ammo(&self) -> u16 {
        self.ammo
    }

    pub fn reserve(&self) -> u16 {
        self.reserve
    }

    pub fn add_reserve(&mut self, rounds: u16) {
        self.reserve = self.reserve.saturating_add(rounds);
    }

    pub fn recoil(&self) -> Recoil {
        self.recoil
    }

    /// Half angle of the shot cone in radians, for the crosshair.
    pub fn spread(item: &Item) -> f32 {
        match item.action {
            ActionDef::Shoot { spread, .. } => spread,
            _ => 0.0,
        }
    }

    /// Advances one 60 Hz step. `item` must be the one given to `new`.
    pub fn step(&mut self, item: &Item, input: WeaponInput) -> WeaponOut {
        use WeaponState::*;
        let mut out = WeaponOut::default();
        self.recoil.pitch *= RECOVER;
        self.recoil.yaw *= RECOVER;

        if input.draw {
            self.holster_wanted = false;
            if matches!(self.state, Holstered | Holstering) {
                self.enter(Drawing, &mut out);
            }
        }
        if input.holster && !matches!(self.state, Holstered | Holstering) {
            (self.holster_wanted, self.reload_wanted, self.buffer) = (true, false, 0);
        }
        let usable = !matches!(self.state, Holstered | Holstering) && !self.holster_wanted;
        if input.use_pressed && usable {
            self.buffer = item.buffer;
        }
        if input.reload && usable && matches!(item.action, ActionDef::Shoot { .. }) {
            self.reload_wanted = true;
        }

        if out.entered.is_none() && !matches!(self.state, Holstered | Idle) {
            self.advance(item, input.markers, &mut out);
        }

        let inspecting = self.state == Using && item.action == ActionDef::Inspect;
        if self.holster_wanted && (matches!(self.state, Idle | Drawing | Reloading) || inspecting) {
            self.holster_wanted = false;
            self.enter(Holstering, &mut out);
        } else if inspecting && self.buffer > 0 && self.time > 0 {
            self.buffer = 0;
            self.enter(Idle, &mut out);
        } else if self.state == Idle {
            let reload = std::mem::take(&mut self.reload_wanted) && self.can_reload(item);
            let automatic = matches!(item.action, ActionDef::Shoot { automatic: true, .. });
            if reload {
                self.enter(Reloading, &mut out);
            } else if self.buffer > 0 || (automatic && input.use_held && self.ammo > 0) {
                self.start_use(item, &mut out);
            }
        }
        self.buffer = self.buffer.saturating_sub(1);
        out
    }

    fn enter(&mut self, state: WeaponState, out: &mut WeaponOut) {
        (self.state, self.time, self.done, self.window_open) = (state, 0, false, false);
        out.entered = Some(state);
    }

    fn can_reload(&self, item: &Item) -> bool {
        matches!(item.action, ActionDef::Shoot { magazine, .. } if self.ammo < magazine) && self.reserve > 0
    }

    fn start_use(&mut self, item: &Item, out: &mut WeaponOut) {
        self.buffer = 0;
        match item.action {
            ActionDef::Shoot { recoil, .. } => {
                if self.ammo == 0 {
                    out.dry = true;
                    if self.can_reload(item) {
                        self.enter(WeaponState::Reloading, out);
                    }
                    return;
                }
                self.ammo -= 1;
                self.enter(WeaponState::Using, out);
                out.fire = true;
                let clip = item.clips[ClipName::Use as usize];
                if !clip.is_some_and(|c| c.markers.has(Marker::Eject)) {
                    (out.eject, self.done) = (true, true);
                }
                self.recoil.pitch += recoil[0];
                self.recoil.yaw += recoil[1] * (self.rng.unit() * 2.0 - 1.0);
            }
            ActionDef::Consume { .. } => {
                if self.ammo == 0 {
                    out.dry = true;
                    return;
                }
                self.ammo -= 1;
                self.enter(WeaponState::Using, out);
            }
            ActionDef::Melee(_) => self.enter(WeaponState::Using, out),
            ActionDef::Inspect | ActionDef::Event(_) => {
                self.enter(WeaponState::Using, out);
                out.used = true;
            }
        }
    }

    /// One more step of a timed state.
    fn advance(&mut self, item: &Item, markers: Markers, out: &mut WeaponOut) {
        use WeaponState::*;
        self.time += 1;
        let clip = |name: ClipName| item.clips[name as usize];
        let steps = |c: Option<Clip>| c.map_or(1, |c| c.steps);
        let (length, end) = match self.state {
            Drawing => (steps(clip(ClipName::Draw)), Idle),
            Holstering => (steps(clip(ClipName::Holster)), Holstered),
            Reloading => (steps(clip(ClipName::Reload)), Idle),
            Using => match item.action {
                ActionDef::Shoot { interval, .. } => (interval, Idle),
                _ => (steps(clip(ClipName::Use)), Idle),
            },
            Holstered | Idle => return,
        };
        let over = self.time >= length;
        match (self.state, item.action) {
            (Using, ActionDef::Melee(m)) => {
                let marked = clip(ClipName::Use).map_or(Markers::NONE, |c| c.markers);
                let start =
                    if marked.has(Marker::HitStart) { markers.has(Marker::HitStart) } else { self.time == m.window.0 };
                if start {
                    (self.window_open, out.swing_started) = (true, true);
                }
                out.swinging = self.window_open;
                let stop =
                    if marked.has(Marker::HitEnd) { markers.has(Marker::HitEnd) } else { self.time >= m.window.1 };
                if stop {
                    self.window_open = false;
                }
            }
            (Using, ActionDef::Shoot { .. }) if !self.done && (markers.has(Marker::Eject) || over) => {
                (out.eject, self.done) = (true, true);
            }
            (Using, ActionDef::Consume { .. }) => out.consumed = over,
            (Reloading, ActionDef::Shoot { magazine, .. })
                if !self.done && (markers.has(Marker::ReloadDone) || over) =>
            {
                let rounds = (magazine - self.ammo).min(self.reserve);
                self.ammo += rounds;
                self.reserve -= rounds;
                (out.reloaded, self.done) = (rounds, true);
            }
            _ => {}
        }
        if over {
            self.enter(end, out);
        }
    }
}
