//! A line of text that is written in the window: the address, the search and the questions of the pages.
use lb_page::forms::{snap, step};

const MAX_UNDO: usize = 100;
const MAX_TEXT: usize = 1 << 20;

#[derive(Clone, Default, Debug)]
pub struct Line {
    pub text: String,
    /// Where the selection starts and where the caret is.
    pub from: usize,
    pub at: usize,
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
}

impl Line {
    /// With everything selected: writing replaces it.
    pub fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            at: text.len(),
            ..Self::default()
        }
    }

    pub fn range(&self) -> std::ops::Range<usize> {
        self.from.min(self.at)..self.from.max(self.at)
    }

    pub fn selected(&self) -> &str {
        &self.text[self.range()]
    }

    pub fn select_all(&mut self) {
        (self.from, self.at) = (0, self.text.len());
    }

    fn keep(&mut self) {
        self.undo.push((self.text.clone(), self.at));
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn insert(&mut self, text: &str) {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if self.text.len() + text.len() > MAX_TEXT {
            return;
        }
        self.keep();
        let r = self.range();
        self.text.replace_range(r.clone(), &text);
        self.at = r.start + text.len();
        self.from = self.at;
    }

    pub fn delete(&mut self, forward: bool, word: bool) {
        if self.range().is_empty() {
            self.from = step(&self.text, self.at, forward, word);
        }
        let r = self.range();
        if !r.is_empty() {
            self.keep();
            self.text.replace_range(r.clone(), "");
        }
        (self.from, self.at) = (r.start, r.start);
    }

    pub fn undo(&mut self, back: bool) {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        if let Some((text, at)) = from.pop() {
            to.push((std::mem::replace(&mut self.text, text), self.at));
            (self.from, self.at) = (at, at);
        }
    }

    pub fn move_to(&mut self, at: usize, keep: bool) {
        self.at = snap(&self.text, at);
        if !keep {
            self.from = self.at;
        }
    }

    pub fn select_word(&mut self, at: usize) {
        let at = snap(&self.text, at);
        let end = step(&self.text, at, true, true);
        self.from = step(&self.text, end, false, true);
        self.at = end;
    }

    /// `true` if the key was for it.
    pub fn key(&mut self, key: &str, ctrl: bool, shift: bool) -> bool {
        let r = self.range();
        match key {
            "ArrowLeft" if !r.is_empty() && !shift => self.move_to(r.start, false),
            "ArrowRight" if !r.is_empty() && !shift => self.move_to(r.end, false),
            "ArrowLeft" | "ArrowRight" => {
                self.move_to(step(&self.text, self.at, key == "ArrowRight", ctrl), shift)
            }
            "Home" => self.move_to(0, shift),
            "End" => self.move_to(self.text.len(), shift),
            "Backspace" => self.delete(false, ctrl),
            "Delete" => self.delete(true, ctrl),
            "a" | "A" if ctrl => self.select_all(),
            "z" if ctrl => self.undo(true),
            "Z" | "y" | "Y" if ctrl => self.undo(false),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_with_accents() {
        let mut l = Line::new("ejemplo");
        l.insert("camión\n rojo");
        assert_eq!(l.text, "camión rojo");
        l.key("ArrowLeft", true, false);
        l.key("Backspace", true, false);
        assert_eq!((l.text.as_str(), l.at), ("rojo", 0));
        l.key("z", true, false);
        assert_eq!(l.text, "camión rojo");
        l.key("y", true, false);
        l.key("End", false, true);
        assert_eq!(l.selected(), "rojo");
        l.select_word(1);
        assert_eq!(l.selected(), "rojo");
        l.delete(true, false);
        assert_eq!(l.text, "");
        l.delete(true, false);
    }
}
