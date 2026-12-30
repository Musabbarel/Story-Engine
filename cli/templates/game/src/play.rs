//! Plays the whole game without a window: the test that keeps it playable. It steers to places of the level, so
//! change the numbers when you move things.

use glam::{Vec3, vec3};
use story_engine::core::input::StepInput;
use story_engine::fps::{FirstPerson, Game, LOOK};

use crate::rules::{Coffee, SEAT};

struct Player(Game<Coffee>);

impl Player {
    /// One step with `action` pressed, `forward` on the walk axis and the mouse moved towards `look`. Only input
    /// moves the player, so the same steps replay the same.
    fn step(&mut self, action: Option<&str>, forward: f32, look: Option<Vec3>) {
        let mouse = look.map(|at| {
            let walker = &self.0.stage.walker;
            let to = at - (walker.player.position + vec3(0.0, 1.6, 0.0));
            let turn = (-to.x).atan2(-to.z) - walker.yaw;
            let turn = (turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            (-turn / LOOK, -(to.y.atan2(to.x.hypot(to.z)) - walker.pitch) / LOOK)
        });
        let map = self.0.action_map();
        let mut input = StepInput::default();
        let place = |names: &[String], name: &str| names.iter().position(|n| n == name).expect("in input.ron");
        if let Some(name) = action {
            let bit = 1 << place(map.action_names(), name);
            (input.held, input.pressed) = (bit, bit);
        }
        input.axes[place(map.axis_names(), "move_y")] = forward;
        if let Some((x, y)) = mouse {
            input.axes[place(map.axis_names(), "look_x")] = x;
            input.axes[place(map.axis_names(), "look_y")] = y;
        }
        self.0.step(&input);
    }

    fn wait(&mut self, seconds: f32) {
        for _ in 0..(seconds * 60.0) as u32 {
            self.step(None, 0.0, None);
        }
    }

    fn walk_to(&mut self, x: f32, z: f32) {
        for _ in 0..600 {
            let feet = self.0.position();
            if (x - feet.x).hypot(z - feet.z) < 0.15 {
                return;
            }
            self.step(None, 1.0, Some(vec3(x, feet.y + 1.6, z)));
        }
        panic!("cannot walk to ({x}, {z}), stuck at {}", self.0.position());
    }

    fn use_at(&mut self, at: Vec3) {
        // Twice: the second step corrects what the first left.
        self.step(None, 0.0, Some(at));
        self.step(None, 0.0, Some(at));
        self.wait(0.2);
        self.step(Some("use"), 0.0, None);
        self.wait(0.2);
    }

    fn crate_at(&self) -> Vec3 {
        let body = self.0.stage.props[self.0.rules.crate_prop].prop.body.expect("the crate");
        self.0.stage.bodies.get(body).expect("its body").pose().position()
    }

    /// Picks choice `line` of the running dialogue, once it is on screen.
    fn choose(&mut self, line: &str) {
        for _ in 0..900 {
            let story = &self.0.stage.story;
            let found = story.choices().iter().position(|c| story.text(c.line) == self.0.text(line));
            if let Some(i) = found {
                assert_eq!(i, self.0.stage.choice_focus, "scroll to it first");
                self.step(Some("use"), 0.0, None);
                return;
            }
            self.step(None, 0.0, None);
        }
        panic!("choice `{line}` never came");
    }
}

#[test]
fn from_the_start_to_the_end_screen() {
    let guard = vec3(4.0, 1.3, 0.0);
    let mut p = Player(crate::load().unwrap_or_else(|e| panic!("{e}")));
    let saves = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-saves");
    p.0.set_save_dir(&saves, "0.1.0").unwrap_or_else(|e| panic!("{e}"));

    p.wait(2.0);
    p.walk_to(0.0, -1.4);
    p.use_at(vec3(0.0, 1.1, -3.0));
    p.wait(2.0);
    p.walk_to(0.0, -3.8);
    p.walk_to(0.8, -3.85);
    p.use_at(vec3(1.8, 1.02, -3.85));
    assert!(p.0.rules.state.has_cup, "the coffee was not picked up");
    assert_eq!(p.0.stage.checkpoints, 1);

    // The rule moved the crate; a save and a load keep it there.
    let saved = p.0.rules.state;
    p.wait(1.0);
    let seat = p.crate_at();
    assert!(seat.distance(SEAT) < 0.2, "the crate is at {seat}");
    p.step(Some("load"), 0.0, None);
    assert!(p.0.rules.state.has_cup && p.0.rules.state.warm >= saved.warm, "{:?}", p.0.rules.state);
    assert!(p.crate_at().distance(seat) < 0.05, "after the load it is at {}", p.crate_at());

    p.walk_to(0.0, -3.8);
    p.walk_to(0.0, -1.5);
    p.walk_to(2.8, -0.3);
    p.use_at(guard);
    p.choose("choice.here");
    p.wait(10.0);
    assert!(p.0.ended, "no end screen");
    assert!(p.0.rules.state.warm > 0, "the test took too long to bring hot coffee");
    let (title, author) = p.0.credits();
    assert!(!title.is_empty() && !author.is_empty());
    story_engine::core::measure::section_begin();
    p.step(None, 0.0, None);
    p.0.draw_ui(60);
    assert_eq!(story_engine::core::measure::section_end(), 0);
    p.step(Some("load"), 0.0, None);
    assert!(!p.0.ended && p.0.rules.state.has_cup);
    let _ = std::fs::remove_dir_all(saves);
}
