//! The state of the interactive interface and what each key does, without a
//! terminal, so it can be tested. Only paths that pass the safety rule can be
//! selected, and deleting still goes through `clean`, which checks it again.

use std::path::PathBuf;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::clean::{Outcome, Status};
use crate::level::Level;
use crate::projects::{Item, RepoPlan};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Scanning or planning in the background.
    Loading,
    Browsing,
    /// Asking before deleting the selection.
    Confirm,
    Deleting,
}

/// What the event loop has to do after a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Quit,
    /// Plan again at the app's (new) level.
    Replan,
    /// Delete the selection.
    Delete,
    /// Stop deleting after the current path.
    Cancel,
}

#[derive(Debug)]
pub struct Entry {
    pub item: Item,
    pub selected: bool,
    /// Set once it was deleted (or tried).
    pub outcome: Option<Outcome>,
}

impl Entry {
    pub fn selectable(&self) -> bool {
        self.item.safe && self.outcome.is_none()
    }
}

#[derive(Debug)]
pub struct Group {
    /// None for projects outside git, which are never cleaned.
    pub repo: Option<PathBuf>,
    pub entries: Vec<Entry>,
    pub open: bool,
}

impl Group {
    fn selectable(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.selectable())
    }

    /// Bytes that can still be deleted.
    pub fn reclaimable(&self) -> u64 {
        self.selectable().map(|e| e.item.size).sum()
    }

    pub fn total(&self) -> u64 {
        self.entries.iter().map(|e| e.item.size).sum()
    }

    /// Some(true) when every selectable entry is selected, Some(false) when
    /// none is, None when some are; None too when nothing is selectable.
    pub fn checked(&self) -> Option<bool> {
        let (mut all, mut any, mut some) = (true, false, false);
        for e in self.selectable() {
            some = true;
            all &= e.selected;
            any |= e.selected;
        }
        match (some, all, any) {
            (false, _, _) => None,
            (true, true, _) => Some(true),
            (true, false, false) => Some(false),
            (true, false, true) => None,
        }
    }

    pub fn has_selectable(&self) -> bool {
        self.selectable().next().is_some()
    }
}

/// A visible line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Group(usize),
    Entry(usize, usize),
}

pub struct App {
    pub roots: Vec<PathBuf>,
    pub level: Level,
    pub dry: bool,
    pub phase: Phase,
    pub groups: Vec<Group>,
    /// Index into `rows()`.
    pub cursor: usize,
    /// Bytes freed (or that would be) in this session.
    pub freed: u64,
    pub failed: usize,
    /// While deleting: (done, total).
    pub progress: (usize, usize),
    /// A line for the footer: the result of the last deletion.
    pub message: Option<String>,
}

impl App {
    pub fn new(roots: Vec<PathBuf>, level: Level, dry: bool) -> App {
        App {
            roots,
            level,
            dry,
            phase: Phase::Loading,
            groups: Vec::new(),
            cursor: 0,
            freed: 0,
            failed: 0,
            progress: (0, 0),
            message: None,
        }
    }

    /// A new plan: everything that can be deleted starts selected, and the
    /// repositories folded.
    pub fn set_plans(&mut self, plans: Vec<RepoPlan>) {
        self.groups = plans
            .into_iter()
            .map(|plan| Group {
                entries: plan
                    .items
                    .into_iter()
                    .map(|item| Entry { selected: item.safe, item, outcome: None })
                    .collect(),
                repo: plan.repo,
                open: false,
            })
            .collect();
        self.cursor = 0;
        self.phase = Phase::Browsing;
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for (g, group) in self.groups.iter().enumerate() {
            rows.push(Row::Group(g));
            if group.open {
                rows.extend((0..group.entries.len()).map(|e| Row::Entry(g, e)));
            }
        }
        rows
    }

    pub fn current(&self) -> Option<Row> {
        self.rows().get(self.cursor).copied()
    }

    /// The selected entries, as (group, entry).
    pub fn selection(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (g, group) in self.groups.iter().enumerate() {
            for (e, entry) in group.entries.iter().enumerate() {
                if entry.selected && entry.selectable() {
                    out.push((g, e));
                }
            }
        }
        out
    }

    pub fn selected_size(&self) -> u64 {
        self.selection().iter().map(|&(g, e)| self.groups[g].entries[e].item.size).sum()
    }

    pub fn reclaimable(&self) -> u64 {
        self.groups.iter().map(Group::reclaimable).sum()
    }

    fn move_by(&mut self, delta: isize) {
        let last = self.rows().len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(delta).min(last);
    }

    fn toggle(&mut self) {
        match self.current() {
            Some(Row::Entry(g, e)) => {
                let entry = &mut self.groups[g].entries[e];
                if entry.selectable() {
                    entry.selected = !entry.selected;
                }
            }
            Some(Row::Group(g)) => {
                let select = self.groups[g].checked() != Some(true);
                for entry in self.groups[g].entries.iter_mut().filter(|e| e.selectable()) {
                    entry.selected = select;
                }
            }
            None => {}
        }
    }

    fn select_all(&mut self, select: bool) {
        for entry in self.groups.iter_mut().flat_map(|g| &mut g.entries).filter(|e| e.selectable()) {
            entry.selected = select;
        }
    }

    /// Opens or closes the group under the cursor (or the entry's group,
    /// moving the cursor to it); None flips it.
    fn fold(&mut self, open: Option<bool>) {
        let g = match self.current() {
            Some(Row::Group(g)) => g,
            Some(Row::Entry(g, _)) if open != Some(true) => g,
            _ => return,
        };
        let group = &mut self.groups[g];
        group.open = open.unwrap_or(!group.open);
        self.cursor = self.rows().iter().position(|r| *r == Row::Group(g)).unwrap_or(0);
    }

    fn set_level(&mut self, level: Level) -> Action {
        if level == self.level {
            return Action::None;
        }
        self.level = level;
        self.phase = Phase::Loading;
        Action::Replan
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Action {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return if self.phase == Phase::Deleting { Action::Cancel } else { Action::Quit };
        }
        match self.phase {
            Phase::Loading => match key.code {
                KeyCode::Char('q') | KeyCode::Esc => Action::Quit,
                _ => Action::None,
            },
            Phase::Deleting => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => Action::Cancel,
                _ => Action::None,
            },
            Phase::Confirm => match key.code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    let selection = self.selection();
                    self.phase = Phase::Deleting;
                    self.progress = (0, selection.len());
                    Action::Delete
                }
                _ => {
                    self.phase = Phase::Browsing;
                    Action::None
                }
            },
            Phase::Browsing => {
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => return Action::Quit,
                    KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
                    KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
                    KeyCode::PageUp => self.move_by(-10),
                    KeyCode::PageDown => self.move_by(10),
                    KeyCode::Home | KeyCode::Char('g') => self.cursor = 0,
                    KeyCode::End | KeyCode::Char('G') => self.move_by(isize::MAX),
                    KeyCode::Char(' ') => self.toggle(),
                    KeyCode::Char('a') => self.select_all(true),
                    KeyCode::Char('n') => self.select_all(false),
                    KeyCode::Right | KeyCode::Char('l') => self.fold(Some(true)),
                    KeyCode::Left | KeyCode::Char('h') => self.fold(Some(false)),
                    KeyCode::Enter | KeyCode::Tab => self.fold(None),
                    KeyCode::Char('1') => return self.set_level(Level::Light),
                    KeyCode::Char('2') => return self.set_level(Level::Build),
                    KeyCode::Char('3') => return self.set_level(Level::All),
                    KeyCode::Char('d') | KeyCode::Delete if !self.selection().is_empty() => {
                        self.phase = Phase::Confirm;
                    }
                    _ => {}
                }
                Action::None
            }
        }
    }

    /// The result of deleting one entry of the selection.
    pub fn record(&mut self, g: usize, e: usize, outcome: Outcome) {
        self.freed += outcome.freed();
        if outcome.status == Status::Failed {
            self.failed += 1;
        }
        let entry = &mut self.groups[g].entries[e];
        entry.selected = false;
        entry.outcome = Some(outcome);
        self.progress.0 += 1;
    }

    /// Deleting finished (or was cancelled).
    pub fn finish(&mut self, cancelled: bool) {
        self.phase = Phase::Browsing;
        let verb = if self.dry { "Would free" } else { "Freed" };
        let mut message = format!("{verb} {} in total", crate::fsutil::human(self.freed));
        if self.failed > 0 {
            message.push_str(&format!(", {} failed", self.failed));
        }
        if cancelled {
            message.push_str(", cancelled");
        }
        self.message = Some(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(path: &str, size: u64, safe: bool) -> Item {
        Item { category: "rust".into(), path: PathBuf::from(path), size, safe }
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn app() -> App {
        let mut app = App::new(vec![PathBuf::from("/p")], Level::Build, false);
        app.set_plans(vec![
            RepoPlan {
                repo: Some(PathBuf::from("/p/a")),
                items: vec![item("/p/a/target", 100, true), item("/p/a/build", 10, false)],
            },
            RepoPlan { repo: Some(PathBuf::from("/p/b")), items: vec![item("/p/b/target", 50, true)] },
            RepoPlan { repo: None, items: vec![item("/p/loose/target", 7, false)] },
        ]);
        app
    }

    #[test]
    fn only_safe_paths_start_selected_and_can_be_selected() {
        let mut app = app();
        assert_eq!(app.selection(), vec![(0, 0), (1, 0)]);
        assert_eq!(app.selected_size(), 150);
        assert_eq!(app.reclaimable(), 150);
        assert_eq!(app.groups[2].checked(), None);

        app.on_key(key(KeyCode::Right));
        app.on_key(key(KeyCode::Down));
        app.on_key(key(KeyCode::Down));
        assert_eq!(app.current(), Some(Row::Entry(0, 1)));
        app.on_key(key(KeyCode::Char(' ')));
        assert!(!app.groups[0].entries[1].selected);

        // outside git: nothing can be selected, not even with `a`
        app.on_key(key(KeyCode::Char('a')));
        app.on_key(key(KeyCode::End));
        app.on_key(key(KeyCode::Right));
        app.on_key(key(KeyCode::End));
        assert_eq!(app.current(), Some(Row::Entry(2, 0)));
        app.on_key(key(KeyCode::Char(' ')));
        assert_eq!(app.selection(), vec![(0, 0), (1, 0)]);
    }

    #[test]
    fn a_group_toggles_its_entries() {
        let mut app = app();
        app.on_key(key(KeyCode::Char(' ')));
        assert_eq!(app.groups[0].checked(), Some(false));
        assert_eq!(app.selection(), vec![(1, 0)]);
        app.on_key(key(KeyCode::Char(' ')));
        assert_eq!(app.groups[0].checked(), Some(true));
        app.on_key(key(KeyCode::Char('n')));
        assert!(app.selection().is_empty());
        // nothing selected: `d` does not ask
        assert_eq!(app.on_key(key(KeyCode::Char('d'))), Action::None);
        assert_eq!(app.phase, Phase::Browsing);
    }

    #[test]
    fn folding_moves_the_cursor_to_the_group() {
        let mut app = app();
        app.on_key(key(KeyCode::Enter));
        assert_eq!(app.rows().len(), 5);
        app.on_key(key(KeyCode::Down));
        app.on_key(key(KeyCode::Left));
        assert_eq!(app.rows().len(), 3);
        assert_eq!(app.current(), Some(Row::Group(0)));
    }

    #[test]
    fn deleting_asks_first_and_records_outcomes() {
        let mut app = app();
        assert_eq!(app.on_key(key(KeyCode::Char('d'))), Action::None);
        assert_eq!(app.phase, Phase::Confirm);
        assert_eq!(app.on_key(key(KeyCode::Char('x'))), Action::None);
        assert_eq!(app.phase, Phase::Browsing);

        app.on_key(key(KeyCode::Char('d')));
        assert_eq!(app.on_key(key(KeyCode::Char('y'))), Action::Delete);
        assert_eq!(app.progress, (0, 2));
        assert_eq!(app.on_key(key(KeyCode::Char('q'))), Action::Cancel);

        let freed = Outcome { path: "/p/a/target".into(), size: 100, status: Status::Freed, reason: None };
        app.record(0, 0, freed);
        app.finish(true);
        assert_eq!(app.phase, Phase::Browsing);
        assert_eq!(app.freed, 100);
        assert_eq!(app.selection(), vec![(1, 0)]);
        assert!(!app.groups[0].entries[0].selectable());
        assert_eq!(app.message.as_deref(), Some("Freed 1K in total, cancelled"));
    }

    #[test]
    fn changing_level_replans() {
        let mut app = app();
        assert_eq!(app.on_key(key(KeyCode::Char('2'))), Action::None);
        assert_eq!(app.on_key(key(KeyCode::Char('3'))), Action::Replan);
        assert_eq!(app.level, Level::All);
        assert_eq!(app.phase, Phase::Loading);
        assert_eq!(app.on_key(key(KeyCode::Char('q'))), Action::Quit);
    }
}
