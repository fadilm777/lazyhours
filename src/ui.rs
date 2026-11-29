use crate::{
    app::{App, Confirm, Form},
    model::{duration, parse_date, week_minutes},
};
use chrono::{Datelike, Local};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Flex, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Clear, Paragraph, Row, Table, Wrap},
};
use unicode_width::UnicodeWidthStr;

const ACCENT: Color = Color::Cyan;
fn panel(title: &str) -> Block<'_> {
    Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::DarkGray))
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if area.width < 70 || area.height < 24 {
        frame.render_widget(Paragraph::new("lazyhours\n\nPlease resize your terminal to at least 70 columns × 24 rows.\nYour entries and current form are preserved.").wrap(Wrap{trim:false}).block(panel(" Terminal size ")),area);
        return;
    }
    let regions = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(2),
    ])
    .split(area);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                " lazyhours ",
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!("/ {}", app.project_name)),
        ]))
        .block(Block::default().borders(Borders::BOTTOM)),
        regions[0],
    );
    if let Some(form) = &app.form {
        draw_form(frame, form, regions[1]);
    } else {
        draw_log(frame, app, regions[1]);
    }
    let help = if app.form.is_some() {
        " Tab/Shift+Tab field · ←/→ cursor · Enter next/newline · Ctrl+R save · Esc cancel"
    } else {
        " n new session · Enter/e edit · d delete session · ↑/↓ select · q quit"
    };
    frame.render_widget(
        Paragraph::new(help)
            .wrap(Wrap { trim: false })
            .style(Style::default().fg(Color::Gray)),
        regions[2],
    );
    if let Some(confirm) = app.confirm {
        let area = Rect::new(area.x + 8, area.y + area.height / 2 - 3, area.width - 16, 6);
        frame.render_widget(Clear, area);
        let text = match confirm {
            Confirm::Delete => {
                let (entry, index) = app
                    .selected_session()
                    .expect("confirmation requires a selected session");
                let session = &entry.sessions[index];
                let note = if entry.sessions.len() == 1 {
                    "Last session: also removes this day's work notes."
                } else {
                    "Other sessions and the shared work notes will remain."
                };
                format!(
                    "Delete {}–{} on {}?\n{}\n[y] Delete session    [n / Esc] Keep it",
                    session.start.format("%H:%M"),
                    session.end.format("%H:%M"),
                    entry.date,
                    note
                )
            }
            Confirm::Discard => {
                "Discard unsaved changes?\n\n[y] Discard    [n / Esc] Continue editing".into()
            }
        };
        frame.render_widget(
            Paragraph::new(text)
                .wrap(Wrap { trim: false })
                .block(panel(" Confirm ").border_style(Style::default().fg(Color::Yellow))),
            area,
        );
    }
    if let Some(error) = &app.error {
        draw_error(frame, error);
    } else if let Some(message) = app.save_message {
        let dialog = area.centered(Constraint::Length(32), Constraint::Length(5));
        draw_message(frame, dialog, " Success ", message, Color::LightGreen);
    }
}

/// Errors appear only when an operation fails; no persistent status panel.
pub fn draw_error(frame: &mut Frame, message: &str) {
    let area = frame.area();
    let width = area.width.saturating_sub(12).max(1);
    let height = area.height.saturating_sub(4).clamp(1, 10);
    let dialog = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    draw_message(frame, dialog, " Error ", message, Color::LightRed);
}

fn draw_message(frame: &mut Frame, dialog: Rect, title: &str, message: &str, color: Color) {
    frame.render_widget(Clear, dialog);
    frame.render_widget(
        Paragraph::new(format!("{message}\n\nEnter / Esc to close"))
            .wrap(Wrap { trim: false })
            .style(Style::default().fg(color))
            .block(panel(title).border_style(Style::default().fg(color))),
        dialog,
    );
}

fn draw_log(frame: &mut Frame, app: &mut App, area: Rect) {
    let regions = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(4),
        Constraint::Length(7),
    ])
    .split(area);
    let today = Local::now().date_naive();
    let today_minutes: u32 = app
        .entries
        .iter()
        .filter(|e| e.date == today)
        .map(|e| e.minutes())
        .sum();
    let month_minutes: u32 = app
        .entries
        .iter()
        .filter(|e| e.date.year() == today.year() && e.date.month() == today.month())
        .map(|e| e.minutes())
        .sum();
    let summary = panel(" At a glance ");
    let inner = summary.inner(regions[0]);
    frame.render_widget(summary, regions[0]);
    let columns = Layout::horizontal([Constraint::Ratio(1, 4); 4]).split(inner);
    for (index, (label, value)) in [
        ("Today", duration(today_minutes)),
        ("This week", duration(week_minutes(&app.entries, today))),
        ("This month", duration(month_minutes)),
        ("Logged days", app.entries.len().to_string()),
    ]
    .into_iter()
    .enumerate()
    {
        let border = if index < 3 {
            Borders::RIGHT
        } else {
            Borders::NONE
        };
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled(label, Style::default().fg(Color::Gray)),
                Line::styled(
                    value,
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
            ])
            .alignment(Alignment::Center)
            .block(
                Block::default()
                    .borders(border)
                    .border_style(Style::default().fg(Color::DarkGray)),
            ),
            columns[index],
        );
    }
    if app.entries.is_empty() {
        frame.render_widget(
            Paragraph::new("\n  Your work log starts here.\n  Press n to add your first workday.")
                .block(panel(" Workdays ")),
            regions[1],
        );
    } else {
        let divider = || Cell::from("│").style(Style::default().fg(Color::Gray));
        let rows = app.entries.iter().flat_map(|entry| {
            entry.sessions.iter().map(|session| {
                Row::new(vec![
                    Cell::from(entry.date.format("%a").to_string()),
                    divider(),
                    Cell::from(entry.date.to_string()),
                    divider(),
                    Cell::from(session.start.format("%H:%M").to_string()),
                    divider(),
                    Cell::from(session.end.format("%H:%M").to_string()),
                    divider(),
                    Cell::from(duration(session.minutes)),
                ])
            })
        });
        let table = Table::new(
            rows,
            [
                Constraint::Length(3),
                Constraint::Length(1),
                Constraint::Length(10),
                Constraint::Length(1),
                Constraint::Length(5),
                Constraint::Length(1),
                Constraint::Length(5),
                Constraint::Length(1),
                Constraint::Length(6),
            ],
        )
        .column_spacing(1)
        .flex(Flex::Start)
        .header(
            Row::new(vec![
                Cell::from("Day"),
                divider(),
                Cell::from("Date"),
                divider(),
                Cell::from("Start"),
                divider(),
                Cell::from("End"),
                divider(),
                Cell::from("Worked"),
            ])
            .style(Style::default().fg(ACCENT))
            .bottom_margin(1),
        )
        .row_highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("› ")
        .block(panel(" Workdays · newest first "));
        frame.render_stateful_widget(table, regions[1], &mut app.selection);
    }
    let selected = app.selected();
    let title = selected
        .map(|entry| {
            format!(
                " Work done · {} · {} sessions ",
                entry.date,
                entry.sessions.len()
            )
        })
        .unwrap_or_else(|| " Work done ".into());
    let details = selected
        .map(|entry| entry.work.as_str())
        .unwrap_or("Select a session to see this day's shared work description.");
    frame.render_widget(
        Paragraph::new(details)
            .wrap(Wrap { trim: false })
            .block(panel(&title)),
        regions[2],
    );
}

fn draw_form(frame: &mut Frame, form: &Form, area: Rect) {
    let regions = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(3),
        Constraint::Length(3),
        Constraint::Length(3),
        Constraint::Length(3),
        Constraint::Min(3),
    ])
    .split(area);
    let heading = if form.original_date.is_some() {
        " Edit session"
    } else {
        " New session"
    };
    frame.render_widget(
        Paragraph::new(format!(
            "{heading} · {} saved for this date · earlier end = next day",
            form.day_sessions
        ))
        .style(Style::default().fg(ACCENT)),
        regions[0],
    );
    let date_title = parse_date(&form.fields[0])
        .map(|date| format!(" Date · {} · YYYY-MM-DD ", date.format("%A")))
        .unwrap_or_else(|_| " Date · YYYY-MM-DD ".into());
    field(frame, form, 0, &date_title, regions[1]);
    field(frame, form, 1, " Start · HH:MM ", regions[2]);
    field(frame, form, 2, " End · HH:MM ", regions[3]);
    let total = if form.fields[3].is_empty() {
        "--:--"
    } else {
        &form.fields[3]
    };
    frame.render_widget(
        Paragraph::new(total)
            .style(Style::default().fg(ACCENT))
            .block(panel(" Total · automatic ")),
        regions[4],
    );
    field(
        frame,
        form,
        4,
        " Work done · shared for this date ",
        regions[5],
    );
}

fn field(frame: &mut Frame, form: &Form, index: usize, title: &str, area: Rect) {
    let active = index == form.active;
    let block = panel(title).border_style(Style::default().fg(if active {
        ACCENT
    } else {
        Color::DarkGray
    }));
    let inner = block.inner(area);
    let prefix: String = form.fields[index]
        .chars()
        .take(if active { form.cursor } else { 0 })
        .collect();
    let row = prefix
        .chars()
        .filter(|c| *c == '\n')
        .count()
        .min(u16::MAX as usize) as u16;
    let col = prefix
        .rsplit('\n')
        .next()
        .unwrap_or("")
        .width()
        .min(u16::MAX as usize) as u16;
    let scroll_y = row.saturating_sub(inner.height.saturating_sub(1));
    let scroll_x = col.saturating_sub(inner.width.saturating_sub(1));
    frame.render_widget(
        Paragraph::new(form.fields[index].as_str())
            .scroll((scroll_y, scroll_x))
            .block(block),
        area,
    );
    if active && inner.width > 0 && inner.height > 0 {
        frame.set_cursor_position((inner.x + (col - scroll_x), inner.y + (row - scroll_y)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use ratatui::{Terminal, backend::TestBackend};
    fn lines(terminal: &Terminal<TestBackend>) -> Vec<String> {
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect()
            })
            .collect()
    }
    #[test]
    fn renders_empty_log_form_and_small_terminal_without_status() {
        let dir = tempfile::tempdir().unwrap();
        let mut app =
            App::new(crate::store::Store::open(&dir.path().join("hours")).unwrap()).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(70, 24)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let content = lines(&terminal).join("\n");
        assert!(content.contains("Your work log starts here"));
        assert!(!content.contains("Status"));
        assert!(content.contains("Today"));
        assert!(content.contains("This week"));
        assert!(content.contains("This month"));
        assert!(content.contains("Logged days"));
        app.event(Event::Key(KeyEvent::new(
            KeyCode::Char('n'),
            KeyModifiers::NONE,
        )));
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let content = lines(&terminal).join("\n");
        assert!(content.contains("New session"));
        let form_lines = lines(&terminal);
        let position = |title: &str| {
            form_lines
                .iter()
                .position(|line| line.contains(title))
                .unwrap()
        };
        assert!(position("Start ·") < position("End ·"));
        assert!(position("End ·") < position("Total ·"));
        assert!(content.contains("Total · automatic"));
        assert!(content.contains("08:00"));
        assert!(content.contains("Work done"));
        assert!(content.contains("Ctrl+R"));
        assert!(!content.contains("Status"));
        let mut small = Terminal::new(TestBackend::new(40, 10)).unwrap();
        small.draw(|f| draw(f, &mut app)).unwrap();
        assert!(lines(&small).join("\n").contains("Please resize"));
    }
    #[test]
    fn summary_columns_align_and_workday_columns_have_matching_pipes() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(crate::store::Store::open(dir.path()).unwrap()).unwrap();
        let entry = crate::model::Entry::parse(
            &["2026-10-29", "09:30", "11:15", "", "Onboarding"].map(str::to_string),
        )
        .unwrap();
        app.entries.push(entry);
        app.selection.select(Some(0));
        let mut previous_dividers = None;
        for width in [70, 100] {
            let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
            terminal.draw(|f| draw(f, &mut app)).unwrap();
            let lines = lines(&terminal);
            let header = lines
                .iter()
                .find(|l| l.contains("Day") && l.contains("Date"))
                .unwrap();
            let row = lines.iter().find(|l| l.contains("2026-10-29")).unwrap();
            let positions = |line: &String| {
                line.chars()
                    .enumerate()
                    .filter_map(|(i, c)| (c == '│').then_some(i))
                    .collect::<Vec<_>>()
            };
            assert_eq!(positions(header), positions(row));
            assert_eq!(positions(row).len(), 6);
            let dividers = positions(row)[1..5].to_vec();
            if let Some(previous) = &previous_dividers {
                assert_eq!(
                    &dividers, previous,
                    "Workdays columns must stay compact and left aligned"
                );
            }
            previous_dividers = Some(dividers);
            assert!(!header.contains("Work done"));
            assert!(!row.contains("Onboarding"));
            assert!(lines.iter().any(|line| line.contains("Onboarding")));
            let row_y = lines.iter().position(|line| line == row).unwrap();
            for x in positions(row).into_iter().skip(1).take(4) {
                let cell = &terminal.backend().buffer()[(x as u16, row_y as u16)];
                assert_ne!(
                    cell.fg, cell.bg,
                    "selected-row separator must remain visible"
                );
            }
            assert!(row.contains("01:45"));
            let summary_header = lines.iter().find(|l| l.contains("Today")).unwrap();
            let summary_row = &lines[lines.iter().position(|l| l == summary_header).unwrap() + 1];
            assert_eq!(positions(summary_header), positions(summary_row));
            assert_eq!(positions(summary_row).len(), 5);
        }
    }
    #[test]
    fn failed_save_displays_dismissible_error_without_status_panel() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(crate::store::Store::open(dir.path()).unwrap()).unwrap();
        app.event(Event::Key(KeyEvent::new(
            KeyCode::Char('n'),
            KeyModifiers::NONE,
        )));
        app.event(Event::Key(KeyEvent::new(
            KeyCode::Char('r'),
            KeyModifiers::CONTROL,
        )));
        assert!(app.error.is_some());
        let mut terminal = Terminal::new(TestBackend::new(70, 24)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let content = lines(&terminal).join("\n");
        assert!(content.contains("Describe the work"));
        assert!(content.contains("Enter / Esc to close"));
        assert!(!content.contains("Status"));
        app.event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(app.error.is_none());
        assert!(app.form.is_some());
    }
    #[test]
    fn successful_save_shows_dismissible_popup() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(crate::store::Store::open(dir.path()).unwrap()).unwrap();
        app.event(Event::Key(KeyEvent::new(
            KeyCode::Char('n'),
            KeyModifiers::NONE,
        )));
        app.form.as_mut().unwrap().fields[4] = "Review".into();
        app.event(Event::Key(KeyEvent::new(
            KeyCode::Char('r'),
            KeyModifiers::CONTROL,
        )));
        let mut terminal = Terminal::new(TestBackend::new(70, 24)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        assert!(lines(&terminal).join("\n").contains("Work entry logged."));
        app.event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(app.save_message.is_none());
        assert!(!app.quit);
    }
    #[test]
    fn multiple_session_rows_share_notes_and_count_as_one_day() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(crate::store::Store::open(dir.path()).unwrap()).unwrap();
        let date = Local::now().date_naive();
        let entry = crate::model::Entry::new(
            date,
            vec![
                crate::model::Session::parse("09:00", "10:00", "").unwrap(),
                crate::model::Session::parse("13:00", "14:30", "").unwrap(),
            ],
            "One shared description".into(),
        )
        .unwrap();
        app.entries.push(entry);
        app.selection.select(Some(1));
        let mut terminal = Terminal::new(TestBackend::new(70, 24)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let lines = lines(&terminal);
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.contains(&date.to_string()))
                .count(),
            3
        ); // Two rows plus the notes title.
        let content = lines.join("\n");
        assert!(content.contains("09:00"));
        assert!(content.contains("13:00"));
        assert_eq!(content.matches("One shared description").count(), 1);
        assert!(content.contains("2 sessions"));
        let summary = lines
            .iter()
            .position(|line| line.contains("Today"))
            .unwrap()
            + 1;
        assert_eq!(lines[summary].matches("02:30").count(), 3); // Today, week and month.
    }
}
