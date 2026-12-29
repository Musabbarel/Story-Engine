//! Subtitle queue: one line on screen at a time, paged, wrapped by characters, with priorities.
//! All buffers are reserved at load.

use std::ops::Range;

use serde::{Deserialize, Serialize};

/// Wraps `text` into byte ranges of at most `width` characters. `\n` forces a break, a word
/// longer than a line is cut.
pub fn wrap(text: &str, width: usize, out: &mut Vec<Range<usize>>) {
    let width = width.max(1);
    out.clear();
    let mut offset = 0;
    for para in text.split('\n') {
        // (start byte, end byte, chars) of the line being filled.
        let mut line: Option<(usize, usize, usize)> = None;
        let mut pos = offset;
        for word in para.split(' ') {
            let (mut start, end) = (pos, pos + word.len());
            pos = end + 1;
            if word.is_empty() {
                continue;
            }
            let mut n = word.chars().count();
            if let Some((s, e, len)) = line {
                if len + 1 + n <= width {
                    line = Some((s, end, len + 1 + n));
                    continue;
                }
                out.push(s..e);
            }
            while n > width {
                let cut = start + text[start..end].char_indices().nth(width).map_or(end - start, |c| c.0);
                out.push(start..cut);
                start = cut;
                n -= width;
            }
            line = Some((start, end, n));
        }
        if let Some((s, e, _)) = line {
            out.push(s..e);
        }
        offset += para.len() + 1;
    }
}

/// One queued or visible subtitle.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub(crate) struct Entry {
    pub token: u32,
    pub actor: Option<u16>,
    pub line: u16,
    pub voice: Option<u16>,
    pub priority: u8,
    /// Requested minimum duration in steps; reading time may make it longer.
    pub steps: u32,
}

#[derive(Default)]
pub(crate) struct Subs {
    pub current: Option<Entry>,
    pub page: u32,
    pub left: u32,
    pub spent: u32,
    /// Waiting entries, highest priority first, FIFO inside one priority.
    pub waiting: Vec<Entry>,
    pub text: String,
    pub lines: Vec<Range<usize>>,
    pub next_token: u32,
}

impl Subs {
    pub fn contains(&self, token: u32) -> bool {
        self.current.is_some_and(|e| e.token == token) || self.waiting.iter().any(|e| e.token == token)
    }

    /// Inserts before the first entry of lower priority (`front`: before equal ones too).
    /// A full queue drops the last, least important entry.
    pub fn enqueue(&mut self, e: Entry, capacity: usize, front: bool) {
        let at = self
            .waiting
            .iter()
            .position(|w| if front { w.priority <= e.priority } else { w.priority < e.priority })
            .unwrap_or(self.waiting.len());
        if self.waiting.len() == capacity {
            if at == capacity {
                return;
            }
            self.waiting.pop();
        }
        self.waiting.insert(at, e);
    }

    pub fn page_count(&self, per_page: usize) -> u32 {
        self.lines.len().div_ceil(per_page).max(1) as u32
    }

    pub fn page_lines(&self, per_page: usize) -> impl Iterator<Item = &str> {
        self.lines.iter().skip(self.page as usize * per_page).take(per_page).map(|r| &self.text[r.clone()])
    }

    pub fn page_chars(&self, per_page: usize) -> usize {
        self.page_lines(per_page).map(|l| l.chars().count()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrapped(t: &str, w: usize) -> Vec<&str> {
        let mut r = Vec::new();
        wrap(t, w, &mut r);
        r.into_iter().map(|r| &t[r]).collect()
    }

    #[test]
    fn turkish_counts_characters_not_bytes() {
        // 11 characters, 17 bytes: fits one 11-wide line.
        assert_eq!(wrapped("çğıİö şüçğı", 11), ["çğıİö şüçğı"]);
        assert_eq!(wrapped("çğıİö şüçğı", 10), ["çğıİö", "şüçğı"]);
        assert_eq!(wrapped("ığışöçü", 3), ["ığı", "şöç", "ü"]);
        assert_eq!(wrapped("a\nbb  cc", 8), ["a", "bb cc"].map(|s| if s == "bb cc" { "bb  cc" } else { s }));
    }
}
