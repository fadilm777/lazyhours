use crate::model::{Entry, Session, duration, parse_duration};
use anyhow::{Context, Result, bail};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
pub struct Store {
    root: PathBuf,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionFile {
    start_time: String,
    end_time: String,
    total_time: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DayFile {
    sessions: Vec<SessionFile>,
    total_time: String,
    work_done: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SingleSessionFile {
    start_time: String,
    end_time: String,
    total_time: String,
    work_done: String,
}

impl DayFile {
    fn from_entry(entry: &Entry) -> Self {
        Self {
            sessions: entry
                .sessions
                .iter()
                .map(|s| SessionFile {
                    start_time: s.start.format("%H:%M").to_string(),
                    end_time: s.end.format("%H:%M").to_string(),
                    total_time: Some(duration(s.minutes)),
                })
                .collect(),
            total_time: duration(entry.minutes()),
            work_done: entry.work.clone(),
        }
    }
    fn into_entry(self, date: NaiveDate) -> Result<Entry> {
        let total = parse_duration(&self.total_time)?;
        let sessions = self
            .sessions
            .into_iter()
            .map(|s| {
                if let Some(total) = &s.total_time {
                    parse_duration(total)?;
                }
                Session::parse(
                    &s.start_time,
                    &s.end_time,
                    s.total_time.as_deref().unwrap_or(""),
                )
            })
            .collect::<Result<Vec<_>>>()?;
        let entry = Entry::new(date, sessions, self.work_done)?;
        if entry.minutes() != total {
            bail!("Day total_time must equal the sum of its sessions.");
        }
        Ok(entry)
    }
}

fn decode_day(bytes: &[u8], date: NaiveDate) -> Result<Entry> {
    let value: serde_json::Value = serde_json::from_slice(bytes)?;
    if value.get("sessions").is_some() {
        serde_json::from_value::<DayFile>(value)?.into_entry(date)
    } else {
        let mut old: SingleSessionFile = serde_json::from_value(value)?;
        // Older logs can store a duration such as 2:00.
        if old.total_time.as_bytes().get(1) == Some(&b':') {
            old.total_time.insert(0, '0');
        }
        parse_duration(&old.total_time)?;
        Entry::parse(&[
            date.to_string(),
            old.start_time,
            old.end_time,
            old.total_time,
            old.work_done,
        ])
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        fs::create_dir_all(path)
            .with_context(|| format!("Cannot create hours folder {}", path.display()))?;
        Ok(Self {
            root: path.to_path_buf(),
        })
    }
    fn path(&self, date: NaiveDate) -> Result<PathBuf> {
        let path = self
            .root
            .join(format!("{:04}", date.year()))
            .join(MONTHS[date.month0() as usize])
            .join(format!("{}.json", date.day()));
        if date.day() < 10 {
            let padded = path.with_file_name(format!("{:02}.json", date.day()));
            if padded.try_exists()? {
                if path.try_exists()? {
                    bail!(
                        "Two files exist for {date}: {} and {}",
                        path.display(),
                        padded.display()
                    );
                }
                return Ok(padded);
            }
        }
        Ok(path)
    }
    pub fn entries(&self) -> Result<Vec<Entry>> {
        let mut entries = Vec::new();
        for year in fs::read_dir(&self.root)? {
            let year = year?;
            let name = year.file_name();
            let name = name.to_string_lossy();
            if !year.file_type()?.is_dir() || name.len() != 4 {
                continue;
            }
            let Ok(y) = name.parse::<i32>() else {
                continue;
            };
            for month in fs::read_dir(year.path())? {
                let month = month?;
                if !month.file_type()?.is_dir() {
                    continue;
                }
                let name = month.file_name();
                let Some(month_index) = MONTHS.iter().position(|m| *m == name.to_string_lossy())
                else {
                    continue;
                };
                for day in fs::read_dir(month.path())? {
                    let path = day?.path();
                    if path.extension().is_none_or(|e| e != "json") {
                        continue;
                    }
                    let d: u32 = path
                        .file_stem()
                        .context("Missing day filename")?
                        .to_string_lossy()
                        .parse()
                        .with_context(|| format!("Invalid day filename {}", path.display()))?;
                    let date = NaiveDate::from_ymd_opt(y, month_index as u32 + 1, d)
                        .with_context(|| format!("Invalid date in {}", path.display()))?;
                    if path != self.path(date)? {
                        bail!("Invalid day filename {}", path.display());
                    }
                    let load = || -> Result<Entry> { decode_day(&fs::read(&path)?, date) };
                    entries.push(load().with_context(|| {
                        format!("Cannot read {}; file left unchanged", path.display())
                    })?);
                }
            }
        }
        entries.sort_by_key(|e| std::cmp::Reverse(e.date));
        Ok(entries)
    }
    pub fn load_day(&self, date: NaiveDate) -> Result<Option<Entry>> {
        let path = self.path(date)?;
        match fs::read(&path) {
            Ok(bytes) => decode_day(&bytes, date)
                .with_context(|| format!("Cannot read {}; file left unchanged", path.display()))
                .map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("Cannot read {}", path.display())),
        }
    }
    pub fn append_session(
        &mut self,
        date: NaiveDate,
        session: Session,
        work: String,
    ) -> Result<Entry> {
        let existing = self.load_day(date)?;
        let original = existing.as_ref().map(|_| date.to_string());
        let mut sessions = existing.map(|entry| entry.sessions).unwrap_or_default();
        sessions.push(session);
        let entry = Entry::new(date, sessions, work)?;
        self.save(&entry, original.as_deref())?;
        Ok(entry)
    }
    pub fn edit_session(
        &mut self,
        date: NaiveDate,
        index: usize,
        session: Session,
        work: String,
    ) -> Result<Entry> {
        let mut entry = self
            .load_day(date)?
            .context("Day no longer exists. Reopen the application to refresh.")?;
        *entry
            .sessions
            .get_mut(index)
            .context("Session no longer exists. Reopen the application to refresh.")? = session;
        let entry = Entry::new(date, entry.sessions, work)?;
        self.save(&entry, Some(&date.to_string()))?;
        Ok(entry)
    }
    pub fn delete_session(&mut self, date: NaiveDate, index: usize) -> Result<()> {
        let mut entry = self
            .load_day(date)?
            .context("Day no longer exists. Reopen the application to refresh.")?;
        if index >= entry.sessions.len() {
            bail!("Session no longer exists. Reopen the application to refresh.");
        }
        entry.sessions.remove(index);
        if entry.sessions.is_empty() {
            self.delete(&date.to_string())?;
        } else {
            self.save(&entry, Some(&date.to_string()))?;
        }
        Ok(())
    }
    pub fn save(&mut self, entry: &Entry, original_date: Option<&str>) -> Result<()> {
        let entry = Entry::new(entry.date, entry.sessions.clone(), entry.work.clone())?;
        let path = self.path(entry.date)?;
        if let Some(original) = original_date {
            if original != entry.date.to_string() {
                bail!("The date of an existing entry cannot change. Add a new day instead.");
            }
            if !path.is_file() {
                bail!("Entry no longer exists. Reopen the application to refresh.");
            }
        }
        let parent = path.parent().context("Invalid day path")?;
        fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        if let [session] = entry.sessions.as_slice() {
            let file = SingleSessionFile {
                start_time: session.start.format("%H:%M").to_string(),
                end_time: session.end.format("%H:%M").to_string(),
                total_time: duration(session.minutes),
                work_done: entry.work,
            };
            serde_json::to_writer_pretty(&mut temp, &file)?;
        } else {
            serde_json::to_writer_pretty(&mut temp, &DayFile::from_entry(&entry))?;
        }
        temp.write_all(b"\n")?;
        temp.as_file().sync_all()?;
        if original_date.is_some() {
            temp.persist(&path).map_err(|e| e.error)?;
        } else {
            temp.persist_noclobber(&path)
                .map_err(|e| e.error)
                .with_context(|| {
                    format!(
                        "Cannot create {}. If this date already exists, edit its entry instead.",
                        path.display()
                    )
                })?;
        }
        Ok(())
    }
    pub fn delete(&self, date: &str) -> Result<()> {
        fs::remove_file(self.path(date.parse()?)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry() -> Entry {
        Entry::parse(
            &[
                "2026-01-04",
                "09:30",
                "11:15",
                "",
                "Onboarding/Intro meeting with Bowen and Vipul",
            ]
            .map(str::to_string),
        )
        .unwrap()
    }
    #[test]
    fn exact_file_structure_and_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("new/hours");
        let mut store = Store::open(&root).unwrap();
        let entry = entry();
        store.save(&entry, None).unwrap();
        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(root.join("2026/January/4.json")).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"start_time":"09:30","end_time":"11:15","total_time":"01:45","work_done":"Onboarding/Intro meeting with Bowen and Vipul"})
        );
        assert_eq!(Store::open(&root).unwrap().entries().unwrap(), vec![entry]);
    }
    #[test]
    fn duplicates_preserve_file_and_edits_and_deletes_persist() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let mut entry = entry();
        store.save(&entry, None).unwrap();
        entry.work = "Changed".into();
        assert!(store.save(&entry, None).is_err());
        assert_ne!(store.entries().unwrap()[0], entry);
        store.save(&entry, Some("2026-01-04")).unwrap();
        assert_eq!(store.entries().unwrap(), vec![entry.clone()]);
        entry.date = "2026-01-05".parse().unwrap();
        assert!(store.save(&entry, Some("2026-01-04")).is_err());
        store.delete("2026-01-04").unwrap();
        assert!(store.entries().unwrap().is_empty());
    }
    #[test]
    fn padded_day_files_can_be_edited_and_deleted_without_creating_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let mut day = entry();
        store.save(&day, None).unwrap();
        let plain = store.path(day.date).unwrap();
        let padded = plain.with_file_name("04.json");
        fs::rename(&plain, &padded).unwrap();
        assert_eq!(store.entries().unwrap(), vec![day.clone()]);
        day.work = "Updated".into();
        store.save(&day, Some("2026-01-04")).unwrap();
        assert_eq!(store.load_day(day.date).unwrap(), Some(day.clone()));
        assert!(!plain.exists());

        fs::copy(&padded, &plain).unwrap();
        assert!(
            store
                .entries()
                .unwrap_err()
                .to_string()
                .contains("Two files")
        );
        assert!(store.delete("2026-01-04").is_err());
        fs::remove_file(&plain).unwrap();
        store.delete("2026-01-04").unwrap();
        assert!(!padded.exists());
    }
    #[test]
    fn invalid_json_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("2026/January")).unwrap();
        let path = dir.path().join("2026/January/4.json");
        fs::write(&path, "bad json").unwrap();
        assert!(Store::open(dir.path()).unwrap().entries().is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "bad json");
    }
    #[test]
    fn invalid_dates_and_duration_report_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        store.save(&entry(), None).unwrap();
        let path = dir.path().join("2026/January/4.json");
        let text = fs::read_to_string(&path).unwrap().replace("01:45", "01:99");
        fs::write(&path, text).unwrap();
        assert!(format!("{:#}", store.entries().unwrap_err()).contains("4.json"));
    }
    #[test]
    fn months_days_and_years_are_sorted_and_named_correctly() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        for date in ["2026-10-01", "2026-12-31", "2025-02-28", "2024-02-29"] {
            let mut entry = entry();
            entry.date = date.parse().unwrap();
            store.save(&entry, None).unwrap();
        }
        assert!(dir.path().join("2026/October/1.json").is_file());
        assert!(dir.path().join("2026/December/31.json").is_file());
        let entries = store.entries().unwrap();
        assert_eq!(entries[0].date.to_string(), "2026-12-31");
        assert_eq!(entries[3].date.to_string(), "2024-02-29");
    }
    #[test]
    fn impossible_calendar_date_is_reported_without_changing_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let mut e = entry();
        e.date = "2026-02-28".parse().unwrap();
        store.save(&e, None).unwrap();
        let old = dir.path().join("2026/February/28.json");
        let invalid = dir.path().join("2026/February/29.json");
        fs::rename(old, &invalid).unwrap();
        let bytes = fs::read(&invalid).unwrap();
        assert!(format!("{:#}", store.entries().unwrap_err()).contains("29.json"));
        assert_eq!(fs::read(invalid).unwrap(), bytes);
    }
    #[test]
    fn zero_or_invalid_saved_total_and_extra_fields_are_rejected() {
        for total in ["00:00", "24:00", "01:60", "1:45", "-1:00"] {
            let mut file = DayFile::from_entry(&entry());
            file.total_time = total.into();
            assert!(file.into_entry(entry().date).is_err(), "accepted {total}");
        }
        let mut json = serde_json::to_value(DayFile::from_entry(&entry())).unwrap();
        json["client"] = "unexpected metadata".into();
        assert!(serde_json::from_value::<DayFile>(json).is_err());
    }
    #[test]
    fn blocked_save_reports_error_without_writing_a_day() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        fs::write(dir.path().join("2026"), "existing file").unwrap();
        assert!(store.save(&entry(), None).is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join("2026")).unwrap(),
            "existing file"
        );
    }
    #[test]
    fn folder_path_cannot_be_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hours");
        fs::write(&path, "keep").unwrap();
        assert!(Store::open(&path).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "keep");
    }
    #[test]
    fn same_day_sessions_share_one_file_one_description_and_summed_total() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let date = "2026-10-29".parse().unwrap();
        store
            .append_session(
                date,
                Session::parse("09:30", "11:15", "").unwrap(),
                "Onboarding".into(),
            )
            .unwrap();
        let entry = store
            .append_session(
                date,
                Session::parse("13:00", "15:30", "").unwrap(),
                "Onboarding and implementation".into(),
            )
            .unwrap();
        assert_eq!(entry.sessions.len(), 2);
        assert_eq!(entry.minutes(), 255);
        assert_eq!(store.entries().unwrap().len(), 1);
        let path = dir.path().join("2026/October/29.json");
        let json: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(json.as_object().unwrap().len(), 3);
        assert_eq!(json["total_time"], "04:15");
        assert_eq!(json["work_done"], "Onboarding and implementation");
        assert_eq!(json["sessions"].as_array().unwrap().len(), 2);
        for session in json["sessions"].as_array().unwrap() {
            assert!(session.get("start_time").is_some());
            assert!(session.get("end_time").is_some());
            assert!(session.get("work_done").is_none());
        }
        assert_eq!(
            Store::open(dir.path()).unwrap().entries().unwrap(),
            vec![entry]
        );
    }
    #[test]
    fn legacy_files_stay_unchanged_until_saved_then_preserve_old_total_on_append() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("2026/October");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("29.json");
        let old = r#"{"start_time":"09:00","end_time":"17:00","total_time":"7:30","work_done":"Previous work"}"#;
        fs::write(&path, old).unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let date = "2026-10-29".parse().unwrap();
        assert_eq!(store.entries().unwrap()[0].minutes(), 450);
        assert_eq!(fs::read_to_string(&path).unwrap(), old);
        let saved = store
            .append_session(
                date,
                Session::parse("18:00", "19:00", "").unwrap(),
                "Previous work and review".into(),
            )
            .unwrap();
        assert_eq!(saved.sessions[0].minutes, 450);
        assert_eq!(saved.minutes(), 510);
        let json: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert!(json.get("sessions").is_some());
        assert!(json.get("start_time").is_none());
    }
    #[test]
    fn missing_session_totals_are_derived_and_checked_against_day_total() {
        let json = r#"{"sessions":[{"start_time":"18:40","end_time":"19:40"},{"start_time":"20:10","end_time":"21:10"}],"total_time":"02:00","work_done":"Review"}"#;
        let day = decode_day(json.as_bytes(), entry().date).unwrap();
        assert_eq!(day.minutes(), 120);
        assert_eq!(day.sessions[1].minutes, 60);
        assert!(decode_day(json.replace("02:00", "01:30").as_bytes(), day.date).is_err());
    }
    #[test]
    fn incomplete_sessions_and_inconsistent_totals_are_rejected_without_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("2026/October");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("29.json");
        for json in [
            r#"{"sessions":[{"start_time":"09:00","total_time":"01:00"}],"total_time":"01:00","work_done":"Work"}"#,
            r#"{"sessions":[{"start_time":"09:00","end_time":"10:00","total_time":"01:00"}],"total_time":"02:00","work_done":"Work"}"#,
            r#"{"sessions":[],"total_time":"01:00","work_done":"Work"}"#,
        ] {
            fs::write(&path, json).unwrap();
            let mut store = Store::open(dir.path()).unwrap();
            assert!(store.entries().is_err());
            assert!(
                store
                    .append_session(
                        "2026-10-29".parse().unwrap(),
                        Session::parse("13:00", "14:00", "").unwrap(),
                        "Extra".into()
                    )
                    .is_err()
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), json);
        }
    }
    #[test]
    fn editing_or_deleting_one_session_preserves_the_others_and_shared_notes() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let date = "2026-10-29".parse().unwrap();
        let morning = Session::parse("09:00", "10:00", "").unwrap();
        store
            .append_session(date, morning.clone(), "Work".into())
            .unwrap();
        store
            .append_session(
                date,
                Session::parse("13:00", "14:00", "").unwrap(),
                "Work".into(),
            )
            .unwrap();
        let edited = store
            .edit_session(
                date,
                1,
                Session::parse("13:00", "14:30", "").unwrap(),
                "Updated daily notes".into(),
            )
            .unwrap();
        assert_eq!(edited.sessions[0], morning);
        assert_eq!(edited.minutes(), 150);
        store.delete_session(date, 1).unwrap();
        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(store.path(date).unwrap()).unwrap()).unwrap();
        assert!(json.get("sessions").is_none());
        assert_eq!(json["start_time"], "09:00");
        let remaining = store.load_day(date).unwrap().unwrap();
        assert_eq!(remaining.sessions, vec![morning]);
        assert_eq!(remaining.work, "Updated daily notes");
        store.delete_session(date, 0).unwrap();
        assert!(store.load_day(date).unwrap().is_none());
    }
    #[test]
    fn append_reads_latest_day_instead_of_replacing_a_cached_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Store::open(dir.path()).unwrap();
        let mut b = Store::open(dir.path()).unwrap();
        let date = "2026-10-29".parse().unwrap();
        let session = Session::parse("09:00", "10:00", "").unwrap();
        a.append_session(date, session.clone(), "First".into())
            .unwrap();
        let _cached = b.entries().unwrap();
        a.append_session(date, session.clone(), "Second".into())
            .unwrap();
        b.append_session(date, session, "Third".into()).unwrap();
        assert_eq!(b.entries().unwrap()[0].sessions.len(), 3);
    }
}
