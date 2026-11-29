mod app;
mod model;
mod picker;
mod projects;
mod store;
mod ui;

use anyhow::{Context, Result, bail};
use crossterm::{
    event::{self, DisableBracketedPaste, EnableBracketedPaste},
    execute,
};
use std::io::IsTerminal;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let path = match args.next().as_deref() {
        Some("--help" | "-h") => {
            println!(
                "lazyhours — daily contracting work log\n\nUsage: lazyhours [--project-db PATH]\n\nEvery launch opens a searchable project picker. Use arrows and Enter\nto select; type to filter; Ctrl+N creates a project and its hours folder.\nDaily files: HOURS_FOLDER/YYYY/Month/D.json\nDefault project database: {}\n\nPress n to add a day, e to edit, Ctrl+R to save, q to quit.",
                projects::default_database()?.display()
            );
            return Ok(());
        }
        Some("--project-db") => {
            projects::expand_path(&args.next().context("--project-db requires a path")?)?
        }
        Some(arg) => bail!("Unknown argument {arg}. Use --help."),
        None => projects::default_database()?,
    };
    if args.next().is_some() {
        bail!("Unexpected argument. Use --help.");
    }
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        bail!("Run lazyhours in an interactive terminal.");
    }
    let projects = projects::Projects::open(&path)?;
    let mut terminal = ratatui::init();
    let result = (|| -> Result<()> {
        execute!(std::io::stdout(), EnableBracketedPaste)?;
        let mut picker = picker::Picker::new(projects.list()?);
        let mut app = loop {
            terminal.draw(|frame| picker::draw(frame, &mut picker))?;
            match picker.event(event::read()?, &projects) {
                picker::Action::Stay => {}
                picker::Action::Quit => return Ok(()),
                picker::Action::Open(project) => {
                    match store::Store::open(&project.hours_folder).and_then(app::App::new) {
                        Ok(mut app) => {
                            app.project_name = project.name;
                            break app;
                        }
                        Err(error) => {
                            picker = picker::Picker::new(projects.list()?);
                            picker.error = Some(format!("Cannot open project: {error:#}"));
                        }
                    }
                }
            }
        };
        while !app.quit {
            terminal.draw(|frame| ui::draw(frame, &mut app))?;
            app.event(event::read()?);
        }
        Ok(())
    })();
    let _ = execute!(std::io::stdout(), DisableBracketedPaste);
    ratatui::restore();
    result
}
