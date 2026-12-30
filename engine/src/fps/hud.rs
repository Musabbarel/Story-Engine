//! HUD parts in their places. `Ui` itself has crosshair, prompt and menu.

use std::fmt;
use std::io::Write as _;

use crate::core::system::Scheduler;
use crate::story::{Space, Story};
use crate::ui::{Align, Choice, Rect, Size, Ui, WHITE};

/// The story's line of `key`, `?` without one.
pub fn line<'a>(story: &'a Story, key: &str) -> &'a str {
    story.id(Space::Line, key).map_or("?", |id| story.text(id))
}

/// Subtitle and choices of the running dialogue; returns the number of choices shown.
pub fn dialogue(ui: &mut Ui, story: &Story, focus: usize) -> usize {
    if let Some((speaker, lines)) = story.subtitle() {
        ui.subtitle(speaker.map(|a| story.actor_name(a)), lines);
    }
    let mut choices: [Choice; 3] = std::array::from_fn(|_| Choice { label: "", disabled: None });
    let mut count = 0;
    while count < choices.len()
        && let Some(c) = choice(story, count)
    {
        choices[count] = c;
        count += 1;
    }
    ui.choices(&choices[..count], focus);
    count
}

/// Choice `i` of the running dialogue.
pub fn choice(story: &Story, i: usize) -> Option<Choice<'_>> {
    let c = story.choices().get(i)?;
    Some(Choice { label: story.text(c.line), disabled: c.disabled.map(|l| story.text(l)) })
}

/// Frame rate and the first seven systems' times.
pub fn timings<W>(ui: &mut Ui, fps: u32, scheduler: &Scheduler<W>) {
    let mut times = [("", 0.0); 7];
    let mut rows = 0;
    for (slot, t) in times.iter_mut().zip(scheduler.timings()) {
        *slot = (t.name, (t.last_us / 1000.0) as f32);
        rows += 1;
    }
    ui.timings(fps, &times[..rows]);
}

/// The key list: (label, binding) line keys, at most twelve, under the line `keys.title`.
pub fn keys(ui: &mut Ui, story: &Story, table: &[(&str, &str)]) {
    let mut rows = [("", ""); 12];
    let count = table.len().min(rows.len());
    for (row, &(label, bound)) in rows.iter_mut().zip(table) {
        *row = (line(story, label), line(story, bound));
    }
    ui.keys(line(story, "keys.title"), &rows[..count]);
}

/// Ammunition, speed: large, bottom right. At most 32 bytes.
pub fn counter(ui: &mut Ui, text: fmt::Arguments) {
    let mut buffer = [0u8; 32];
    let mut out = &mut buffer[..];
    let _ = out.write_fmt(text);
    let written = 32 - out.len();
    let safe = ui.safe();
    let corner = Rect(safe.0 + safe.2 - 300.0, safe.1 + safe.3 - 60.0, 300.0, 60.0);
    ui.text(corner, std::str::from_utf8(&buffer[..written]).unwrap_or(""), Size::Subtitle, Align::Right, WHITE);
}

/// "Saved" and the like: bottom left.
pub fn notice(ui: &mut Ui, text: &str) {
    let safe = ui.safe();
    ui.text(Rect(safe.0, safe.1 + safe.3 - 60.0, 600.0, 60.0), text, Size::Body, Align::Left, WHITE);
}
