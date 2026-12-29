use crate::{
    app::{App, Tick},
    state::{Field, What},
    views::topic,
};
use smooth_core::{
    calc,
    edit::{Move, TextBox},
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Apps,
    Files,
    Settings,
}

impl Scope {
    pub const ITEMS: [(Self, &'static str); 4] = [(Self::All, "All"), (Self::Apps, "Apps"), (Self::Files, "Files"), (Self::Settings, "Settings")];
}

#[derive(Clone, Copy)]
pub enum Action {
    Filter(Scope),
    Select(usize),
    Open,
    Back,
    Insert(&'static str),
    Erase,
    Reset,
    Equals,
    Enter,
    Copy,
    Use(usize),
    Edit(usize),
    Clear,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub expression: String,
    pub result: String,
    repeat: String,
}

impl Entry {
    fn solve(q: &str, comma: bool) -> Result<Self, &'static str> {
        let a = calc::calculate(q, comma)?;
        let result = calc::show(a.value);
        Ok(Self { expression: q.trim().trim_end_matches('=').trim().into(), result, repeat: a.repeat })
    }
}

#[derive(Default)]
pub struct Pad {
    pub open: bool,
    pub scope: Scope,
    pub pending: bool,
    pub tape: Vec<Entry>,
    pub preview: Option<Result<Entry, &'static str>>,
    pub finished: bool,
    pub submitted: bool,
    pub notice: Option<&'static str>,
    pub revision: u32,
    previous: TextBox,
}

impl Pad {
    pub fn wants_files(&self) -> bool {
        !self.open && matches!(self.scope, Scope::All | Scope::Files)
    }
    pub fn reset(&mut self) {
        self.open = false;
        self.pending = false;
        self.scope = Scope::All;
        self.previous = TextBox::default();
        self.changed("", false);
    }
    pub fn changed(&mut self, q: &str, comma: bool) {
        self.finished = false;
        self.submitted = false;
        self.notice = None;
        self.preview = (!q.trim().is_empty()).then(|| Entry::solve(q, comma));
    }
    fn remember(&mut self, row: Entry) {
        if self.tape.first() != Some(&row) {
            self.tape.insert(0, row);
            self.tape.truncate(32);
            self.revision = self.revision.wrapping_add(1);
        }
    }
    pub fn insert(&mut self, t: &mut TextBox, key: &str) {
        if self.finished && t.caret == t.len() && t.anchor == t.caret && !key.starts_with(['+', '-', '−', '×', '÷', '*', '/', '^', '%']) {
            t.set("");
        }
        t.insert(key);
    }
    fn use_result(&mut self, t: &mut TextBox, i: usize) {
        if let Some(row) = self.tape.get(i) {
            let value = row.result.clone();
            if self.finished || t.text.is_empty() || !t.before(t.caret).trim_end().ends_with(['+', '-', '−', '×', '÷', '*', '/', '^', '(']) && t.anchor == t.caret {
                t.set(&value);
            } else if value.starts_with('-') {
                t.insert(&format!("({value})"));
            } else {
                t.insert(&value);
            }
        }
    }
    pub fn accept(&mut self, t: &mut TextBox, comma: bool, repeat: bool) -> Option<String> {
        self.submitted = true;
        let mut row = self.preview.as_ref()?.as_ref().ok()?.clone();
        if self.finished && repeat && !row.repeat.is_empty() {
            let base = if row.result.starts_with('-') { format!("({})", row.result) } else { row.result };
            let q = base + &row.repeat;
            t.set(&q);
            self.changed(&q, comma);
            row = self.preview.as_ref()?.as_ref().ok()?.clone();
        }
        self.remember(row.clone());
        self.preview = Some(Ok(row.clone()));
        t.set(&row.result);
        self.finished = true;
        self.notice = None;
        Some(row.result)
    }
}

impl App {
    pub fn calculate(&mut self, action: Action) {
        if self.panel() != Some(&What::Start) {
            return;
        }
        self.show_focus(None);
        self.set_field(Some(Field::Search));
        let comma = smooth_platform::util::decimal_comma();
        let field = Field::Search;
        let pad = &mut self.st.pad;
        let t = self.st.drafts.entry(field).or_default();
        let mut copy = None;
        match action {
            Action::Select(index) if !pad.open && index < self.st.results.len() => {
                self.st.selected = index;
                self.dirty |= topic::SEARCH;
                return;
            }
            Action::Filter(scope) if !pad.open => {
                pad.scope = scope;
                self.edited(field);
                return;
            }
            Action::Back if pad.open => {
                pad.open = false;
                *t = std::mem::take(&mut pad.previous);
                self.edited(field);
                return;
            }
            Action::Open | Action::Enter if !pad.open => {
                pad.open = true;
                pad.previous = t.clone();
                let q = t.text.trim();
                if !crate::search::math_query(q) && calc::calculate(q, comma).is_err() {
                    t.set("");
                }
                pad.changed(&t.text, comma);
                if matches!(action, Action::Enter) {
                    copy = pad.accept(t, comma, false);
                }
            }
            _ if !pad.open => return,
            Action::Equals | Action::Enter | Action::Copy => {
                let result = pad.accept(t, comma, !matches!(action, Action::Copy));
                if !matches!(action, Action::Equals) {
                    copy = result;
                }
            }
            Action::Clear => {
                pad.tape.clear();
                pad.revision = pad.revision.wrapping_add(1);
                pad.changed(&t.text, comma);
            }
            _ => {
                match action {
                    Action::Insert(key) => pad.insert(t, key),
                    Action::Reset => t.set(""),
                    Action::Erase => t.delete(Move::Left),
                    Action::Use(i) => pad.use_result(t, i),
                    Action::Edit(i) => {
                        if let Some(row) = pad.tape.get(i) {
                            t.set(&row.expression);
                        }
                    }
                    _ => return,
                }
                pad.changed(&t.text, comma);
            }
        }
        self.st.results.clear();
        self.st.selected = 0;
        self.cancel(Tick::Files);
        if let Some(result) = copy {
            self.st.pad.notice = Some(if self.copy(&result) { "Copied" } else { "Clipboard unavailable" });
        }
        self.dirty |= topic::SEARCH | topic::EDIT;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tape_reuses_answers_and_repeats_without_recording_invalid_edits() {
        let mut pad = Pad::default();
        let mut t = TextBox::new("120+25%");
        pad.changed(&t.text, false);
        assert_eq!(pad.accept(&mut t, false, true).as_deref(), Some("150"));
        assert_eq!(pad.accept(&mut t, false, true).as_deref(), Some("187.5"));
        pad.insert(&mut t, "÷");
        pad.changed(&t.text, false);
        pad.use_result(&mut t, 1);
        assert_eq!(t.text, "187.5÷150");
        pad.changed(&t.text, false);
        assert_eq!(pad.accept(&mut t, false, false).as_deref(), Some("1.25"));
        pad.insert(&mut t, "4");
        assert_eq!(t.text, "4");
        pad.changed("4/0", false);
        assert!(pad.accept(&mut t, false, true).is_none());
        pad.reset();
        assert_eq!(pad.tape.len(), 3);
        for i in 0..40 {
            pad.remember(Entry::solve(&format!("{i}+1"), false).unwrap());
        }
        assert_eq!(pad.tape.len(), 32);
        assert_eq!(pad.tape[0].result, "40");
    }
}
