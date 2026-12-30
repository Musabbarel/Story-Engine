use super::*;
use crate::core::input::{ActionId, ActionMap, StepInput};
use std::io::Write;

const PANEL: Color = [12, 20, 30, 224];
const ACCENT: Color = [127, 237, 212, 255];
const MUTED: Color = [191, 204, 215, 255];
const TRACK: Color = [64, 78, 94, 255];
const FOCUS: Color = [32, 76, 78, 255];

pub struct Choice<'a> {
    pub label: &'a str,
    pub disabled: Option<&'a str>,
}
pub enum Item<'a> {
    Button,
    Slider(&'a mut f32),
    Toggle(&'a mut bool),
    Choice(&'a mut usize, &'a [&'a str]),
}
#[derive(Default)]
pub struct MenuState {
    pub focus: usize,
    pub cursor: [f32; 2],
}
#[derive(Default)]
pub struct MenuInput {
    pub step: StepInput,
    pub cursor: [f32; 2],
}
pub struct MenuActions {
    buttons: [ActionId; 6],
}
impl MenuActions {
    pub fn bind(map: &ActionMap) -> Option<Self> {
        let id = |s| map.action(s);
        Some(Self { buttons: [id("up")?, id("down")?, id("left")?, id("right")?, id("accept")?, id("click")?] })
    }
}

impl Ui<'_> {
    fn centered(&self, y: f32, w: f32, h: f32) -> Rect {
        let w = w.min(self.safe().2);
        Rect((self.screen().2 - w) * 0.5, y, w, h)
    }
    /// Pass the already paged iterator returned by Story::subtitle.
    pub fn subtitle<'s>(&mut self, speaker: Option<&str>, lines: impl IntoIterator<Item = &'s str>) {
        let mut lines = lines.into_iter();
        let Some(first) = lines.next() else { return };
        let second = lines.next();
        let size = self.subtitle_size;
        let lh = size.line_height();
        let name_h = if speaker.is_some() { 38. } else { 0. };
        let h = 32. + name_h + if second.is_some() { 2. * lh } else { lh };
        let w = self
            .font
            .width(first, size)
            .max(self.font.width(second.unwrap_or(""), size))
            .max(self.font.width(speaker.unwrap_or(""), Size::Body));
        let r = self.centered(1026. - h, w + 72., h);
        if self.subtitle_background {
            self.rect(r, 16., PANEL);
        }
        let mut row = Rect(r.0 + 24., r.1 + 16., r.2 - 48., name_h);
        if let Some(name) = speaker {
            self.spoken(row, name, Size::Body, ACCENT);
            row.1 += name_h;
        }
        row.3 = lh;
        for line in [Some(first), second].into_iter().flatten() {
            self.spoken(row, line, size, WHITE);
            row.1 += lh;
        }
    }
    fn spoken(&mut self, r: Rect, text: &str, size: Size, color: Color) {
        if !self.subtitle_background {
            self.text(Rect(r.0 + 3., r.1 + 3., r.2, r.3), text, size, Align::Center, [0, 0, 0, 255]);
        }
        self.text(r, text, size, Align::Center, color);
    }
    pub fn prompt(&mut self, label: &str, progress: f32) {
        let r = self.centered(704., self.font.width(label, Size::Body) + 72., 78.);
        self.rect(r, 14., PANEL);
        self.text(Rect(r.0 + 20., r.1 + 5., r.2 - 40., 52.), label, Size::Body, Align::Center, WHITE);
        self.bar(Rect(r.0 + 24., r.1 + 59., r.2 - 48., 5.), progress);
    }
    fn bar(&mut self, r: Rect, value: f32) {
        self.rect(r, 3., TRACK);
        self.rect(Rect(r.0, r.1, r.2 * value.clamp(0., 1.), r.3), 3., ACCENT);
    }
    pub fn crosshair(&mut self) {
        self.rect(self.centered(533., 14., 14.), 7., PANEL);
        self.rect(self.centered(536., 8., 8.), 4., WHITE);
    }
    pub fn choices(&mut self, choices: &[Choice<'_>], focus: usize) {
        let safe = self.safe();
        let w = (safe.2 * 0.45).min(620.);
        let start = focus.min(choices.len().saturating_sub(1)).saturating_sub(3);
        for (j, c) in choices.iter().enumerate().skip(start).take(4) {
            let r = Rect(safe.0 + safe.2 - w, 364. + (j - start) as f32 * 80., w, 74.);
            self.rect(r, 10., PANEL);
            self.row_focus(r, j == focus);
            let mut line = Rect(r.0 + 24., r.1, r.2 - 44., r.3);
            if let Some(reason) = c.disabled {
                line.3 = 42.;
                self.text(line, c.label, Size::Body, Align::Left, MUTED);
                line.1 += 38.;
                line.3 = 30.;
                self.text(line, reason, Size::Small, Align::Left, MUTED);
            } else {
                self.text(line, c.label, Size::Body, Align::Left, WHITE)
            }
        }
    }
    fn row_focus(&mut self, r: Rect, active: bool) {
        if active {
            self.rect(r, 10., FOCUS);
            self.rect(Rect(r.0, r.1 + 9., 5., r.3 - 18.), 2., ACCENT);
        }
    }
    fn panel(&mut self, title: &str, n: usize, right: bool) -> Rect {
        let Rect(x, y, w, _) = self.safe();
        let width = (w * 0.46).min(424.);
        let px = if right { x + w - width } else { x };
        self.rect(Rect(px, y, width, 72. + n as f32 * 32.), 14., PANEL);
        self.text(Rect(px + 20., y + 8., width - 40., 46.), title, Size::Body, Align::Left, ACCENT);
        Rect(px + 20., y + 54., width - 40., 32.)
    }
    fn pair(&mut self, r: Rect, name: &str, val: &str) {
        self.text(Rect(r.0, r.1, r.2 * 0.58, r.3), name, Size::Small, Align::Left, WHITE);
        self.text(Rect(r.0 + r.2 * 0.6, r.1, r.2 * 0.4, r.3), val, Size::Small, Align::Right, MUTED);
    }
    pub fn keys(&mut self, title: &str, keys: &[(&str, &str)]) {
        // Every row that fits in the safe area.
        let shown = keys.len().min(((self.safe().3 - 72.) / 32.) as usize);
        let mut row = self.panel(title, shown, true);
        for &(name, key) in &keys[..shown] {
            self.pair(row, name, key);
            row.1 += 32.;
        }
    }
    pub fn timings(&mut self, fps: u32, systems: &[(&str, f32)]) {
        let mut buf = [0u8; 64];
        let mut out = &mut buf[..];
        write!(out, "{fps} FPS").unwrap();
        let n = 64 - out.len();
        let mut row = self.panel(std::str::from_utf8(&buf[..n]).unwrap(), systems.len().min(7), false);
        for &(name, ms) in systems.iter().take(7) {
            let mut out = &mut buf[..];
            write!(out, "{ms:.2} ms").unwrap();
            let n = 64 - out.len();
            self.pair(row, name, std::str::from_utf8(&buf[..n]).unwrap());
            row.1 += 32.;
        }
    }
    /// Draw and consume one step. Cursor is in window pixels. Returns activated button index.
    pub fn menu(
        &mut self,
        title: &str,
        items: &mut [(&str, Item<'_>)],
        state: &mut MenuState,
        actions: &MenuActions,
        input: MenuInput,
    ) -> Option<usize> {
        let MenuInput { step: input, cursor } = input;
        let len = items.len();
        if len == 0 {
            return None;
        }
        let [up, down, left, right, accept, click] = actions.buttons.map(|id| input.pressed(id));
        state.focus = state.focus.min(len - 1);
        if up {
            state.focus = if state.focus == 0 { len - 1 } else { state.focus - 1 }
        }
        if down {
            state.focus = (state.focus + 1) % len
        }
        let h = 120. + len.min(11) as f32 * 74.;
        let r = self.centered((1080. - h) / 2., 820., h);
        self.rect(r, 20., PANEL);
        self.text(Rect(r.0 + 40., r.1 + 16., r.2 - 80., 66.), title, Size::Subtitle, Align::Left, WHITE);
        let mut result = None;
        let start = state.focus.saturating_sub(10);
        let [x, y] = cursor.map(|v| v / self.font.scale);
        let row_at = |i: usize| Rect(r.0 + 20., r.1 + 92. + (i - start) as f32 * 74., r.2 - 40., 66.);
        let hovered = (start..len.min(start + 11)).find(|&i| {
            let row = row_at(i);
            (row.0..row.0 + row.2).contains(&x) && (row.1..row.1 + row.3).contains(&y)
        });
        if let Some(i) = hovered.filter(|_| click || cursor != state.cursor) {
            state.focus = i
        }
        for (i, (label, item)) in items.iter_mut().enumerate().skip(start).take(11) {
            let row = row_at(i);
            let hover = hovered == Some(i);
            let active = state.focus == i;
            let hit = active && accept || hover && click;
            let delta = if active { right as isize - left as isize } else { 0 };
            self.row_focus(row, active);
            self.text(
                Rect(row.0 + 22., row.1, row.2 * 0.54, row.3),
                label,
                Size::Body,
                Align::Left,
                if active { ACCENT } else { WHITE },
            );
            let v = Rect(row.0 + row.2 * 0.6, row.1, row.2 * 0.4 - 24., row.3);
            match item {
                Item::Button => {
                    if hit {
                        result = Some(i)
                    }
                }
                Item::Slider(value) => {
                    if hover && click {
                        **value = (x - v.0) / v.2
                    }
                    **value = (**value + delta as f32 * 0.05).clamp(0., 1.);
                    self.bar(Rect(v.0, v.1 + 30., v.2, 6.), **value);
                    self.rect(Rect(v.0 + v.2 * **value - 8., v.1 + 25., 16., 16.), 8., WHITE);
                }
                Item::Toggle(value) => {
                    if hit || delta != 0 {
                        **value = !**value
                    }
                    let x = v.0 + v.2 - 62.;
                    self.rect(Rect(x, v.1 + 17., 62., 32.), 16., if **value { ACCENT } else { TRACK });
                    self.rect(Rect(x + if **value { 34. } else { 4. }, v.1 + 21., 24., 24.), 12., PANEL);
                }
                Item::Choice(index, values) if !values.is_empty() => {
                    let n = values.len();
                    **index = (**index % n + n).wrapping_add_signed(if hit { 1 } else { delta }) % n;
                    self.text(v, values[**index], Size::Body, Align::Right, WHITE);
                }
                _ => {}
            }
        }
        state.cursor = cursor;
        result
    }
}
