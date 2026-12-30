use glam::Vec3;

use super::*;
use crate::core::measure;

const PASSPORT: [(&str, &str); 3] = [
    ("story.ron", include_str!("../../examples/passport/story.ron")),
    ("lang/en.ron", include_str!("../../examples/passport/lang/en.ron")),
    ("lang/tr.ron", include_str!("../../examples/passport/lang/tr.ron")),
];
const SCRIPT: &str = include_str!("../../examples/passport/play/script.ron");

fn passport() -> Story {
    let mut s = Story::from_sources(&PASSPORT).unwrap();
    let name = s.id(Space::Text, "player").unwrap();
    s.set_text(name, "Deniz");
    s
}

/// A story from one data body; every `k.*` text key used is added automatically.
fn build(body: &str) -> Result<Story, Errors> {
    let data = format!("({body})");
    let mut lang = String::from("{");
    let mut seen = Vec::new();
    for part in data.split('"') {
        if part.starts_with("k.") && !seen.contains(&part) {
            seen.push(part);
            lang += &format!("\"{part}\": \"text {part}\",");
        }
    }
    lang.push('}');
    Story::from_sources(&[("s.ron", &data), ("lang/en.ron", &lang)])
}

fn story(body: &str) -> Story {
    build(body).unwrap()
}

fn drain(s: &mut Story) -> Vec<StoryEvent> {
    s.events.drain().collect()
}

fn run(s: &mut Story, input: Input, steps: u32) -> Vec<StoryEvent> {
    let mut out = Vec::new();
    for _ in 0..steps {
        s.step(&input);
        out.extend(drain(s));
    }
    out
}

fn idle(s: &mut Story, steps: u32) -> Vec<StoryEvent> {
    run(s, Input::default(), steps)
}

fn flag(s: &Story, name: &str) -> i32 {
    s.flag(s.id(Space::Flag, name).unwrap())
}

fn raise(s: &mut Story, name: &str) {
    s.raise(s.id(Space::Event, name).unwrap());
}

fn count(events: &[StoryEvent], f: impl Fn(&StoryEvent) -> bool) -> usize {
    events.iter().filter(|e| f(e)).count()
}

fn final_state(s: &Story) -> (Vec<i32>, Vec<bool>, Vec<bool>, Vec<bool>) {
    (s.flags.clone(), s.items.clone(), s.used_nodes.clone(), s.used_choices.clone())
}

// ---------------------------------------------------------------- passport scene

const TRANSCRIPT: &str = "\
[   0.02] dialogue greet start\n\
[   0.02] Guard: Good evening, Deniz. Passport, please.\n\
[   2.75] dialogue greet end\n\
[   2.77] prompt: Hand over passport\n\
[   3.77] used counter\n\
[   3.77] item - passport\n\
[   3.77] sequence inspect start\n\
[   3.77] control locked\n\
[   3.77] camera booth\n\
[   3.77] anim guard take_passport\n\
[   3.77] move guard to counter in 1.0s\n\
[   4.25] anim guard study\n\
[   6.23] dialogue border start\n\
[   6.25] voice vo_purpose\n\
[   6.25]   Purpose of visit?\n\
[   7.85] choices: [ ] Tourism  [ ] Work  [x] Slip him a banknote (Not enough money)\n\
[   7.95]   Everything is in order. You may pass.\n\
[  10.63] dialogue border end\n\
[  10.63] sound stamp\n\
[  10.63] item + passport\n\
[  10.63] checkpoint border_passed\n\
[  10.63] sound barrier_motor\n\
[  10.63] event barrier_open\n\
[  10.63] anim guard raise_barrier\n\
[  11.62] control free\n\
[  11.62] sequence inspect end\n\
flags: papers_ok=1 money=0 said_work=1\n\
items: passport\n\
";

#[test]
fn passport_transcript_is_exact_and_repeatable() {
    let a = play(&mut passport(), SCRIPT).unwrap();
    assert_eq!(a, TRANSCRIPT, "\n{a}");
    assert_eq!(a, play(&mut passport(), SCRIPT).unwrap());
}

#[test]
fn passport_in_turkish_uses_turkish_text() {
    let script = SCRIPT.replacen('[', "[Lang(\"tr\"),", 1);
    let t = play(&mut passport(), &script).unwrap();
    assert!(t.contains("Nöbetçi: İyi akşamlar Deniz. Pasaport, lütfen."), "{t}");
    assert!(t.contains("choices: [ ] Turizm  [ ] İş  [x] Eline para sıkıştır (Yeterli paran yok)"), "{t}");
}

/// Plays the scene up to the start of the inspection sequence.
fn at_sequence() -> Story {
    let mut s = passport();
    play(&mut s, r#"[At((0,0,0)), Settle, Look("counter", 1.2), Hold(1.1), LookAway]"#).unwrap();
    assert!(s.sequence.is_some() && s.control_locked());
    s
}

fn finish(s: &mut Story, skip: bool) {
    let work = s.id(Space::Line, "choice.work").unwrap();
    for n in 0..3000 {
        let choose = s.choices().iter().position(|c| c.line == work);
        s.step(&Input { choose, skip: skip && n == 0, ..Input::default() });
        drain(s);
    }
    assert!(s.idle() && !s.control_locked());
}

#[test]
fn skipping_leaves_the_same_flags_and_items_as_watching() {
    let (mut watched, mut skipped) = (at_sequence(), at_sequence());
    finish(&mut watched, false);
    finish(&mut skipped, true);
    assert_eq!(final_state(&watched), final_state(&skipped));
    assert_eq!(flag(&skipped, "papers_ok"), 1);
    assert_eq!(flag(&skipped, "said_work"), 1);
    assert!(skipped.has_item(0));
}

#[test]
fn skip_is_fast_and_silent() {
    let mut s = at_sequence();
    let ev = run(&mut s, Input { skip: true, ..Input::default() }, 1);
    // One real step reaches the player's choice.
    assert!(!s.choices().is_empty());
    assert_eq!(count(&ev, |e| matches!(e, StoryEvent::Voice(_) | StoryEvent::Subtitle { .. })), 0);
}

#[test]
fn save_and_load_mid_sequence_and_mid_dialogue_give_the_same_ending() {
    let mut reference = at_sequence();
    finish(&mut reference, false);
    // 30: sequence before the dialogue. 200: in the question. 400: choices open.
    for cut in [30, 200, 400] {
        let mut s = at_sequence();
        idle(&mut s, cut);
        let text = ron::to_string(&s.save()).unwrap();
        let saved: SaveState = ron::from_str(&text).unwrap();
        let mut loaded = passport();
        loaded.restore(&saved).unwrap();
        assert_eq!(loaded.save(), saved, "cut {cut}");
        finish(&mut loaded, false);
        finish(&mut s, false);
        assert_eq!(final_state(&loaded), final_state(&reference), "cut {cut}");
        assert_eq!(final_state(&s), final_state(&reference), "cut {cut}");
    }
}

#[test]
fn loading_a_cutscene_save_does_not_fire_its_start_again() {
    let s = at_sequence();
    let mut loaded = passport();
    loaded.restore(&s.save()).unwrap();
    let ev = idle(&mut loaded, 60);
    assert_eq!(count(&ev, |e| matches!(e, StoryEvent::SequenceStart(_) | StoryEvent::DialogueStart(0))), 0);
}

#[test]
fn loading_inside_a_volume_invents_no_enter_and_keeps_once_used() {
    let data = r#"events: ["e"], flags: [Int("n", 0)], triggers: [
        (id: "once", on: Enter(Sphere(center: (0,0,0), radius: 1)), do: [Add("n", 1)]),
        (id: "again", on: Enter(Sphere(center: (0,0,0), radius: 1)), repeat: 0.0, do: [Add("n", 10)])]"#;
    let mut s = story(data);
    idle(&mut s, 2);
    assert_eq!(flag(&s, "n"), 11);
    let mut loaded = story(data);
    loaded.restore(&s.save()).unwrap();
    idle(&mut loaded, 2);
    assert_eq!(flag(&loaded, "n"), 11);
    // Leaving and coming back is a real enter; the once trigger stays used.
    run(&mut loaded, Input { player: Vec3::new(9.0, 0.0, 0.0), ..Input::default() }, 1);
    idle(&mut loaded, 1);
    assert_eq!(flag(&loaded, "n"), 21);
}

#[test]
fn skip_never_softlocks_and_returns_control() {
    let mut s = story(
        r#"flags: [Bool("door", false), Bool("done", false)], events: ["go", "never"], actors: [(id: "a", name: "k.a")],
        dialogues: [(id: "d", nodes: [(id: "n", speaker: "a", line: "k.line")])],
        triggers: [(id: "t", on: Event("go"), do: [StartSequence("q")])],
        sequences: [(id: "q", tracks: [[Lock, Do([StartDialogue("d")]), WaitDialogue("d"), WaitFor(Flag("door")),
            Do([Set("done", true)])]])]"#,
    );
    raise(&mut s, "go");
    idle(&mut s, 2);
    assert!(s.control_locked());
    let ev = run(&mut s, Input { skip: true, ..Input::default() }, 1);
    assert!(!s.control_locked(), "{ev:?}");
    assert_eq!(flag(&s, "done"), 0);
    s.set_flag(s.id(Space::Flag, "door").unwrap(), 1);
    idle(&mut s, 2);
    assert_eq!(flag(&s, "done"), 1);
    assert!(s.idle() && !s.control_locked());
}

#[test]
fn holding_the_button_across_a_sequence_never_interacts() {
    let data = r#"flags: [Int("n", 0)], events: ["go"], points: ["p"],
        interactables: [(id: "i", prompt: "k.p", distance: 2, kind: Hold(0.1), do: [Add("n", 1)]),
                        (id: "j", prompt: "k.q", distance: 2, kind: Press, do: [Add("n", 100)])],
        triggers: [(id: "t", on: Event("go"), repeat: 0.0, do: [StartSequence("q")])],
        sequences: [(id: "q", tracks: [[Lock, Wait(1.0), Unlock]]), ]"#;
    for skip in [false, true] {
        for target in [0, 1] {
            let mut s = story(data);
            let look = Some((target, 1.0));
            let held = Input { look, use_held: true, ..Input::default() };
            run(&mut s, Input { look, ..Input::default() }, 2);
            raise(&mut s, "go");
            run(&mut s, held, 3);
            run(&mut s, Input { skip, ..held }, 1);
            run(&mut s, held, 120);
            assert_eq!(flag(&s, "n"), 0, "skip {skip} target {target}");
            run(&mut s, Input { look, ..Input::default() }, 1);
            run(&mut s, held, 10);
            assert_ne!(flag(&s, "n"), 0);
        }
    }
}

#[test]
fn hold_as_press_makes_every_hold_a_press() {
    let body = r#"flags: [Int("n", 0)], interactables: [(id: "i", prompt: "k.p", distance: 2, kind: Hold(5), do: [Add("n", 1)])]"#;
    for (config, want) in [("", 0), ("config: (hold_as_press: true), ", 1)] {
        let mut s = story(&format!("{config}{body}"));
        let look = Some((0, 1.0));
        run(&mut s, Input { look, ..Input::default() }, 1);
        run(&mut s, Input { look, use_held: true, ..Input::default() }, 1);
        assert_eq!(flag(&s, "n"), want);
    }
}

// ---------------------------------------------------------------- parts

#[test]
fn conditions_and_actions_run_in_fifo_order() {
    let mut s = story(
        r#"flags: [Bool("a", false), Int("n", 0), Bool("ok", false)], items: [(id: "key", name: "k.key")], events: ["go", "out"],
        triggers: [
          (id: "start", on: Event("go"), do: [GiveItem("key"), Set("a", true), Emit("out"), SetInt("n", 5)]),
          (id: "react", on: Flag("a"), do: [TakeItem("key"), Add("n", 100)]),
          (id: "cond", on: Flag("n"), repeat: 0.0, do: [Set("ok", true)],
           when: All([Is("n", Eq, 105), Not(HasItem("key")), Any([Flag("a"), Is("n", Lt, 0)])]))]"#,
    );
    raise(&mut s, "go");
    let ev = drain(&mut s);
    let out = s.id(Space::Event, "out").unwrap();
    // react's actions run after the whole start list.
    assert_eq!(ev, [StoryEvent::ItemGiven(0), StoryEvent::Game(out), StoryEvent::ItemTaken(0)]);
    assert_eq!(flag(&s, "n"), 105);
    assert_eq!(flag(&s, "ok"), 1);
}

#[test]
fn endless_action_and_node_loops_stop_with_e0614() {
    let mut s = story(
        r#"flags: [Bool("a", false)], triggers: [
          (id: "on", on: Flag("a"), repeat: 0.0, when: Flag("a"), do: [Set("a", false)]),
          (id: "off", on: Flag("a"), repeat: 0.0, when: Not(Flag("a")), do: [Set("a", true)])]"#,
    );
    s.set_flag(0, 1);
    assert_eq!(drain(&mut s), [StoryEvent::Error("E0614")]);
    let mut s = story(
        r#"flags: [Bool("stop", false)], events: ["go"], triggers: [(id: "t", on: Event("go"), do: [StartDialogue("d")])],
        dialogues: [(id: "d", nodes: [(id: "a", next: "b"), (id: "b", branches: [(when: Not(Flag("stop")), next: "a")])])]"#,
    );
    raise(&mut s, "go");
    assert!(idle(&mut s, 1).contains(&StoryEvent::Error("E0614")));
    assert!(s.idle());
}

#[test]
fn triggers_exit_timer_cooldown_enable() {
    let mut s = story(
        r#"flags: [Int("exit", 0), Int("tick", 0), Int("cool", 0), Int("late", 0)], events: ["hit", "arm"], triggers: [
          (id: "exit", on: Exit(Box(min: (-1,-1,-1), max: (1,1,1))), do: [Add("exit", 1)]),
          (id: "tick", on: Timer(0.5), repeat: 0.5, do: [Add("tick", 1)]),
          (id: "cool", on: Event("hit"), repeat: 1.0, do: [Add("cool", 1)]),
          (id: "arm", on: Event("arm"), do: [Enable("late")]),
          (id: "late", on: Timer(0.5), enabled: false, do: [Add("late", 1)])]"#,
    );
    idle(&mut s, 29);
    assert_eq!(flag(&s, "tick"), 0);
    idle(&mut s, 1);
    assert_eq!(flag(&s, "tick"), 1);
    idle(&mut s, 60);
    assert_eq!((flag(&s, "tick"), flag(&s, "late"), flag(&s, "exit")), (2, 0, 0));
    run(&mut s, Input { player: Vec3::new(5.0, 0.0, 0.0), ..Input::default() }, 1);
    assert_eq!(flag(&s, "exit"), 1);
    for (steps, want) in [(30, 1), (30, 1), (0, 2)] {
        raise(&mut s, "hit");
        assert_eq!(flag(&s, "cool"), want);
        idle(&mut s, steps);
    }
    raise(&mut s, "arm");
    idle(&mut s, 30);
    assert_eq!(flag(&s, "late"), 1);
}

const TALK: &str = r#"flags: [Int("money", 0), Int("end", 0)], actors: [(id: "a", name: "k.a"), (id: "b", name: "k.b")],
    events: ["talk", "cut"],
    triggers: [(id: "t", on: Event("talk"), repeat: 0.0, do: [StartDialogue("d")]),
               (id: "c", on: Event("cut"), repeat: 0.0, do: [StartDialogue("other")])],
    dialogues: [
      (id: "d", on_interrupt: Resume, nodes: [
        (id: "hi", speaker: "a", line: "k.hi", once: true, next: "ask"),
        (id: "ask", speaker: "a", line: "k.ask", choices: [
            (line: "k.pay", when: Is("money", Ge, 1), disabled: "k.poor", do: [SetInt("end", 1)]),
            (line: "k.secret", when: Is("money", Ge, 9)),
            (line: "k.one", once: true, do: [SetInt("end", 2)]),
            (line: "k.no", do: [SetInt("end", 3)])],
          timeout: (seconds: 2, choice: "k.no"))]),
      (id: "other", nodes: [(id: "x", speaker: "b", line: "k.other")])]"#;

#[test]
fn choices_hidden_disabled_once_and_timeout() {
    let mut s = story(TALK);
    let open = |s: &Story| {
        s.choices().iter().map(|c| (s.name(Space::Line, c.line).to_owned(), c.disabled.is_some())).collect::<Vec<_>>()
    };
    raise(&mut s, "talk");
    while s.choices().is_empty() {
        idle(&mut s, 1);
    }
    assert_eq!(open(&s), [("k.pay".into(), true), ("k.one".into(), false), ("k.no".into(), false)]);
    // A disabled choice cannot be picked.
    run(&mut s, Input { choose: Some(0), ..Input::default() }, 1);
    assert_eq!(s.choices().len(), 3);
    run(&mut s, Input { choose: Some(1), ..Input::default() }, 1);
    assert_eq!(flag(&s, "end"), 2);
    idle(&mut s, 60);
    raise(&mut s, "talk");
    let ev = idle(&mut s, 1);
    let hi = s.id(Space::Line, "k.hi").unwrap();
    assert_eq!(count(&ev, |e| matches!(e, StoryEvent::Subtitle { line, .. } if *line == hi)), 0, "once line repeated");
    while s.choices().is_empty() {
        idle(&mut s, 1);
    }
    assert_eq!(open(&s).len(), 2);
    idle(&mut s, 119);
    assert!(!s.choices().is_empty());
    idle(&mut s, 2);
    assert_eq!(flag(&s, "end"), 3);
}

#[test]
fn interrupt_rules_resume_restart_drop() {
    for (rule, resumed) in [("Resume", Some("k.ask")), ("Restart", Some("k.ask")), ("Drop", None)] {
        let mut s = story(&TALK.replace("on_interrupt: Resume", &format!("on_interrupt: {rule}")));
        raise(&mut s, "talk");
        while s.choices().is_empty() {
            idle(&mut s, 1);
        }
        raise(&mut s, "cut");
        assert!(s.choices().is_empty());
        let ev = idle(&mut s, 400);
        let lines: Vec<&str> = ev
            .iter()
            .filter_map(|e| match e {
                StoryEvent::Subtitle { line, .. } => Some(s.name(Space::Line, *line)),
                _ => None,
            })
            .collect();
        // The once line "k.hi" is skipped on Restart too.
        assert_eq!(lines.get(1).copied(), resumed, "{rule}: {lines:?}");
    }
}

#[test]
fn interaction_focus_hold_cancel_single_fire_inspect() {
    let mut s = story(
        r#"flags: [Int("n", 0), Bool("open", false)], interactables: [
          (id: "btn", prompt: "k.btn", distance: 2, kind: Press, do: [Add("n", 1)]),
          (id: "lever", prompt: "k.lever", distance: 2, kind: Hold(0.5), do: [Add("n", 10)], once: true),
          (id: "door", prompt: "k.door", distance: 2, kind: Press, when: Flag("open"), disabled: "k.locked"),
          (id: "hidden", prompt: "k.h", distance: 2, kind: Press, when: Flag("open")),
          (id: "note", prompt: "k.note", distance: 2, kind: Inspect("k.body"), do: [Add("n", 100)])]"#,
    );
    let at = |id, held| Input { look: Some((id, 1.0)), use_held: held, ..Input::default() };
    assert_eq!(count(&run(&mut s, Input { look: Some((0, 3.0)), ..Input::default() }, 1), |_| true), 0);
    run(&mut s, at(0, false), 1);
    run(&mut s, at(0, true), 30);
    assert_eq!(flag(&s, "n"), 1, "one press fires once");
    run(&mut s, at(1, false), 1);
    run(&mut s, at(1, true), 15);
    assert!(s.hold_progress() > 0.4);
    let ev = run(&mut s, at(1, false), 1);
    assert_eq!(ev, [StoryEvent::HoldCancelled(1)]);
    run(&mut s, at(1, true), 90);
    assert_eq!(flag(&s, "n"), 11);
    let ev = run(&mut s, at(2, false), 1);
    assert!(matches!(ev[..], [StoryEvent::Prompt { id: 2, disabled: Some(_), .. }]), "{ev:?}");
    run(&mut s, at(2, true), 1);
    assert_eq!(run(&mut s, at(3, false), 1), [StoryEvent::PromptHidden]);
    run(&mut s, at(4, false), 1);
    let open = run(&mut s, at(4, true), 5);
    assert_eq!(count(&open, |e| matches!(e, StoryEvent::InspectOpen(_))), 1);
    run(&mut s, at(4, false), 1);
    assert_eq!(run(&mut s, at(4, true), 5), [StoryEvent::InspectClose]);
    assert_eq!(flag(&s, "n"), 111);
}

#[test]
fn subtitles_queue_by_priority_page_split_and_name_on_change() {
    let mut s = story(
        r#"config: (chars_per_line: 10, lines_per_page: 1), actors: [(id: "a", name: "k.a"), (id: "b", name: "k.b")], events: ["go", "talk"],
        triggers: [(id: "t", on: Event("go"), do: [Bark("a", "k.first"), Bark("a", "k.second"), Bark("b", "k.third")]),
                   (id: "u", on: Event("talk"), do: [StartDialogue("d")])],
        dialogues: [(id: "d", nodes: [(id: "n", speaker: "b", line: "k.talk")])]"#,
    );
    raise(&mut s, "go");
    let mut ev = drain(&mut s);
    ev.extend(idle(&mut s, 10));
    raise(&mut s, "talk");
    ev.extend(idle(&mut s, 900));
    let shown: Vec<(&str, u16, bool)> = ev
        .iter()
        .filter_map(|e| match e {
            StoryEvent::Subtitle { line, page, show_name, .. } => Some((s.name(Space::Line, *line), *page, *show_name)),
            _ => None,
        })
        .collect();
    // "text k.first" is two pages of at most 10 characters. The dialogue line jumps the barks,
    // the interrupted bark (priority 0) is dropped.
    assert_eq!(shown[..3], [("k.first", 0, true), ("k.talk", 0, true), ("k.talk", 1, false)], "{shown:?}");
    assert_eq!(shown[3], ("k.second", 0, true));
    assert_eq!(shown[5], ("k.third", 0, true));
    assert_eq!(shown.len(), 7);
}

#[test]
fn line_length_follows_reading_speed_voice_and_limits() {
    let len = |extra: &str| {
        let mut s = story(&format!(
            r#"actors: [(id: "a", name: "k.a")], events: ["go"], sounds: [(id: "v", seconds: 12)],
            triggers: [(id: "t", on: Event("go"), do: [StartDialogue("d")])],
            dialogues: [(id: "d", nodes: [(id: "n", speaker: "a", line: "k.x"{extra})])]"#
        ));
        raise(&mut s, "go");
        let mut shown = 0;
        let mut total = 0;
        while !s.idle() {
            s.step(&Input::default());
            total += 1;
            shown += u32::from(s.subtitle().is_some());
        }
        (shown, total)
    };
    // "text k.x": 8 chars / 17 + 0.5 s hold = 58 steps.
    assert_eq!(len(""), (58, 59));
    assert_eq!(len(", duration: 3.0"), (58, 181));
    // Text never stays longer than 7 s, the line still lasts as long as the voice.
    assert_eq!(len(", voice: \"v\""), (58, 721));
}

#[test]
fn missing_translation_warns_and_falls_back() {
    let data = r#"(actors: [(id: "a", name: "name")], flags: [Int("coins", 7)], events: ["go"],
        triggers: [(id: "t", on: Event("go"), do: [Bark("a", "hello")])])"#;
    let mut s = Story::from_sources(&[
        ("s.ron", data),
        ("lang/en.ron", r#"{"name": "A", "hello": "You have {coins} coins"}"#),
        ("lang/tr.ron", r#"{"name": "A"}"#),
    ])
    .unwrap();
    assert_eq!(s.warnings().len(), 1);
    assert_eq!(s.warnings()[0].info.code, "E0606");
    assert!(s.set_language("tr") && !s.set_language("de"));
    raise(&mut s, "go");
    let (_, lines) = s.subtitle().unwrap();
    assert_eq!(lines.collect::<Vec<_>>(), ["You have 7 coins"]);
}

#[test]
fn save_mismatch_version_and_migration() {
    let old = story(r#"flags: [Int("gold", 3)]"#).save();
    let mut s = story(r#"flags: [Int("coins", 0), Int("new", 4)]"#);
    let err = s.restore(&old).unwrap_err();
    assert_eq!(err.0[0].info.code, "E0615");
    assert_eq!(flag(&s, "coins"), 0, "failed load changes nothing");
    let mut s = story(r#"flags: [Int("coins", 0), Int("new", 4)], renamed: [("gold", "coins")]"#);
    s.restore(&old).unwrap();
    assert_eq!((flag(&s, "coins"), flag(&s, "new")), (3, 4));
    story(r#"removed: ["gold"]"#).restore(&old).unwrap();
    let mut future = old.clone();
    future.version = 99;
    assert_eq!(s.restore(&future).unwrap_err().0[0].info.code, "E0616");
    // A changed timeline is refused.
    let data = r#"events: ["go"], triggers: [(id: "t", on: Event("go"), do: [StartSequence("q")])], sequences: [(id: "q", tracks: [[Wait(5)]])]"#;
    let mut running = story(data);
    raise(&mut running, "go");
    let err = story(&data.replace("Wait(5)", "Wait(5), Wait(1)")).restore(&running.save()).unwrap_err();
    assert_eq!(err.0[0].info.code, "E0615");
}

#[test]
fn an_edited_sequence_or_running_node_of_the_same_shape_is_refused() {
    let data = r#"flags: [Int("n", 0)], events: ["go"], actors: [(id: "a", name: "k.a")],
        triggers: [(id: "t", on: Event("go"), do: [StartDialogue("d"), StartSequence("q")])],
        dialogues: [(id: "d", nodes: [(id: "x", speaker: "a", line: "k.x", next: "y"), (id: "y")])],
        sequences: [(id: "q", tracks: [[Wait(5), Do([SetInt("n", 1)])]])]"#;
    let mut s = story(data);
    raise(&mut s, "go");
    idle(&mut s, 2);
    let save = s.save();
    let refused = |edited: String| {
        let err = story(&edited).restore(&save).unwrap_err();
        assert_eq!(err.0.len(), 1, "{err}");
        assert_eq!(err.0[0].info.code, "E0615");
        err.to_string()
    };
    assert!(refused(data.replace("SetInt(\"n\", 1)", "SetInt(\"n\", 2)")).contains("sequence `q` was edited"));
    assert!(refused(data.replace("next: \"y\"", "next: \"y\", once: true")).contains("node `x` was edited"));
    // Ids shift when unrelated names are declared first; that is not an edit.
    let reordered = data.replace("flags: [", "flags: [Int(\"other\", 0), ").replace("events: [", "events: [\"e\", ");
    story(&reordered).restore(&save).unwrap();
    // Neither is a declared rename.
    let renamed = format!("{}, renamed: [(\"n\", \"m\")]", data.replace("\"n\"", "\"m\""));
    story(&renamed).restore(&save).unwrap();
}

// ---------------------------------------------------------------- errors

fn codes(body: &str) -> Vec<&'static str> {
    build(body).err().expect(body).0.iter().map(|e| e.info.code).collect()
}

#[test]
fn every_load_error_code() {
    let node = |n: &str| format!(r#"dialogues: [(id: "d", nodes: [{n}])]"#);
    let cases: Vec<(&str, String)> = vec![
        ("E0600", r#"flagz: []"#.into()),
        ("E0601", r#"flags: [Int("a", 0), Int("a", 1)]"#.into()),
        ("E0601", node(r#"(id: "a", next: "b"), (id: "b"), (id: "b")"#)),
        ("E0602", r#"triggers: [(id: "t", on: Timer(1), do: [Set("x", true)])]"#.into()),
        ("E0603", r#"flags: [Int("a", 0)], triggers: [(id: "t", on: Timer(1), do: [Set("a", true)])]"#.into()),
        ("E0604", r#"triggers: [(id: "t", on: Timer(1), do: [GiveItem("x")])]"#.into()),
        ("E0607", node(r#"(id: "a", next: "zz")"#)),
        ("E0608", node(r#"(id: "a"), (id: "b")"#)),
        ("E0609", node(r#"(id: "a", next: "a")"#)),
        ("E0609", r#"dialogues: [(id: "d", nodes: [])]"#.into()),
        ("E0610", node(r#"(id: "a", choices: [(line: "k.c", once: true)])"#)),
        ("E0611", r#"triggers: [(id: "t", on: Timer(-1), do: [])]"#.into()),
        ("E0611", r#"config: (chars_per_line: 0)"#.into()),
    ];
    for (code, body) in cases {
        let got = codes(&body);
        assert!(got.contains(&code), "{body}: {got:?}");
    }
}

#[test]
fn language_file_and_script_errors() {
    let code = |sources: &[(&str, &str)]| Story::from_sources(sources).err().unwrap().0[0].info.code;
    let item = ("s.ron", r#"(items: [(id: "i", name: "n")])"#);
    assert_eq!(code(&[item, ("lang/en.ron", "{}")]), "E0605");
    assert_eq!(code(&[item]), "E0605");
    assert_eq!(code(&[item, ("lang/en.ron", r#"{"n": "a", "n": "b"}"#)]), "E0601");
    assert_eq!(code(&[item, ("lang/en.ron", r#"{"n": "{who}"}"#)]), "E0612");
    assert_eq!(code(&[item, ("lang/en.ron", "{")]), "E0600");
    assert_eq!(Story::load_dir("/nonexistent/story").err().unwrap().0[0].info.code, "E0613");
    for script in ["[Jump]", r#"[Look("nothing", 1)]"#, r#"[Choose("x")]"#] {
        assert_eq!(play(&mut passport(), script).unwrap_err().0[0].info.code, "E0618", "{script}");
    }
}

#[test]
fn all_problems_reported_at_once_with_file_entry_and_suggestion() {
    let err = build(
        r#"flags: [Bool("has_stamp", false)], items: [(id: "passport", name: "k.p")],
        triggers: [(id: "gate", on: Timer(1), do: [Set("has_stmap", true), GiveItem("pasport")])]"#,
    )
    .err()
    .unwrap();
    assert_eq!(err.0.len(), 2);
    let text = err.to_string();
    for part in ["s.ron: trigger `gate`", "did you mean `has_stamp`?", "did you mean `passport`?"] {
        assert!(text.contains(part), "{part}\n{text}");
    }
}

// ---------------------------------------------------------------- allocation

#[test]
fn steps_do_not_allocate_after_load() {
    let mut s = passport();
    let counter = s.id(Space::Interactable, "counter").unwrap();
    measure::section_begin();
    for n in 0..1500u32 {
        let look = (n > 300).then_some((counter, 1.0));
        let choose = (!s.choices().is_empty()).then_some(1);
        s.step(&Input { look, use_held: (320..400).contains(&n), choose, ..Input::default() });
        while s.events.drain().next().is_some() {}
    }
    assert_eq!(measure::section_end(), 0);
    assert_eq!(flag(&s, "papers_ok"), 1);
}
