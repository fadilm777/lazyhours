use anyhow::{Context, Result, bail};
use directories::ProjectDirs;
use rusqlite::{Connection, params};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub id: i64,
    pub name: String,
    pub hours_folder: PathBuf,
}

pub struct Projects {
    connection: Connection,
}

pub fn default_database() -> Result<PathBuf> {
    Ok(ProjectDirs::from("", "", "lazyhours")
        .context("Cannot locate local application storage; use --project-db PATH")?
        .data_local_dir()
        .join("projects.sqlite3"))
}

impl Projects {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let connection = Connection::open(path)
            .with_context(|| format!("Cannot open project database {}", path.display()))?;
        connection.busy_timeout(std::time::Duration::from_secs(3))?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS projects (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL COLLATE NOCASE UNIQUE CHECK(length(trim(name)) > 0),
            hours_folder TEXT NOT NULL UNIQUE CHECK(length(hours_folder) > 0)
        );",
        )?;
        Ok(Self { connection })
    }
    pub fn list(&self) -> Result<Vec<Project>> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, hours_folder FROM projects ORDER BY name COLLATE NOCASE, id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Project {
                id: row.get(0)?,
                name: row.get(1)?,
                hours_folder: PathBuf::from(row.get::<_, String>(2)?),
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }
    pub fn create(&self, name: &str, hours_folder: &Path) -> Result<Project> {
        let name = name.trim();
        if name.is_empty() {
            bail!("Project name cannot be empty.");
        }
        if hours_folder.as_os_str().is_empty() {
            bail!("Hours folder cannot be empty.");
        }
        std::fs::create_dir_all(hours_folder)
            .with_context(|| format!("Cannot create hours folder {}", hours_folder.display()))?;
        let hours_folder = hours_folder.canonicalize()?;
        let folder_text = hours_folder
            .to_str()
            .context("Hours folder must be a Unicode path")?;
        self.connection
            .execute(
                "INSERT INTO projects (name, hours_folder) VALUES (?1, ?2)",
                params![name, folder_text],
            )
            .context("Could not add project. Project names and hours folders must be unique.")?;
        Ok(Project {
            id: self.connection.last_insert_rowid(),
            name: name.into(),
            hours_folder,
        })
    }
}

pub fn expand_path(value: &str) -> Result<PathBuf> {
    if let Some(relative) = value.strip_prefix("~/") {
        Ok(PathBuf::from(
            std::env::var_os("HOME").context("Cannot expand ~; enter an absolute path")?,
        )
        .join(relative))
    } else {
        Ok(PathBuf::from(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persists_project_and_creates_hours_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("local/projects.sqlite3");
        let projects = Projects::open(&path).unwrap();
        let project = projects
            .create("  Client A  ", &dir.path().join("hours/client-a"))
            .unwrap();
        assert_eq!(project.name, "Client A");
        assert!(project.hours_folder.is_dir());
        assert!(project.hours_folder.is_absolute());
        drop(projects);
        assert_eq!(
            Projects::open(&path).unwrap().list().unwrap(),
            vec![project]
        );
    }
    #[test]
    fn rejects_duplicate_names_and_shared_folders() {
        let dir = tempfile::tempdir().unwrap();
        let projects = Projects::open(&dir.path().join("projects.sqlite3")).unwrap();
        let first = projects.create("Client", &dir.path().join("a")).unwrap();
        assert!(projects.create("client", &dir.path().join("b")).is_err());
        assert!(projects.create("Other", &first.hours_folder).is_err());
        assert_eq!(projects.list().unwrap(), vec![first]);
    }
    #[test]
    fn empty_names_paths_and_non_directory_paths_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let projects = Projects::open(&dir.path().join("projects.sqlite3")).unwrap();
        assert!(projects.create("  ", &dir.path().join("a")).is_err());
        assert!(projects.create("Client", Path::new("")).is_err());
        let file = dir.path().join("file");
        std::fs::write(&file, "keep").unwrap();
        assert!(projects.create("Client", &file).is_err());
        assert!(projects.list().unwrap().is_empty());
    }
    #[test]
    fn independent_projects_keep_daily_logs_separate() {
        let dir = tempfile::tempdir().unwrap();
        let projects = Projects::open(&dir.path().join("projects.sqlite3")).unwrap();
        let a = projects.create("Zeta", &dir.path().join("a")).unwrap();
        let b = projects.create("Alpha", &dir.path().join("b")).unwrap();
        let entry = crate::model::Entry::parse(
            &["2026-10-01", "09:00", "10:00", "", "Client A work"].map(str::to_string),
        )
        .unwrap();
        let mut store = crate::store::Store::open(&a.hours_folder).unwrap();
        store.save(&entry, None).unwrap();
        assert!(
            crate::store::Store::open(&b.hours_folder)
                .unwrap()
                .entries()
                .unwrap()
                .is_empty()
        );
        assert_eq!(projects.list().unwrap()[0].name, "Alpha");
    }
    #[test]
    fn corrupt_database_is_left_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projects.sqlite3");
        std::fs::write(&path, "invalid database").unwrap();
        assert!(Projects::open(&path).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "invalid database");
    }
}
