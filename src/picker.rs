use crate::projects::{Project, Projects, expand_path};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap},
};
use unicode_width::UnicodeWidthStr;

#[derive(Default)]
struct Input {
    text: String,
    cursor: usize,
}
impl Input {
    fn insert(&mut self, value: &str) {
        let value: String = value.chars().filter(|c| !c.is_control()).collect();
        let byte = self.byte_index();
        self.text.insert_str(byte, &value);
        self.cursor += value.chars().count();
    }
    fn byte_index(&self) -> usize {
        self.text
            .char_indices()
            .nth(self.cursor)
            .map(|(i, _)| i)
            .unwrap_or(self.text.len())
    }
    fn key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.text.clear();
                self.cursor = 0;
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.text.chars().count()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.chars().count(),
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.text.remove(self.byte_index());
            }
            KeyCode::Delete if self.cursor < self.text.chars().count() => {
                self.text.remove(self.byte_index());
            }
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
}

#[derive(Default)]
struct NewProject {
    name: Input,
    folder: Input,
    active: usize,
}

pub enum Action {
    Stay,
    Open(Project),
    Quit,
}

pub struct Picker {
    projects: Vec<Project>,
    query: Input,
    matches: Vec<usize>,
    selection: ListState,
    form: Option<NewProject>,
    pub error: Option<String>,
}

/// Case-insensitive subsequence matching; tight, early matches rank first.
fn fuzzy_score(query: &str, candidate: &str) -> Option<usize> {
    let candidate: Vec<_> = candidate.to_lowercase().chars().collect();
    let mut score = 0;
    for word in query.to_lowercase().split_whitespace() {
        let mut offset = 0;
        let mut first = None;
        let mut count = 0;
        for c in word.chars() {
            let position = offset + candidate[offset..].iter().position(|v| *v == c)?;
            first.get_or_insert(position);
            offset = position + 1;
            count += 1;
        }
        let first = first.unwrap_or(0);
        score += first + (offset - first - count) * 4;
    }
    Some(score)
}

impl Picker {
    pub fn new(projects: Vec<Project>) -> Self {
        let mut picker = Self {
            projects,
            query: Input::default(),
            matches: Vec::new(),
            selection: ListState::default(),
            form: None,
            error: None,
        };
        picker.filter();
        picker
    }
    fn filter(&mut self) {
        let mut matches: Vec<_> = self
            .projects
            .iter()
            .enumerate()
            .filter_map(|(index, project)| {
                let candidate = format!("{} {}", project.name, project.hours_folder.display());
                fuzzy_score(&self.query.text, &candidate).map(|score| (score, index))
            })
            .collect();
        matches.sort_by_key(|(score, index)| (*score, *index));
        self.matches = matches.into_iter().map(|(_, index)| index).collect();
        self.selection.select(Some(0));
    }
    fn move_selection(&mut self, forward: bool) {
        let count = self.matches.len() + 1; // The final row creates a new project.
        let current = self.selection.selected().unwrap_or(0).min(count - 1);
        self.selection.select(Some(if forward {
            (current + 1) % count
        } else {
            (current + count - 1) % count
        }));
    }
    fn selected(&self) -> Option<&Project> {
        self.selection
            .selected()
            .and_then(|row| self.matches.get(row))
            .map(|index| &self.projects[*index])
    }
    pub fn event(&mut self, event: Event, projects: &Projects) -> Action {
        if self.error.is_some() {
            if let Event::Key(key) = event
                && key.kind != KeyEventKind::Release
                && matches!(key.code, KeyCode::Enter | KeyCode::Esc)
            {
                self.error = None;
            }
            return Action::Stay;
        }
        match event {
            Event::Paste(value) => {
                if let Some(form) = &mut self.form {
                    if form.active == 0 {
                        form.name.insert(&value);
                    } else {
                        form.folder.insert(&value);
                    }
                } else {
                    self.query.insert(&value);
                    self.filter();
                }
            }
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                if ctrl && key.code == KeyCode::Char('c') {
                    return Action::Quit;
                }
                if self.form.is_some() {
                    match key.code {
                        KeyCode::Esc => {
                            self.form = None;
                        }
                        _ if crate::app::is_save_key(key) => return self.create(projects),
                        KeyCode::Enter if self.form.as_ref().is_some_and(|f| f.active == 1) => {
                            return self.create(projects);
                        }
                        KeyCode::Tab
                        | KeyCode::BackTab
                        | KeyCode::Up
                        | KeyCode::Down
                        | KeyCode::Enter => {
                            if let Some(form) = &mut self.form {
                                form.active = 1 - form.active;
                            }
                        }
                        _ => {
                            if let Some(form) = &mut self.form {
                                if form.active == 0 {
                                    form.name.key(key);
                                } else {
                                    form.folder.key(key);
                                }
                            }
                        }
                    }
                } else {
                    match key.code {
                        KeyCode::Esc => return Action::Quit,
                        KeyCode::Char('n') if ctrl => self.new_project(),
                        KeyCode::Down | KeyCode::Tab => self.move_selection(true),
                        KeyCode::Up | KeyCode::BackTab => self.move_selection(false),
                        KeyCode::Char('p') if ctrl => self.move_selection(false),
                        KeyCode::Enter => {
                            if let Some(project) = self.selected() {
                                return Action::Open(project.clone());
                            }
                            self.new_project();
                        }
                        _ => {
                            let before = self.query.text.clone();
                            self.query.key(key);
                            if before != self.query.text {
                                self.filter();
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        Action::Stay
    }
    fn new_project(&mut self) {
        self.form = Some(NewProject::default());
    }
    fn create(&mut self, projects: &Projects) -> Action {
        let Some(form) = &self.form else {
            return Action::Stay;
        };
        let result = expand_path(form.folder.text.trim())
            .and_then(|folder| projects.create(&form.name.text, &folder));
        match result {
            Ok(project) => Action::Open(project),
            Err(error) => {
                self.error = Some(format!("{error:#}"));
                Action::Stay
            }
        }
    }
}

fn block(title: &str) -> Block<'_> {
    Block::default()
        .borders(Borders::ALL)
        .title(title)
        .border_style(Style::default().fg(Color::DarkGray))
}
fn input(frame: &mut Frame, value: &Input, title: &str, area: Rect, active: bool) {
    let block = block(title).border_style(Style::default().fg(if active {
        Color::Cyan
    } else {
        Color::DarkGray
    }));
    let inner = block.inner(area);
    let col = value.text[..value.byte_index()]
        .width()
        .min(u16::MAX as usize) as u16;
    let scroll = if active {
        col.saturating_sub(inner.width.saturating_sub(1))
    } else {
        0
    };
    frame.render_widget(
        Paragraph::new(value.text.as_str())
            .scroll((0, scroll))
            .block(block),
        area,
    );
    if active && inner.width > 0 && inner.height > 0 {
        frame.set_cursor_position((inner.x + (col - scroll), inner.y));
    }
}

pub fn draw(frame: &mut Frame, picker: &mut Picker) {
    let area = frame.area();
    if area.width < 70 || area.height < 24 {
        frame.render_widget(
            Paragraph::new("Please resize your terminal to at least 70 columns × 24 rows.")
                .wrap(Wrap { trim: false })
                .block(block(" lazyhours ")),
            area,
        );
        return;
    }
    let regions = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(3),
    ])
    .split(area);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                " lazyhours ",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("/ select a project"),
        ])),
        regions[0],
    );
    if let Some(form) = &picker.form {
        let fields = Layout::vertical([
            Constraint::Length(2),
            Constraint::Length(3),
            Constraint::Length(3),
            Constraint::Min(1),
        ])
        .split(regions[1]);
        frame.render_widget(
            Paragraph::new(" New project").style(Style::default().fg(Color::Cyan)),
            fields[0],
        );
        input(
            frame,
            &form.name,
            " Project name ",
            fields[1],
            form.active == 0,
        );
        input(
            frame,
            &form.folder,
            " Hours folder · absolute, relative, or ~/path ",
            fields[2],
            form.active == 1,
        );
    } else {
        let sections = Layout::vertical([
            Constraint::Length(3),
            Constraint::Min(3),
            Constraint::Length(5),
        ])
        .split(regions[1]);
        let mut items: Vec<_> = picker
            .matches
            .iter()
            .map(|index| ListItem::new(picker.projects[*index].name.clone()))
            .collect();
        items.push(ListItem::new("+ New project").style(Style::default().fg(Color::Cyan)));
        let title = format!(
            " Projects · {} / {} ",
            picker.matches.len(),
            picker.projects.len()
        );
        let list = List::new(items)
            .block(block(&title))
            .highlight_symbol("› ")
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            );
        let preview = if let Some(project) = picker.selected() {
            format!(
                "{}\nHours folder: {}",
                project.name,
                project.hours_folder.display()
            )
        } else if picker.projects.is_empty() {
            "No projects yet. Press Enter to create your first project.".into()
        } else if picker.matches.is_empty() {
            "No matching projects. Ctrl+U clears the search; Enter creates a project.".into()
        } else {
            "Press Enter to add a project and choose its hours folder.".into()
        };
        frame.render_stateful_widget(list, sections[1], &mut picker.selection);
        frame.render_widget(
            Paragraph::new(preview)
                .wrap(Wrap { trim: false })
                .block(block(" Preview ")),
            sections[2],
        );
        input(
            frame,
            &picker.query,
            " Search projects · fuzzy name or folder ",
            sections[0],
            true,
        );
    }
    let help = if picker.form.is_some() {
        " Tab / Shift+Tab field · Enter next / create · Ctrl+R create\n Ctrl+U clear field · Esc cancel"
    } else {
        " ↑ / ↓ or Tab / Shift+Tab cycle · Enter select · Type to search\n Ctrl+U clear search · Ctrl+N new project · Esc quit"
    };
    frame.render_widget(
        Paragraph::new(help)
            .wrap(Wrap { trim: false })
            .style(Style::default().fg(Color::Gray)),
        regions[2],
    );
    if let Some(error) = &picker.error {
        crate::ui::draw_error(frame, error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    fn picker() -> Picker {
        Picker::new(
            [
                ("Alpha", "/hours/alpha"),
                ("Polar Aerospace", "/work/drone-hours"),
                ("Zulu", "/hours/zulu"),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, (name, path))| Project {
                id: index as i64,
                name: name.into(),
                hours_folder: PathBuf::from(path),
            })
            .collect(),
        )
    }
    fn event(picker: &mut Picker, db: &Projects, code: KeyCode, modifiers: KeyModifiers) -> Action {
        picker.event(Event::Key(KeyEvent::new(code, modifiers)), db)
    }
    #[test]
    fn arrow_keys_select_without_typing_and_wrap_through_create_action() {
        let dir = tempfile::tempdir().unwrap();
        let db = Projects::open(&dir.path().join("projects.db")).unwrap();
        let mut p = picker();
        assert_eq!(p.selected().unwrap().name, "Alpha");
        event(&mut p, &db, KeyCode::Down, KeyModifiers::NONE);
        assert!(
            matches!(event(&mut p,&db,KeyCode::Enter,KeyModifiers::NONE),Action::Open(project) if project.name=="Polar Aerospace")
        );
        event(&mut p, &db, KeyCode::Up, KeyModifiers::NONE);
        event(&mut p, &db, KeyCode::Up, KeyModifiers::NONE);
        assert!(p.selected().is_none());
        event(&mut p, &db, KeyCode::Down, KeyModifiers::NONE);
        assert_eq!(p.selected().unwrap().name, "Alpha");
    }
    #[test]
    fn live_fuzzy_search_matches_names_paths_and_resets_selection() {
        let dir = tempfile::tempdir().unwrap();
        let db = Projects::open(&dir.path().join("projects.db")).unwrap();
        let mut p = picker();
        event(&mut p, &db, KeyCode::Down, KeyModifiers::NONE);
        p.event(Event::Paste("PLR".into()), &db);
        assert_eq!(p.matches.len(), 1);
        assert_eq!(p.selected().unwrap().name, "Polar Aerospace");
        event(&mut p, &db, KeyCode::Char('u'), KeyModifiers::CONTROL);
        p.event(Event::Paste("drne".into()), &db);
        assert_eq!(p.selected().unwrap().name, "Polar Aerospace");
        p.event(Event::Paste(" impossible".into()), &db);
        assert!(p.matches.is_empty());
        event(&mut p, &db, KeyCode::Char('u'), KeyModifiers::CONTROL);
        assert_eq!(p.matches.len(), 3);
    }
    #[test]
    fn fuzzy_ranking_prefers_tight_matches_and_handles_unicode() {
        assert!(fuzzy_score("abc", "abc").unwrap() < fuzzy_score("abc", "a_b_c").unwrap());
        assert!(fuzzy_score("CAFÉ", "café client").is_some());
        assert!(fuzzy_score("pa hrs", "Polar Aerospace /hours").is_some());
        assert!(fuzzy_score("z", "Alpha").is_none());
    }
    #[test]
    fn empty_list_create_cancel_and_exit_are_keyboard_driven() {
        let dir = tempfile::tempdir().unwrap();
        let db = Projects::open(&dir.path().join("projects.db")).unwrap();
        let mut p = Picker::new(vec![]);
        event(&mut p, &db, KeyCode::Enter, KeyModifiers::NONE);
        assert!(p.form.is_some());
        event(&mut p, &db, KeyCode::Esc, KeyModifiers::NONE);
        assert!(p.form.is_none());
        assert!(matches!(
            event(&mut p, &db, KeyCode::Esc, KeyModifiers::NONE),
            Action::Quit
        ));
        assert!(db.list().unwrap().is_empty());
    }
    #[test]
    fn new_project_form_keeps_input_on_error_and_saves_to_sqlite() {
        let dir = tempfile::tempdir().unwrap();
        let db = Projects::open(&dir.path().join("projects.db")).unwrap();
        let mut p = picker();
        event(&mut p, &db, KeyCode::Char('n'), KeyModifiers::CONTROL);
        p.event(Event::Paste("New client".into()), &db);
        event(&mut p, &db, KeyCode::Char('r'), KeyModifiers::CONTROL);
        assert!(p.form.is_some());
        assert!(db.list().unwrap().is_empty());
        assert!(p.error.is_some());
        event(&mut p, &db, KeyCode::Enter, KeyModifiers::NONE);
        event(&mut p, &db, KeyCode::Tab, KeyModifiers::NONE);
        p.event(
            Event::Paste(dir.path().join("new hours").display().to_string()),
            &db,
        );
        let action = event(&mut p, &db, KeyCode::Enter, KeyModifiers::NONE);
        assert!(
            matches!(action,Action::Open(project) if project.name=="New client" && project.hours_folder.is_dir())
        );
        assert_eq!(db.list().unwrap().len(), 1);
    }
    #[test]
    fn text_editing_preserves_unicode_and_supports_insertion() {
        let mut input = Input::default();
        input.insert("café🦀");
        input.key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        input.key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        input.insert("x");
        input.key(KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE));
        assert_eq!(input.text, "xafé");
    }
    #[test]
    fn one_project_still_waits_for_enter_and_plain_n_and_q_are_search_text() {
        let dir = tempfile::tempdir().unwrap();
        let db = Projects::open(&dir.path().join("projects.db")).unwrap();
        let mut p = Picker::new(vec![picker().projects.remove(0)]);
        assert!(p.form.is_none());
        event(&mut p, &db, KeyCode::Char('n'), KeyModifiers::NONE);
        assert_eq!(p.query.text, "n");
        assert!(matches!(
            event(&mut p, &db, KeyCode::Char('q'), KeyModifiers::NONE),
            Action::Stay
        ));
        event(&mut p, &db, KeyCode::Char('u'), KeyModifiers::CONTROL);
        assert!(matches!(
            event(&mut p, &db, KeyCode::Enter, KeyModifiers::NONE),
            Action::Open(_)
        ));
    }
    #[test]
    fn picker_and_create_form_render_at_minimum_size() {
        let dir = tempfile::tempdir().unwrap();
        let db = Projects::open(&dir.path().join("projects.db")).unwrap();
        let mut p = picker();
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(70, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &mut p)).unwrap();
        let content = |t: &ratatui::Terminal<ratatui::backend::TestBackend>| {
            t.backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect::<String>()
        };
        assert!(content(&terminal).contains("Search projects"));
        assert!(!content(&terminal).contains("Status"));
        assert!(content(&terminal).contains("Polar Aerospace"));
        event(&mut p, &db, KeyCode::Char('n'), KeyModifiers::CONTROL);
        terminal.draw(|frame| draw(frame, &mut p)).unwrap();
        assert!(content(&terminal).contains("Hours folder"));
        assert!(content(&terminal).contains("Ctrl+R create"));
    }
}
