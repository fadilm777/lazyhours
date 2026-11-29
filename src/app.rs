use crate::{
    model::{Entry, calculated_minutes, duration, parse_date},
    store::Store,
};
use anyhow::{Result, bail};
use chrono::{Local, NaiveDate};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::TableState;

pub(crate) fn is_save_key(key: KeyEvent) -> bool {
    key.code == KeyCode::Char('r') && key.modifiers == KeyModifiers::CONTROL
}

pub struct Form {
    pub fields: [String; 5],
    pub active: usize,
    pub cursor: usize,
    pub original_date: Option<String>,
    pub day_sessions: usize,
    session_index: Option<usize>,
    notes_date: Option<NaiveDate>,
    initial: [String; 5],
}

impl Form {
    fn new(entry: Option<&Entry>) -> Self {
        let fields = entry.map(Entry::fields).unwrap_or_else(|| {
            [
                Local::now().date_naive().to_string(),
                "09:00".into(),
                "17:00".into(),
                "08:00".into(),
                String::new(),
            ]
        });
        Self {
            initial: fields.clone(),
            cursor: fields[0].chars().count(),
            fields,
            active: 0,
            original_date: entry.map(|e| e.date.to_string()),
            day_sessions: entry.map_or(0, |e| e.sessions.len()),
            session_index: entry.map(|_| 0),
            notes_date: entry.map(|e| e.date),
        }
    }
    fn edit(entry: &Entry, index: usize) -> Self {
        let mut form = Self::new(Some(entry));
        form.fields = entry.session_fields(index);
        form.initial = form.fields.clone();
        form.cursor = form.fields[0].chars().count();
        form.session_index = Some(index);
        form
    }
    fn dirty(&self) -> bool {
        self.fields != self.initial
    }
    fn focus(&mut self, delta: usize) {
        loop {
            self.active = (self.active + delta) % 5;
            if self.active != 3 {
                break;
            }
        }
        self.cursor = self.fields[self.active].chars().count();
    }
    fn update_total(&mut self) {
        if self.active == 1 || self.active == 2 {
            self.fields[3] = calculated_minutes(&self.fields[1], &self.fields[2])
                .map(duration)
                .unwrap_or_default();
        }
    }
    fn insert(&mut self, text: &str) {
        if self.active == 3 {
            return;
        }
        let text: String = text
            .chars()
            .filter(|c| !c.is_control() || (*c == '\n' && self.active == 4))
            .collect();
        let index = self.fields[self.active]
            .char_indices()
            .nth(self.cursor)
            .map(|(i, _)| i)
            .unwrap_or(self.fields[self.active].len());
        self.fields[self.active].insert_str(index, &text);
        self.cursor += text.chars().count();
        self.update_total();
    }
    fn key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('u') {
            if self.active == 3 {
                return;
            }
            self.fields[self.active].clear();
            self.cursor = 0;
            self.update_total();
            return;
        }
        match key.code {
            KeyCode::Tab | KeyCode::Down => self.focus(1),
            KeyCode::BackTab | KeyCode::Up => self.focus(4),
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => {
                self.cursor = (self.cursor + 1).min(self.fields[self.active].chars().count())
            }
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.fields[self.active].chars().count(),
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.remove_char();
            }
            KeyCode::Delete => self.remove_char(),
            KeyCode::Enter if self.active == 4 => self.insert("\n"),
            KeyCode::Enter => self.focus(1),
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.insert(&c.to_string())
            }
            _ => {}
        }
    }
    fn remove_char(&mut self) {
        if let Some((index, _)) = self.fields[self.active].char_indices().nth(self.cursor) {
            self.fields[self.active].remove(index);
            self.update_total();
        }
    }
}

#[derive(Clone, Copy)]
pub enum Confirm {
    Delete,
    Discard,
}

pub struct App {
    pub project_name: String,
    pub entries: Vec<Entry>,
    pub selection: TableState,
    pub form: Option<Form>,
    pub confirm: Option<Confirm>,
    pub error: Option<String>,
    pub save_message: Option<&'static str>,
    pub quit: bool,
    store: Store,
}

impl App {
    pub fn new(store: Store) -> Result<Self> {
        let entries = store.entries()?;
        let selection =
            TableState::default().with_selected(if entries.is_empty() { None } else { Some(0) });
        Ok(Self {
            project_name: "Work log".into(),
            entries,
            selection,
            form: None,
            confirm: None,
            error: None,
            save_message: None,
            quit: false,
            store,
        })
    }
    pub fn row_count(&self) -> usize {
        self.entries.iter().map(|entry| entry.sessions.len()).sum()
    }
    pub fn selected_session(&self) -> Option<(&Entry, usize)> {
        let mut row = self.selection.selected()?;
        for entry in &self.entries {
            if row < entry.sessions.len() {
                return Some((entry, row));
            }
            row -= entry.sessions.len();
        }
        None
    }
    pub fn selected(&self) -> Option<&Entry> {
        self.selected_session().map(|(entry, _)| entry)
    }
    fn reload(&mut self, target: Option<(String, usize)>) -> Result<()> {
        self.entries = self.store.entries()?;
        let selected = target
            .and_then(|(date, session)| {
                let mut offset = 0;
                for entry in &self.entries {
                    if entry.date.to_string() == date {
                        return Some(offset + session.min(entry.sessions.len() - 1));
                    }
                    offset += entry.sessions.len();
                }
                None
            })
            .or_else(|| {
                if self.row_count() == 0 {
                    None
                } else {
                    Some(
                        self.selection
                            .selected()
                            .unwrap_or(0)
                            .min(self.row_count() - 1),
                    )
                }
            });
        self.selection.select(selected);
        Ok(())
    }
    fn populate_notes(&mut self) -> Result<()> {
        let Some(form) = &mut self.form else {
            return Ok(());
        };
        if form.original_date.is_some() {
            return Ok(());
        }
        let Ok(date) = parse_date(&form.fields[0]) else {
            return Ok(());
        };
        if form.notes_date == Some(date) {
            return Ok(());
        }
        let entry = self.store.load_day(date)?;
        form.day_sessions = entry.as_ref().map_or(0, |entry| entry.sessions.len());
        form.fields[4] = entry.map(|entry| entry.work).unwrap_or_default();
        form.initial[4] = form.fields[4].clone();
        form.notes_date = Some(date);
        Ok(())
    }
    fn save(&mut self) -> Result<()> {
        if let Some(form) = &self.form {
            let entry = Entry::parse(&form.fields)?;
            let session = entry.sessions[0].clone();
            let (saved, index) = if let Some(original) = &form.original_date {
                if *original != entry.date.to_string() {
                    bail!(
                        "An existing session cannot move to another date. Add a new log instead."
                    );
                }
                let index = form.session_index.unwrap_or(0);
                (
                    self.store
                        .edit_session(entry.date, index, session, entry.work)?,
                    index,
                )
            } else {
                let saved = self.store.append_session(entry.date, session, entry.work)?;
                let index = saved.sessions.len() - 1;
                (saved, index)
            };
            let message = if form.original_date.is_some() {
                "Work entry updated."
            } else {
                "Work entry logged."
            };
            self.form = None;
            self.reload(Some((saved.date.to_string(), index)))?;
            self.save_message = Some(message);
        }
        Ok(())
    }
    pub fn event(&mut self, event: Event) {
        if self.error.is_some() || self.save_message.is_some() {
            if let Event::Key(key) = event
                && key.kind != KeyEventKind::Release
                && matches!(key.code, KeyCode::Enter | KeyCode::Esc)
            {
                self.error = None;
                self.save_message = None;
            }
            return;
        }
        if let Event::Paste(text) = &event {
            if self.confirm.is_none()
                && let Some(form) = &mut self.form
            {
                form.insert(text);
            }
            if let Err(error) = self.populate_notes() {
                self.error = Some(format!("{error:#}"));
            }
            return;
        }
        let Event::Key(key) = event else {
            return;
        };
        if key.kind == KeyEventKind::Release {
            return;
        }
        if let Err(error) = self.key(key) {
            self.error = Some(format!("{error:#}"));
        }
    }
    fn key(&mut self, key: KeyEvent) -> Result<()> {
        if let Some(confirm) = self.confirm {
            match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.confirm = None;
                    match confirm {
                        Confirm::Discard => {
                            self.form = None;
                        }
                        Confirm::Delete => {
                            if let Some((entry, index)) = self.selected_session() {
                                self.store.delete_session(entry.date, index)?;
                                self.reload(None)?;
                            }
                        }
                    }
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => self.confirm = None,
                _ => {}
            }
            return Ok(());
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if self.form.is_some() {
            if is_save_key(key) {
                self.save()?;
            } else if key.code == KeyCode::Esc || (ctrl && key.code == KeyCode::Char('c')) {
                if self.form.as_ref().is_some_and(Form::dirty) {
                    self.confirm = Some(Confirm::Discard);
                } else {
                    self.form = None;
                }
            } else if let Some(form) = &mut self.form {
                form.key(key);
                self.populate_notes()?;
            }
            return Ok(());
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Char('c') if ctrl => self.quit = true,
            KeyCode::Char('n') => {
                self.form = Some(Form::new(None));
                self.populate_notes()?;
            }
            KeyCode::Char('e') | KeyCode::Enter => {
                if let Some((entry, index)) = self.selected_session() {
                    self.form = Some(Form::edit(entry, index));
                }
            }
            KeyCode::Char('d') if self.selected().is_some() => self.confirm = Some(Confirm::Delete),
            KeyCode::Down | KeyCode::Char('j') if self.row_count() > 0 => {
                self.selection.select(Some(
                    (self.selection.selected().unwrap_or(0) + 1).min(self.row_count() - 1),
                ));
            }
            KeyCode::Up | KeyCode::Char('k') => self
                .selection
                .select(self.selection.selected().map(|i| i.saturating_sub(1))),
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn press(app: &mut App, code: KeyCode, modifiers: KeyModifiers) {
        app.event(Event::Key(KeyEvent::new(code, modifiers)));
    }
    #[test]
    fn form_save_edit_cancel_and_delete_flow() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(Store::open(&dir.path().join("test.db")).unwrap()).unwrap();
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        app.form.as_mut().unwrap().fields[4] = "Implement TUI".into();
        press(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
        assert_eq!(app.entries.len(), 1);
        assert!(app.form.is_none());
        assert_eq!(app.save_message, Some("Work entry logged."));
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert!(app.form.is_none());
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        app.form.as_mut().unwrap().fields[4] = "Unsaved".into();
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        assert!(app.confirm.is_some());
        press(&mut app, KeyCode::Char('y'), KeyModifiers::NONE);
        assert_eq!(app.entries[0].work, "Implement TUI");
        press(&mut app, KeyCode::Char('d'), KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        assert_eq!(app.entries.len(), 1);
        press(&mut app, KeyCode::Char('d'), KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('y'), KeyModifiers::NONE);
        assert!(app.entries.is_empty());
    }
    #[test]
    fn unicode_editing_and_failed_save_keep_the_form() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(Store::open(&dir.path().join("test.db")).unwrap()).unwrap();
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
        assert!(app.form.is_some());
        assert!(app.entries.is_empty());
        let form = app.form.as_mut().unwrap();
        form.active = 4;
        form.cursor = 0;
        form.insert("café 🦀");
        form.key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        assert_eq!(form.fields[4], "café ");
    }
    #[test]
    fn cancel_confirmation_can_return_to_editing_and_save() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(Store::open(&dir.path().join("hours")).unwrap()).unwrap();
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        app.form.as_mut().unwrap().fields[4] = "Draft work".into();
        press(&mut app, KeyCode::Esc, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        assert!(app.confirm.is_none());
        assert_eq!(app.form.as_ref().unwrap().fields[4], "Draft work");
        press(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('e'), KeyModifiers::NONE);
        app.form.as_mut().unwrap().fields[4] = "Updated work".into();
        press(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
        assert_eq!(app.entries.len(), 1);
        assert_eq!(app.entries[0].work, "Updated work");
        assert_eq!(app.save_message, Some("Work entry updated."));
    }
    #[test]
    fn second_log_on_today_appends_and_prefills_shared_notes() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(Store::open(dir.path()).unwrap()).unwrap();
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        assert_eq!(
            app.form.as_ref().unwrap().fields[0],
            Local::now().date_naive().to_string()
        );
        app.form.as_mut().unwrap().fields[4] = "Original work".into();
        press(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        assert_eq!(
            app.form.as_ref().unwrap().fields[0],
            Local::now().date_naive().to_string()
        );
        assert_eq!(app.form.as_ref().unwrap().fields[4], "Original work");
        app.form.as_mut().unwrap().fields[4] = "Original work and review".into();
        press(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
        assert!(app.form.is_none());
        assert_eq!(app.entries.len(), 1);
        assert_eq!(app.row_count(), 2);
        assert_eq!(app.entries[0].sessions.len(), 2);
        assert_eq!(app.entries[0].minutes(), 960);
        assert_eq!(app.entries[0].work, "Original work and review");
        assert_eq!(app.selected_session().unwrap().1, 1);
    }
    #[test]
    fn paste_and_navigation_handle_multiline_unicode() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(Store::open(&dir.path().join("hours")).unwrap()).unwrap();
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        press(&mut app, KeyCode::BackTab, KeyModifiers::SHIFT);
        app.event(Event::Paste("café 🦀\nReview".into()));
        press(&mut app, KeyCode::Home, KeyModifiers::NONE);
        press(&mut app, KeyCode::Delete, KeyModifiers::NONE);
        assert_eq!(app.form.as_ref().unwrap().fields[4], "afé 🦀\nReview");
        press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(app.form.as_ref().unwrap().active, 0);
    }
    #[test]
    fn auto_total_updates_and_tab_skips_the_read_only_value() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(Store::open(dir.path()).unwrap()).unwrap();
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('u'), KeyModifiers::CONTROL);
        assert!(app.form.as_ref().unwrap().fields[3].is_empty());
        app.event(Event::Paste("09:30".into()));
        press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('u'), KeyModifiers::CONTROL);
        app.event(Event::Paste("11:15".into()));
        assert_eq!(app.form.as_ref().unwrap().fields[3], "01:45");
        press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        assert_eq!(app.form.as_ref().unwrap().active, 4);
        app.event(Event::Paste("Onboarding".into()));
        press(&mut app, KeyCode::BackTab, KeyModifiers::SHIFT);
        assert_eq!(app.form.as_ref().unwrap().active, 2);
        press(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
        assert_eq!(app.entries[0].minutes(), 105);
        assert_eq!(app.store.entries().unwrap()[0].minutes(), 105);
    }
    #[test]
    fn automatic_total_handles_overnight_and_rejects_equal_times() {
        let mut form = Form::new(None);
        form.focus(1);
        form.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        form.insert("22:00");
        form.focus(1);
        form.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        form.insert("02:30");
        assert_eq!(form.fields[3], "04:30");
        form.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        form.insert("22:00");
        assert!(form.fields[3].is_empty());
        form.fields[4] = "Work".into();
        assert!(Entry::parse(&form.fields).is_err());
    }
    #[test]
    fn editing_notes_preserves_existing_total_until_times_change() {
        let entry = Entry::parse(
            &["2026-10-29", "09:00", "17:00", "07:30", "Previous work"].map(str::to_string),
        )
        .unwrap();
        let mut form = Form::new(Some(&entry));
        form.focus(4);
        form.insert(" and review");
        assert_eq!(Entry::parse(&form.fields).unwrap().minutes(), 450);
        form.focus(1);
        form.focus(1); // Date, then start.
        form.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        form.insert("10:00");
        assert_eq!(form.fields[3], "07:00");
    }
    #[test]
    fn date_changes_load_the_matching_days_notes_and_new_log_always_uses_today() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        store
            .append_session(
                "2020-01-02".parse().unwrap(),
                crate::model::Session::parse("09:00", "10:00", "").unwrap(),
                "Old day notes".into(),
            )
            .unwrap();
        let mut app = App::new(store).unwrap();
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        assert_eq!(
            app.form.as_ref().unwrap().fields[0],
            Local::now().date_naive().to_string()
        );
        press(&mut app, KeyCode::Char('u'), KeyModifiers::CONTROL);
        app.event(Event::Paste("2020-01-02".into()));
        assert_eq!(app.form.as_ref().unwrap().fields[4], "Old day notes");
        assert_eq!(app.form.as_ref().unwrap().day_sessions, 1);
        press(&mut app, KeyCode::Char('u'), KeyModifiers::CONTROL);
        app.event(Event::Paste("2020-01-03".into()));
        assert!(app.form.as_ref().unwrap().fields[4].is_empty());
    }
    #[test]
    fn selecting_second_session_edits_it_and_updates_the_shared_day_notes() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let date = "2026-10-29".parse().unwrap();
        store
            .append_session(
                date,
                crate::model::Session::parse("09:00", "10:00", "").unwrap(),
                "Morning".into(),
            )
            .unwrap();
        store
            .append_session(
                date,
                crate::model::Session::parse("13:00", "14:00", "").unwrap(),
                "Morning and afternoon".into(),
            )
            .unwrap();
        let mut app = App::new(store).unwrap();
        press(&mut app, KeyCode::Down, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('e'), KeyModifiers::NONE);
        assert_eq!(app.form.as_ref().unwrap().fields[1], "13:00");
        press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('u'), KeyModifiers::CONTROL);
        app.event(Event::Paste("14:30".into()));
        press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('u'), KeyModifiers::CONTROL);
        app.event(Event::Paste("Updated shared notes".into()));
        press(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(app.entries[0].sessions[0].minutes, 60);
        assert_eq!(app.entries[0].sessions[1].minutes, 90);
        assert_eq!(app.entries[0].work, "Updated shared notes");
        press(&mut app, KeyCode::Char('d'), KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('y'), KeyModifiers::NONE);
        assert_eq!(app.entries[0].sessions.len(), 1);
        assert_eq!(app.entries[0].work, "Updated shared notes");
    }
    #[test]
    fn missing_end_cannot_append_a_partial_session_or_change_shared_notes() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(Store::open(dir.path()).unwrap()).unwrap();
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        app.form.as_mut().unwrap().fields[4] = "Original".into();
        press(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
        press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
        press(&mut app, KeyCode::Char('n'), KeyModifiers::NONE);
        app.form.as_mut().unwrap().fields[2].clear();
        app.form.as_mut().unwrap().fields[4] = "Unsaved".into();
        press(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
        assert!(app.error.is_some());
        assert!(app.form.is_some());
        let saved = app.store.entries().unwrap();
        assert_eq!(saved[0].sessions.len(), 1);
        assert_eq!(saved[0].work, "Original");
    }
}
