//! Kinematic capsule character, moved once per fixed 60 Hz step.

use glam::{Vec2, Vec3};

use super::bodies::Bodies;
use super::body::{Body, BodyDesc, Motion};
use super::shape::{Layers, Pose, Radians, Shape, SurfaceId};
use super::world::{Filter, Hit, ObjectId, Overlap, Scene, StaticWorld};
use crate::core::error::{AngineError, CHARACTER_CONFIG_INVALID, SAVED_STATE_INVALID};
use crate::core::pool::Handle;
use crate::core::step::FixedStep;
use serde::{Deserialize, Serialize};

/// Point, normal, (0 triangle, 1 solid, 2 moving), its index, surface.
pub(crate) type GroundSave = ([f32; 3], [f32; 3], u8, u32, u16);

/// Everything of a `physics::Character` that a save keeps. Its body is saved with `Bodies`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CharacterSave {
    pub(crate) position: [f32; 3],
    pub(crate) velocity: [f32; 3],
    pub(crate) wish: [f32; 3],
    pub(crate) ground: Option<GroundSave>,
    pub(crate) crouching: bool,
    pub(crate) walk_speed: f32,
    #[serde(default)]
    pub(crate) jump: JumpState,
    #[serde(default)]
    pub(crate) eye: EyeState,
}

/// Jump timers, counted in steps.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub(crate) struct JumpState {
    /// Airborne steps in which a jump is still allowed.
    coyote: u8,
    /// Steps a pressed jump still waits for the ground.
    buffer: u8,
    /// In the air because of a jump.
    jumping: bool,
    /// The key was let go since the last press.
    released: bool,
}

/// Where the eyes are, apart from the feet.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub(crate) struct EyeState {
    /// Metres below standing eye height, now and a step ago.
    drop: f32,
    previous: f32,
    /// Depth of the running landing dip, metres, and its age in steps.
    dip: f32,
    age: u8,
}

/// Length of a landing dip, down and up again.
const DIP_STEPS: u8 = 15;
/// Falls slower than this make no dip, metres per second. A step down is slower.
const DIP_FROM: f32 = 2.0;
/// Metres of dip per metre per second above `DIP_FROM`.
const DIP_PER_SPEED: f32 = 0.025;

/// Whole 60 Hz steps in `seconds`.
fn steps(seconds: f32) -> u8 {
    (seconds * 60.0).round().clamp(0.0, 254.0) as u8
}

/// Contacts handled in one move. The motion left after the last one is dropped.
const MAX_PLANES: usize = 6;
/// Added to `step_height`, so a step of exactly that height is climbed despite rounding.
const STEP_SLACK: f32 = 0.01;
/// Overlaps up to this depth are left alone; deeper ones are pushed out. Metres.
const PUSH_OUT_DEPTH: f32 = 1e-3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterConfig {
    /// Metres.
    pub radius: f32,
    /// Full standing height, metres.
    pub height: f32,
    /// Full crouched height, metres. At least `2 * radius`.
    pub crouch_height: f32,
    /// Metres per second.
    pub walk_speed: f32,
    pub crouch_speed: f32,
    /// Upward speed at the start of a jump, metres per second.
    pub jump_speed: f32,
    /// Its weight on what it stands on is `mass * gravity`. Metres per second squared, positive.
    pub gravity: f32,
    /// Pull while moving up and while falling, metres per second squared. Falling harder than rising
    /// keeps a jump from feeling floaty.
    pub rise_gravity: f32,
    pub fall_gravity: f32,
    /// Letting the jump key go on the way up caps the upward speed at this share of `jump_speed`, 0..=1.
    pub jump_cut: f32,
    /// Seconds after walking off an edge in which a jump still works.
    pub coyote_time: f32,
    /// Seconds a jump pressed before landing is remembered.
    pub jump_buffer: f32,
    /// Eye height above the feet while standing, metres. Crouching lowers it by `height - crouch_height`.
    pub eye_height: f32,
    /// Seconds the eyes take between standing and crouched.
    pub crouch_time: f32,
    /// Deepest camera dip on landing, metres; 0 switches it off. Only `landing_dip` reads it.
    pub dip_depth: f32,
    /// How fast input changes the horizontal velocity in the air, metres per second squared.
    pub air_acceleration: f32,
    /// Highest step climbed or walked down without falling, metres.
    pub step_height: f32,
    /// Steepest ground that can be stood on.
    pub slope_limit: Radians,
    /// Kilograms. Weighs down the body it stands on.
    pub mass: f32,
    /// How hard it pushes bodies in its way, newtons. 300 moves a wooden crate of up to 50 kg.
    pub push_force: f32,
    pub layers: Layers,
    pub collides_with: Layers,
}

impl Default for CharacterConfig {
    fn default() -> Self {
        Self {
            radius: 0.35,
            height: 1.8,
            crouch_height: 1.0,
            walk_speed: 4.5,
            crouch_speed: 2.25,
            jump_speed: 5.5,
            gravity: 9.81,
            rise_gravity: 15.5,
            fall_gravity: 21.0,
            jump_cut: 0.5,
            coyote_time: 0.1,
            jump_buffer: 0.1,
            eye_height: 1.65,
            crouch_time: 0.15,
            dip_depth: 0.08,
            air_acceleration: 10.0,
            step_height: 0.3,
            slope_limit: Radians::from_degrees(45.0),
            mass: 75.0,
            push_force: 300.0,
            layers: Layers::DEFAULT,
            collides_with: Layers::ALL,
        }
    }
}

/// What the player or the AI wants in this step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CharacterInput {
    /// Wanted direction in world X and Z. Length 1 is full speed; longer is clamped.
    pub walk: Vec2,
    /// The jump key went down in this step.
    pub jump: bool,
    /// The jump key went up in this step: a jump still rising is cut short.
    pub jump_released: bool,
    /// Held to stay crouched. After release the character stands up once there is room.
    pub crouch: bool,
}

/// What happened in one step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CharacterEvents {
    pub jumped: bool,
    pub landed: bool,
    pub hit_wall: bool,
    pub hit_ceiling: bool,
}

/// What the character stands on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    /// Where the capsule touches it.
    pub point: Vec3,
    pub normal: Vec3,
    pub object: ObjectId,
    pub surface: SurfaceId,
}

impl From<Hit> for Ground {
    fn from(h: Hit) -> Self {
        Self { point: h.point, normal: h.normal, object: h.object, surface: h.surface }
    }
}

#[derive(Clone, Debug)]
pub struct Character {
    /// The lowest point of the capsule. Write it to teleport.
    pub position: Vec3,
    /// Metres per second, relative to the ground it stands on. On the ground it follows the input and
    /// `y` is 0.
    pub velocity: Vec3,
    /// The body that other bodies bump into and queries hit.
    body: Handle<Body>,
    filter: Filter,
    ground: Option<Ground>,
    crouching: bool,
    jump: JumpState,
    eye: EyeState,
    /// Velocity asked for in the last step.
    wish: Vec3,
    config: CharacterConfig,
    /// Cosine of the slope limit: the lowest walkable `normal.y`.
    walkable_y: f32,
    standing: Shape,
    crouched: Shape,
    /// Slightly smaller than `standing`, so touching the floor or a wall does not block standing up.
    standing_room: Shape,
}

/// Outcome of a collide-and-slide move.
struct Slide {
    position: Vec3,
    /// The wanted motion with everything removed that points into a contact.
    motion: Vec3,
    ground: Option<Ground>,
    last_hit: Option<Hit>,
    /// Everything it ran into on the way.
    hits: [Option<Hit>; MAX_PLANES],
    events: CharacterEvents,
}

impl Character {
    /// Takes one slot in `bodies` for its own body.
    pub fn new(config: CharacterConfig, position: Vec3, bodies: &mut Bodies) -> Result<Self, AngineError> {
        let c = &config;
        let degrees = c.slope_limit.get().to_degrees();
        for (name, value, min, max) in [
            ("crouch_height", c.crouch_height, 2.0 * c.radius, c.height),
            ("walk_speed", c.walk_speed, 0.0, f32::MAX),
            ("crouch_speed", c.crouch_speed, 0.0, f32::MAX),
            ("jump_speed", c.jump_speed, 0.0, f32::MAX),
            ("gravity", c.gravity, 0.0, f32::MAX),
            ("rise_gravity", c.rise_gravity, 0.0, f32::MAX),
            ("fall_gravity", c.fall_gravity, 0.0, f32::MAX),
            ("jump_cut", c.jump_cut, 0.0, 1.0),
            ("coyote_time", c.coyote_time, 0.0, 1.0),
            ("jump_buffer", c.jump_buffer, 0.0, 1.0),
            ("eye_height", c.eye_height, c.height - c.crouch_height, c.height),
            ("crouch_time", c.crouch_time, 0.0, 1.0),
            ("dip_depth", c.dip_depth, 0.0, 0.5),
            ("air_acceleration", c.air_acceleration, 0.0, f32::MAX),
            ("mass", c.mass, 1.0, f32::MAX),
            ("push_force", c.push_force, 0.0, f32::MAX),
            ("step_height", c.step_height, 0.0, c.height),
            ("slope_limit (degrees)", degrees, 0.0, 89.0),
            ("position.x", position.x, f32::MIN, f32::MAX),
            ("position.y", position.y, f32::MIN, f32::MAX),
            ("position.z", position.z, f32::MIN, f32::MAX),
        ] {
            if !(min..=max).contains(&value) {
                let limit = format!("{min}..={max}");
                return Err(AngineError::new(CHARACTER_CONFIG_INVALID, name, value.to_string(), limit));
            }
        }
        let standing = Shape::capsule(c.radius, c.height)?;
        let up = Pose::at(Vec3::Y * (0.5 * c.height));
        let mut desc = BodyDesc::kinematic(standing.clone(), Pose::at(position));
        desc.parts[0] = Some((standing.clone(), up));
        (desc.layers, desc.collides_with) = (c.layers, c.collides_with);
        let Some(body) = bodies.spawn(&desc) else {
            let limit = "a free slot in Bodies";
            return Err(AngineError::new(CHARACTER_CONFIG_INVALID, "Character::new", "no free slot", limit));
        };
        Ok(Self {
            position,
            velocity: Vec3::ZERO,
            body,
            filter: Filter { layers: c.collides_with, exclude: Some(Bodies::object(body)) },
            ground: None,
            crouching: false,
            jump: JumpState::default(),
            eye: EyeState::default(),
            wish: Vec3::ZERO,
            walkable_y: c.slope_limit.get().cos(),
            standing,
            crouched: Shape::capsule(c.radius, c.crouch_height)?,
            standing_room: Shape::capsule(c.radius * 0.995, c.height - 0.01 * c.radius)?,
            config,
        })
    }

    /// Metres per second from the next step on, for running and walking. A negative or
    /// non-finite speed changes nothing.
    pub fn set_walk_speed(&mut self, speed: f32) {
        if speed.is_finite() && speed >= 0.0 {
            self.config.walk_speed = speed;
        }
    }

    pub fn save(&self) -> CharacterSave {
        let ground = self.ground.map(|g| {
            let (kind, index) = match g.object {
                ObjectId::Triangle(i) => (0, i),
                ObjectId::Solid(i) => (1, i),
                ObjectId::Moving(i) => (2, i),
            };
            (g.point.into(), g.normal.into(), kind, index, g.surface.0)
        });
        CharacterSave {
            position: self.position.into(),
            velocity: self.velocity.into(),
            wish: self.wish.into(),
            ground,
            crouching: self.crouching,
            walk_speed: self.config.walk_speed,
            jump: self.jump,
            eye: self.eye,
        }
    }

    /// Takes over a saved state and moves its own body there. Restore `bodies` before this. A save
    /// is untrusted: every field is checked first and a bad one changes nothing (E1302).
    pub fn restore(&mut self, save: &CharacterSave, bodies: &mut Bodies) -> Result<(), AngineError> {
        let crouched = self.crouching;
        self.read_state(save)?;
        if crouched != self.crouching {
            bodies.replace_shape(self.body, self.shape(), Pose::at(Vec3::Y * (0.5 * self.height())));
        }
        bodies.set_ignored(self.body, self.ground.map(|g| g.object));
        if bodies.get(self.body).is_some_and(|b| b.pose().position() != self.position) {
            bodies.teleport(self.body, Pose::at(self.position));
        }
        Ok(())
    }

    /// Bind to a restored pool without teleporting or invalidating its contact cache.
    pub fn adopt(&mut self, save: &CharacterSave, body: Handle<Body>, bodies: &Bodies) -> Result<(), AngineError> {
        let mut candidate = self.clone();
        candidate.read_state(save)?;
        if !bodies.matches_character(body, candidate.shape(), candidate.position) {
            return Err(AngineError::new(SAVED_STATE_INVALID, "Character", "body", "matching kinematic capsule"));
        }
        candidate.bind(body);
        *self = candidate;
        Ok(())
    }
    pub(crate) fn bind(&mut self, body: Handle<Body>) {
        self.body = body;
        self.filter.exclude = Some(Bodies::object(body));
    }
    pub(crate) fn read_state(&mut self, save: &CharacterSave) -> Result<(), AngineError> {
        let finite = |v: &[f32; 3]| v.iter().all(|x| x.is_finite());
        let bad: Vec<&str> = [
            (finite(&save.position), "position"),
            (finite(&save.velocity), "velocity"),
            (finite(&save.wish), "wish"),
            (save.ground.is_none_or(|g| finite(&g.0) && finite(&g.1) && g.2 < 3), "ground"),
            (save.walk_speed.is_finite() && save.walk_speed >= 0.0, "walk_speed"),
            (
                [save.eye.drop, save.eye.previous, save.eye.dip].iter().all(|v| (0.0..=self.config.height).contains(v)),
                "eye",
            ),
        ]
        .iter()
        .filter(|c| !c.0)
        .map(|c| c.1)
        .collect();
        if !bad.is_empty() {
            return Err(AngineError::new(SAVED_STATE_INVALID, "Character", bad.join(", "), "finite numbers"));
        }

        (self.position, self.velocity) = (save.position.into(), save.velocity.into());
        (self.wish, self.crouching) = (save.wish.into(), save.crouching);
        self.config.walk_speed = save.walk_speed;
        (self.jump, self.eye) = (save.jump, save.eye);
        self.ground = save.ground.map(|(point, normal, kind, index, surface)| {
            let object = match kind {
                0 => ObjectId::Triangle(index),
                1 => ObjectId::Solid(index),
                _ => ObjectId::Moving(index),
            };
            Ground { point: point.into(), normal: normal.into(), object, surface: SurfaceId(surface) }
        });
        Ok(())
    }

    /// `None` in the air.
    pub const fn ground(&self) -> Option<Ground> {
        self.ground
    }
    /// Also true while a low ceiling prevents standing up.
    pub const fn is_crouching(&self) -> bool {
        self.crouching
    }
    /// Current full height in metres. The eyes are a little below `position + height`.
    pub const fn height(&self) -> f32 {
        if self.crouching { self.config.crouch_height } else { self.config.height }
    }
    /// Eyes above `position` in metres, `alpha` of the way from the step before to the last one. Moves
    /// smoothly between standing and crouched.
    pub fn eye_height(&self, alpha: f32) -> f32 {
        self.config.eye_height - (self.eye.previous + (self.eye.drop - self.eye.previous) * alpha)
    }
    /// How far a camera sits below the eyes just after a landing, metres. For drawing only: leaving it
    /// out changes nothing in the simulation.
    pub fn landing_dip(&self, alpha: f32) -> f32 {
        if self.eye.age >= DIP_STEPS {
            return 0.0;
        }
        let t = (f32::from(self.eye.age) + alpha) / f32::from(DIP_STEPS);
        self.eye.dip * (t.min(1.0) * std::f32::consts::PI).sin().max(0.0)
    }
    /// Current capsule; with `pose`, what other objects should collide with.
    pub const fn shape(&self) -> &Shape {
        if self.crouching { &self.crouched } else { &self.standing }
    }
    pub fn pose(&self) -> Pose {
        self.pose_at(self.position)
    }
    fn pose_at(&self, position: Vec3) -> Pose {
        Pose::at(position + Vec3::Y * (0.5 * self.height()))
    }

    /// An impulse from outside in newton seconds, such as the push of `Explosives::step`. An upward part lifts the
    /// character off the ground; without one a character on the ground keeps its feet. At most 15 m/s.
    pub fn knock(&mut self, impulse: Vec3) {
        if !impulse.is_finite() {
            return;
        }
        self.velocity += (impulse / self.config.mass).clamp_length_max(15.0);
        if impulse.y > 0.0 {
            self.ground = None;
        }
    }

    /// Its body: despawn it together with the character.
    pub const fn body(&self) -> Handle<Body> {
        self.body
    }

    /// Advances one 60 Hz step. Call it after `Bodies::step`. Never allocates.
    ///
    /// Bodies in the way are pushed, moving ground carries the character, and it weighs on what it
    /// stands on.
    pub fn step(&mut self, world: &StaticWorld, bodies: &mut Bodies, input: CharacterInput) -> CharacterEvents {
        let dt = FixedStep::dt_seconds();
        let was_crouching = self.crouching;
        let carried = self.ground.map_or(Vec3::ZERO, |g| {
            let under = bodies.handle(g.object).and_then(|h| bodies.get(h));
            under.map_or(Vec3::ZERO, |b| {
                let v = b.velocity_at(g.point);
                // A loose body may drag the character along, but not throw it into the air.
                if b.motion() == Motion::Dynamic { Vec3::new(v.x, 0.0, v.z) } else { v }
            })
        });
        let scene = Scene { world, moving: bodies.colliders() };
        let (events, hits) = self.advance(scene, carried, input);

        for hit in hits.into_iter().flatten() {
            self.push(bodies, &hit, dt);
        }
        let under = self.ground.and_then(|g| Some((bodies.handle(g.object)?, g.point)));
        if let Some((under, point)) = under
            && let Some(b) = bodies.get(under)
        {
            // Standing still on something that sleeps leaves it asleep.
            let busy = events.landed || self.velocity != Vec3::ZERO;
            if b.motion() == Motion::Dynamic && (busy || !b.is_asleep()) {
                bodies.apply_impulse(under, Vec3::NEG_Y * (self.config.mass * self.config.gravity * dt), point);
            }
        }
        if self.crouching != was_crouching {
            bodies.replace_shape(self.body, self.shape(), Pose::at(Vec3::Y * (0.5 * self.height())));
        }
        // The two must not press on each other: the character already follows what it stands on.
        bodies.set_ignored(self.body, self.ground.map(|g| g.object));
        // Placed, not moved: a body with a speed of its own would push everything with unlimited force.
        if bodies.get(self.body).is_some_and(|b| b.pose().position() != self.position) {
            bodies.teleport(self.body, Pose::at(self.position));
        }
        events
    }

    /// Speeds up a body that is in the way, up to the character's own speed or strength.
    fn push(&self, bodies: &mut Bodies, hit: &Hit, dt: f32) {
        let Some((handle, b)) = bodies.handle(hit.object).and_then(|h| Some((h, bodies.get(h)?))) else { return };
        let into = -Vec3::new(hit.normal.x, 0.0, hit.normal.z).normalize_or_zero();
        let missing = (self.wish - b.velocity_at(hit.point)).dot(into);
        if b.motion() == Motion::Dynamic && missing > 0.0 {
            let impulse = (missing * b.mass()).min(self.config.push_force * dt);
            bodies.apply_impulse(handle, into * impulse, hit.point);
        }
    }

    /// The step without its effect on bodies. `carried` is the velocity of the ground.
    pub(super) fn advance(
        &mut self,
        scene: Scene,
        carried: Vec3,
        input: CharacterInput,
    ) -> (CharacterEvents, [Option<Hit>; MAX_PLANES]) {
        let dt = FixedStep::dt_seconds();
        if carried != Vec3::ZERO {
            self.position = self.slide(scene, self.position, carried * dt, true).position;
        }
        self.push_out(scene);
        self.crouching = input.crouch || (self.crouching && !self.has_standing_room(scene));

        let speed = if self.crouching { self.config.crouch_speed } else { self.config.walk_speed };
        let walk = if input.walk.is_finite() { input.walk.clamp_length_max(1.0) * speed } else { Vec2::ZERO };
        let walk = Vec3::new(walk.x, 0.0, walk.y);
        self.wish = walk;

        let was_grounded = self.ground.is_some();
        let mut events = CharacterEvents::default();
        let c = &self.config;
        let jump = &mut self.jump;
        if input.jump {
            (jump.buffer, jump.released) = (steps(c.jump_buffer) + 1, false);
        }
        jump.released |= input.jump_released;
        if was_grounded {
            (jump.coyote, jump.jumping) = (steps(c.coyote_time), false);
        }
        if jump.buffer > 0 && (was_grounded || jump.coyote > 0) {
            self.velocity.y = c.jump_speed;
            self.ground = None;
            (jump.buffer, jump.coyote, jump.jumping) = (0, 0, true);
            events.jumped = true;
        } else {
            jump.buffer = jump.buffer.saturating_sub(1);
            if !was_grounded {
                jump.coyote = jump.coyote.saturating_sub(1);
            }
        }
        if jump.jumping && jump.released {
            self.velocity.y = self.velocity.y.min(c.jump_speed * c.jump_cut);
        }
        let falling = -self.velocity.y;
        let hits = if let Some(ground) = self.ground {
            self.walk(scene, walk, ground, dt, &mut events)
        } else {
            if was_grounded {
                self.velocity += carried;
            }
            // Without input the horizontal speed is kept, so jumps and slides keep their momentum.
            if walk != Vec3::ZERO {
                let flat = Vec3::new(self.velocity.x, 0.0, self.velocity.z);
                self.velocity += (walk - flat).clamp_length_max(self.config.air_acceleration * dt);
            }
            self.fly(scene, dt, &mut events)
        };
        if was_grounded && self.ground.is_none() && !events.jumped {
            self.velocity += carried;
        }
        events.landed = self.ground.is_some() && !was_grounded;
        self.move_eyes(events.landed, falling);
        (events, hits)
    }

    fn move_eyes(&mut self, landed: bool, falling: f32) {
        let c = &self.config;
        let low = c.height - c.crouch_height;
        let target = if self.crouching { low } else { 0.0 };
        let pace = low / f32::from(steps(c.crouch_time).max(1));
        let eye = &mut self.eye;
        eye.previous = eye.drop;
        eye.drop += (target - eye.drop).clamp(-pace, pace);
        eye.age = eye.age.saturating_add(1);
        if landed && falling > DIP_FROM {
            (eye.dip, eye.age) = (((falling - DIP_FROM) * DIP_PER_SPEED).min(c.dip_depth), 0);
        }
    }

    /// Moves out of objects that moved into the capsule since the last step.
    fn push_out(&mut self, scene: Scene) {
        for _ in 0..4 {
            let mut deepest = [Overlap::NONE];
            scene.overlap(self.shape(), self.pose(), self.filter, &mut deepest);
            let [o] = deepest;
            if o.depth <= PUSH_OUT_DEPTH {
                return;
            }
            // As a slide, so the way out of one object does not lead through another.
            self.position = self.slide(scene, self.position, o.normal * o.depth, true).position;
        }
    }

    fn has_standing_room(&self, scene: Scene) -> bool {
        let pose = Pose::at(self.position + Vec3::Y * (0.5 * self.config.height));
        scene.overlap(&self.standing_room, pose, self.filter, &mut [Overlap::NONE]) == 0
    }

    /// One step on the ground: slide, climb a step if blocked, then follow the ground down.
    fn walk(
        &mut self,
        scene: Scene,
        walk: Vec3,
        ground: Ground,
        dt: f32,
        events: &mut CharacterEvents,
    ) -> [Option<Hit>; MAX_PLANES] {
        // Keep the heading and the speed, and tilt the motion to run along the slope.
        let normal = ground.normal;
        let tilted = Vec3::new(walk.x, -(normal.x * walk.x + normal.z * walk.z) / normal.y, walk.z);
        let delta = tilted.normalize_or_zero() * walk.length() * dt;
        let from = self.position;
        let slide = self.slide(scene, from, delta, true);
        *events = slide.events;
        (self.position, self.velocity) = (slide.position, slide.motion / dt);
        if let Some(stepped) = self.step_up(scene, from, delta, &slide, ground.point.y) {
            (self.position, self.velocity) = (stepped, walk);
            events.hit_wall = false;
        }
        self.velocity.y = 0.0;

        let below = self.follow_down(scene, self.position);
        self.ground = below.as_ref().and_then(|s| s.ground);
        if let Some(below) = below {
            self.position = below.position;
        } else {
            // Off a ledge or on a steep slope: gravity takes over. The walk is already done.
            let walked = self.velocity;
            self.velocity = Vec3::ZERO;
            self.fly(scene, dt, events);
            self.velocity += walked;
        }
        slide.hits
    }

    /// One step in the air: gravity, then slide along whatever is hit until ground is found.
    fn fly(&mut self, scene: Scene, dt: f32, events: &mut CharacterEvents) -> [Option<Hit>; MAX_PLANES] {
        let c = &self.config;
        self.velocity.y -= if self.velocity.y > 0.0 { c.rise_gravity } else { c.fall_gravity } * dt;
        let delta = self.velocity * dt;
        let slide = self.slide(scene, self.position, delta, false);
        self.position = slide.position;
        self.velocity = slide.motion / dt;
        self.ground = slide.ground;
        if let (None, Some(hit)) = (slide.ground, slide.last_hit) {
            // Wedged between slopes that are each too steep: held up, so it counts as ground.
            // Otherwise the character could never jump out.
            if delta.y < 0.0 && slide.motion.y >= -1e-3 * delta.length() {
                self.ground = Some(Ground { normal: Vec3::Y, ..Ground::from(hit) });
            }
        }
        if self.ground.is_some() {
            self.velocity.y = 0.0;
        }
        events.hit_wall |= slide.events.hit_wall;
        events.hit_ceiling |= slide.events.hit_ceiling;
        slide.hits
    }

    /// Moves by `delta`, turning along each contact. While `walking`, slopes that are too steep act
    /// as vertical walls. In the air, contact with walkable ground ends the fall.
    fn slide(&self, scene: Scene, mut position: Vec3, delta: Vec3, walking: bool) -> Slide {
        let mut wanted = delta;
        let mut left = 1.0;
        let mut planes = [Vec3::ZERO; MAX_PLANES];
        let mut count = 0;
        let mut events = CharacterEvents::default();
        let (mut ground, mut last_hit, mut hits) = (None, None, [None; MAX_PLANES]);
        while count < MAX_PLANES {
            let motion = clip(wanted, &planes[..count]) * left;
            let length = motion.length();
            if length < 1e-7 {
                break;
            }
            let hit = scene.sweep_free(self.shape(), self.pose_at(position), motion, length, self.filter);
            let Some(hit) = hit else {
                position += motion;
                break;
            };
            let part = hit.distance / length;
            position += motion * part;
            left *= 1.0 - part;
            last_hit = Some(hit);
            hits[count] = last_hit;

            let mut normal = hit.normal;
            let wall = Vec3::new(normal.x, 0.0, normal.z).normalize_or_zero();
            let steep = normal.y < self.walkable_y;
            if !walking && ground.is_none() && wanted.y <= 0.0 {
                ground = self.ground_at(scene, hit, position);
                if ground.is_some() {
                    wanted.y = 0.0;
                }
            }
            if steep && ground.is_none() {
                events.hit_ceiling |= normal.y < -0.1;
                events.hit_wall |= normal.y >= -0.1;
                if normal.y > 0.0 {
                    if walking {
                        normal = wall;
                    } else {
                        // Slide down it, but never use horizontal speed to run up it.
                        wanted -= wall * wanted.dot(wall).min(0.0);
                    }
                }
            }
            planes[count] = normal;
            count += 1;
        }
        Slide { position, motion: clip(wanted, &planes[..count]), ground, last_hit, hits, events }
    }

    /// The ground within step height below `from`. A slide, because on the way down the capsule may
    /// brush the edge of the next step up.
    fn follow_down(&self, scene: Scene, from: Vec3) -> Option<Slide> {
        let reach = self.config.step_height + STEP_SLACK;
        Some(self.slide(scene, from, Vec3::NEG_Y * reach, false)).filter(|s| s.ground.is_some())
    }

    /// Up, across, down. Returns the new position if that gets further than `slide` did.
    fn step_up(&self, scene: Scene, from: Vec3, delta: Vec3, slide: &Slide, tread: f32) -> Option<Vec3> {
        if !slide.events.hit_wall {
            return None;
        }
        let filter = self.filter;
        let reach = self.config.step_height + STEP_SLACK;
        let up =
            scene.sweep_free(self.shape(), self.pose_at(from), Vec3::Y, reach, filter).map_or(reach, |h| h.distance);
        let across = Vec3::new(delta.x, 0.0, delta.z);
        let over = self.slide(scene, from + Vec3::Y * up, across, true).position;
        let down = self.follow_down(scene, over)?;
        // Compare the steps themselves: the round underside sinks below an edge it rests on.
        let climbable = down.ground?.point.y - tread <= reach;
        let landing = down.position;
        // A few percent more is only the nudge of a triangle seam in the wall.
        let gain = (landing - slide.position).dot(across.normalize_or_zero());
        (climbable && gain > 0.05 * across.length()).then_some(landing)
    }

    /// The ground under a contact made at `position`, or `None` when it is too steep to stand on.
    fn ground_at(&self, scene: Scene, hit: Hit, position: Vec3) -> Option<Ground> {
        if hit.normal.y >= self.walkable_y {
            return Some(hit.into());
        }
        if hit.normal.y <= 0.0 || hit.point.y - position.y > self.config.step_height + STEP_SLACK {
            return None;
        }
        // On an edge the contact normal leans although the step itself is flat. Look at the
        // surface 1 cm in from the edge.
        let inward = -Vec3::new(hit.normal.x, 0.0, hit.normal.z).normalize_or_zero() * 0.01;
        let from = hit.point + inward + Vec3::Y * 0.05;
        let top = scene.raycast(from, Vec3::NEG_Y, 0.1, self.filter)?;
        let same_edge = (top.point.y - hit.point.y).abs() <= 0.015;
        (!top.started_inside && same_edge && top.normal.y >= self.walkable_y).then(|| top.into())
    }
}

/// The motion closest to `v` that points into none of the planes: `v` itself, or `v` along one
/// plane, or along the crease of two, or nothing. Solving for all planes at once is what keeps the
/// character still in a corner instead of bouncing between two walls.
fn clip(v: Vec3, planes: &[Vec3]) -> Vec3 {
    let tolerance = -1e-6 * v.length();
    let allowed = |m: Vec3| planes.iter().all(|n| m.dot(*n) >= tolerance);
    if allowed(v) {
        return v;
    }
    let mut best = Vec3::ZERO;
    let mut consider = |m: Vec3| {
        if m.length_squared() > best.length_squared() && allowed(m) {
            best = m;
        }
    };
    for (i, a) in planes.iter().enumerate() {
        consider(v - *a * v.dot(*a));
        for b in &planes[..i] {
            let crease = a.cross(*b).normalize_or_zero();
            consider(crease * v.dot(crease));
        }
    }
    best
}
