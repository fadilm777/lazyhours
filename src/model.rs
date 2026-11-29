use anyhow::{Result, bail};
use chrono::{Datelike, NaiveDate, NaiveTime, Timelike};

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub start: NaiveTime,
    pub end: NaiveTime,
    pub minutes: u32,
}

impl Session {
    pub fn parse(start: &str, end: &str, total: &str) -> Result<Self> {
        let start = NaiveTime::parse_from_str(start, "%H:%M")
            .map_err(|_| anyhow::anyhow!("Start: use 24-hour HH:MM."))?;
        let end = NaiveTime::parse_from_str(end, "%H:%M")
            .map_err(|_| anyhow::anyhow!("End: use 24-hour HH:MM."))?;
        let elapsed = elapsed_minutes(start, end);
        if elapsed == 0 {
            bail!(
                "Every session needs different start and end times. Earlier end times mean the next day."
            );
        }
        let minutes = if total.trim().is_empty() {
            elapsed
        } else {
            parse_duration(total.trim())?
        };
        if minutes > elapsed {
            bail!("Worked time must fit between start and end.");
        }
        Ok(Self {
            start,
            end,
            minutes,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub date: NaiveDate,
    pub sessions: Vec<Session>,
    pub work: String,
}

impl Entry {
    pub fn parse(fields: &[String; 5]) -> Result<Self> {
        let date = parse_date(&fields[0])?;
        let session = Session::parse(&fields[1], &fields[2], &fields[3])?;
        Self::new(date, vec![session], fields[4].clone())
    }
    pub fn new(date: NaiveDate, sessions: Vec<Session>, work: String) -> Result<Self> {
        parse_date(&date.to_string())?;
        if sessions.is_empty() {
            bail!("A day must contain at least one complete start/end session.");
        }
        for session in &sessions {
            Session::parse(
                &session.start.format("%H:%M").to_string(),
                &session.end.format("%H:%M").to_string(),
                &duration(session.minutes),
            )?;
        }
        let work = work.trim().to_string();
        if work.is_empty() {
            bail!("Describe the work you did before saving.");
        }
        sessions
            .iter()
            .try_fold(0u32, |sum, s| sum.checked_add(s.minutes))
            .ok_or_else(|| anyhow::anyhow!("Day total is too large."))?;
        Ok(Self {
            date,
            sessions,
            work,
        })
    }
    pub fn minutes(&self) -> u32 {
        self.sessions.iter().map(|s| s.minutes).sum()
    }
    pub fn fields(&self) -> [String; 5] {
        self.session_fields(0)
    }
    pub fn session_fields(&self, index: usize) -> [String; 5] {
        let session = &self.sessions[index];
        [
            self.date.to_string(),
            session.start.format("%H:%M").to_string(),
            session.end.format("%H:%M").to_string(),
            duration(session.minutes),
            self.work.clone(),
        ]
    }
}

pub fn parse_date(text: &str) -> Result<NaiveDate> {
    let date = NaiveDate::parse_from_str(text, "%Y-%m-%d")
        .map_err(|_| anyhow::anyhow!("Date: use YYYY-MM-DD (for example 2026-10-29)."))?;
    if !(1..=9999).contains(&date.year()) {
        bail!("Date year must be between 0001 and 9999.");
    }
    Ok(date)
}

pub fn parse_duration(text: &str) -> Result<u32> {
    let invalid = || anyhow::anyhow!("Time must use HH:MM, for example 01:45.");
    let (hours, minutes) = text.split_once(':').ok_or_else(invalid)?;
    if hours.len() < 2
        || minutes.len() != 2
        || !hours
            .bytes()
            .chain(minutes.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return Err(invalid());
    }
    let hours: u32 = hours.parse().map_err(|_| invalid())?;
    let minutes: u32 = minutes.parse().map_err(|_| invalid())?;
    let total = hours
        .checked_mul(60)
        .and_then(|n| n.checked_add(minutes))
        .ok_or_else(invalid)?;
    if minutes > 59 || total == 0 {
        return Err(invalid());
    }
    Ok(total)
}

pub fn calculated_minutes(start: &str, end: &str) -> Option<u32> {
    let start = NaiveTime::parse_from_str(start, "%H:%M").ok()?;
    let end = NaiveTime::parse_from_str(end, "%H:%M").ok()?;
    let minutes = elapsed_minutes(start, end);
    (minutes > 0).then_some(minutes)
}

pub fn elapsed_minutes(start: NaiveTime, end: NaiveTime) -> u32 {
    let minute = |t: NaiveTime| t.hour() * 60 + t.minute();
    (minute(end) + 1440 - minute(start)) % 1440
}

/// Total worked time for the Monday–Sunday week containing the local date.
pub fn week_minutes(entries: &[Entry], today: NaiveDate) -> u32 {
    entries
        .iter()
        .filter(|entry| entry.date.iso_week() == today.iso_week())
        .map(Entry::minutes)
        .sum()
}

pub fn duration(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fields() -> [String; 5] {
        ["2026-10-29", "09:00", "17:00", "", "Build tracking UI"].map(str::to_string)
    }
    #[test]
    fn calculates_duration_and_allows_breaks() {
        let mut f = fields();
        assert_eq!(Entry::parse(&f).unwrap().minutes(), 480);
        f[3] = "07:30".into();
        assert_eq!(Entry::parse(&f).unwrap().minutes(), 450);
    }
    #[test]
    fn overnight_is_assigned_to_start_date() {
        let mut f = fields();
        f[1] = "22:00".into();
        f[2] = "02:30".into();
        assert_eq!(Entry::parse(&f).unwrap().minutes(), 270);
    }
    #[test]
    fn rejects_bad_input() {
        for (index, value) in [
            (0, "2026-02-30"),
            (1, "25:00"),
            (2, "09:00"),
            (3, "NaN"),
            (3, "inf"),
            (3, "-2"),
            (3, "0"),
            (3, "9"),
            (4, "  "),
        ] {
            let mut f = fields();
            f[index] = value.into();
            assert!(Entry::parse(&f).is_err(), "accepted {index}: {value}");
        }
    }
    #[test]
    fn editing_preserves_minute_precision() {
        for minutes in 1..=480 {
            let mut e = Entry::parse(&fields()).unwrap();
            e.sessions[0].minutes = minutes;
            assert_eq!(Entry::parse(&e.fields()).unwrap(), e);
        }
    }
    #[test]
    fn full_duration_round_trips_for_every_minute() {
        for minutes in 1..1440 {
            let mut f = fields();
            f[1] = "00:00".into();
            f[2] = format!("{:02}:{:02}", minutes / 60, minutes % 60);
            let entry = Entry::parse(&f).unwrap();
            assert_eq!(Entry::parse(&entry.fields()).unwrap(), entry);
        }
    }
    #[test]
    fn duration_uses_exact_minutes_and_rejects_decimals() {
        let mut f = fields();
        f[3] = "07:20".into();
        assert_eq!(Entry::parse(&f).unwrap().minutes(), 440);
        for value in [
            "08:01", "00:00", "24:00", "01:60", "1:45", "7.5", "-1:00", "  :  ",
        ] {
            f[3] = value.into();
            assert!(Entry::parse(&f).is_err(), "accepted {value}");
        }
        assert_eq!(duration(105), "01:45");
        assert_eq!(duration(0), "00:00");
        assert_eq!(duration(7500), "125:00");
        f[0] = "0000-01-01".into();
        assert!(Entry::parse(&f).is_err());
    }
    #[test]
    fn week_total_includes_monday_through_sunday_across_month_boundary() {
        let entries: Vec<_> = [
            "2026-09-27",
            "2026-09-28",
            "2026-09-30",
            "2026-10-04",
            "2026-10-05",
        ]
        .iter()
        .map(|date| {
            let mut f = fields();
            f[0] = (*date).into();
            Entry::parse(&f).unwrap()
        })
        .collect();
        for today in ["2026-09-28", "2026-10-01", "2026-10-04"] {
            assert_eq!(week_minutes(&entries, today.parse().unwrap()), 3 * 480);
        }
        assert_eq!(week_minutes(&[], "2026-10-01".parse().unwrap()), 0);
    }
    #[test]
    fn week_total_uses_iso_week_year_at_new_year() {
        let entries: Vec<_> = [
            "2025-12-28",
            "2025-12-29",
            "2026-01-01",
            "2026-01-04",
            "2026-01-05",
            "2027-01-04",
        ]
        .iter()
        .map(|date| {
            let mut f = fields();
            f[0] = (*date).into();
            Entry::parse(&f).unwrap()
        })
        .collect();
        assert_eq!(
            week_minutes(&entries, "2026-01-01".parse().unwrap()),
            3 * 480
        );
    }
    #[test]
    fn day_total_sums_complete_sessions_and_supports_totals_above_24_hours() {
        let date = "2026-10-29".parse().unwrap();
        let session = Session::parse("22:00", "02:30", "").unwrap();
        let entry = Entry::new(date, vec![session.clone(); 6], "Work".into()).unwrap();
        assert_eq!(entry.minutes(), 1620);
        assert_eq!(duration(entry.minutes()), "27:00");
        assert_eq!(parse_duration("27:00").unwrap(), 1620);
        assert!(Entry::new(date, vec![], "Work".into()).is_err());
    }
    #[test]
    fn every_session_requires_both_start_and_end() {
        for (start, end) in [("", "10:00"), ("09:00", ""), ("09:00", "09:00")] {
            assert!(Session::parse(start, end, "").is_err());
        }
    }
}
