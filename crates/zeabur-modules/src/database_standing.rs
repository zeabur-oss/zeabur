//! How a database's backups stand: how far back its data can be restored, and whether it is still
//! being backed up.
//!
//! Worked out once from what the provider read ([`crate::databases::Backups`]), so every screen
//! gives the same answer. What did not read is never taken for a backup that is not there.

use k8s_openapi::jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_model::{Health, Status};

use crate::backups::{Outcome, Run, Schedule};
use crate::database_backups::Time;
use crate::databases::{ArchiveBreak, Database, Engine, RecoveryWindow};

/// A PostgreSQL backup still running after this long has stalled: CloudNativePG starts no other
/// backup of the cluster until it ends.
const STALLED_AFTER: SignedDuration = SignedDuration::from_hours(1);

/// A scheduled backup may start this long after its time.
const LATE_AFTER: SignedDuration = SignedDuration::from_hours(1);

/// Whether a database, a volume or a project is still being backed up. Only a database is
/// `stalled`, `off` or `notInstalled`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum BackupState {
    /// A schedule backs it up, and the newest finished backup succeeded.
    Ok,
    /// Its log archive or its newest finished backup failed, or its schedule takes no backups.
    Failing,
    /// A backup has run for so long that it keeps the next ones from starting.
    Stalled,
    /// Backups are set up, and none has finished yet.
    Waiting,
    /// Backups are set up, and no active schedule takes them.
    Unscheduled,
    /// Backups are not set up, or are turned off.
    Off,
    /// The component that takes the engine's backups is not installed.
    NotInstalled,
    /// Something that says how it is backed up did not read.
    #[default]
    Unknown,
}

impl BackupState {
    /// How it shows. The database itself works in each of them.
    const fn health(self) -> Health {
        match self {
            Self::Ok => Health::Ok,
            Self::Waiting => Health::Progress,
            Self::Failing | Self::Stalled | Self::Unscheduled | Self::Off | Self::NotInstalled => {
                Health::Warn
            }
            Self::Unknown => Health::Idle,
        }
    }
}

/// How a database's backups stand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseBackupStanding)]
pub struct Standing {
    /// Whether it is still being backed up.
    pub state: BackupState,
    /// How it shows.
    pub health: Health,
    /// The newest time its data can be restored to: the end of its log when any time can, else the
    /// newest backup. Absent when it cannot be restored, or that is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restorable_to: Option<Timestamp>,
    /// Any time up to `restorableTo` can be restored, not only a backup.
    #[serde(default)]
    pub any_time: bool,
    /// The first time available for a restore by time, excluding the gap in the archive. Absent
    /// when `anyTime` holds and the operator does not say which backups the store still has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub any_time_from: Option<Timestamp>,
    /// The event that interrupted the archive and when restores resume.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive_break: Option<ArchiveBreak>,
    /// The last safe time before the break, allowing for the archive lag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_break_to: Option<Timestamp>,
    /// When the next scheduled backup starts, for a schedule that runs daily or weekly.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_at: Option<Timestamp>,
    /// Since when it is not backed up, while `state` is `failing`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failing_since: Option<Timestamp>,
    /// The schedule that has missed every run from `failing_since` on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missed_schedule: Option<String>,
    /// Why, in the provider's words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The names of its backups that have stalled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stalled: Vec<String>,
    /// What did not read, while `state` is `unknown`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<Status>,
}

impl Standing {
    const fn of(state: BackupState) -> Self {
        Self {
            state,
            health: state.health(),
            restorable_to: None,
            any_time: false,
            any_time_from: None,
            archive_break: None,
            before_break_to: None,
            next_at: None,
            failing_since: None,
            missed_schedule: None,
            message: None,
            stalled: Vec::new(),
            errors: Vec::new(),
        }
    }
}

impl Default for Standing {
    fn default() -> Self {
        Self::of(BackupState::Unknown)
    }
}

/// How many backups of a database are kept, as its operator counts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseBackupKeeps)]
pub enum Keeps {
    /// Those of a number of days.
    Days,
    /// A number of backups.
    Count,
    /// Every one: the operator deletes none.
    Everything,
}

/// What Zeabur can do with the backups of an engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseBackupAbilities)]
pub struct Abilities {
    /// A backup can start on request, not only on the schedule.
    pub on_demand: bool,
    /// The log is archived as it is written, not only with each backup, so the newest changes can
    /// be restored too.
    pub any_time: bool,
    /// How old backups go.
    pub keeps: Keeps,
    /// The folder in the bucket can be chosen.
    pub folder: bool,
}

impl Abilities {
    /// What `engine` can do; none for an engine Zeabur does not back up.
    #[must_use]
    pub const fn of(engine: Engine) -> Option<Self> {
        let (on_demand, any_time, keeps, folder) = match engine {
            Engine::Postgresql => (true, true, Keeps::Days, true),
            Engine::Mongodb => (true, false, Keeps::Count, true),
            Engine::Mariadb => (true, false, Keeps::Days, true),
            // MOCO backs up only on its schedule, into a folder it names, and deletes nothing.
            Engine::Mysql => (false, false, Keeps::Everything, false),
            Engine::Dragonfly => return None,
        };
        Some(Self {
            on_demand,
            any_time,
            keeps,
            folder,
        })
    }
}

fn stalled(engine: Engine, runs: &[Run], now: Timestamp) -> Vec<String> {
    if engine != Engine::Postgresql {
        return Vec::new();
    }
    runs.iter()
        .filter(|r| r.error.is_none() && r.outcome == Outcome::Running)
        .filter(|r| {
            r.started_at
                .is_some_and(|t| now.duration_since(t) > STALLED_AFTER)
        })
        .map(|r| r.name.clone())
        .collect()
}

fn lagged(window: &RecoveryWindow, at: Timestamp) -> Option<Timestamp> {
    let lag = SignedDuration::from_secs(i64::try_from(window.lag_seconds).ok()?);
    at.checked_sub(lag).ok()
}

/// The outer limits of the available times, possibly on both sides of a break.
fn any_time(window: &RecoveryWindow, now: Timestamp) -> Option<(Option<Timestamp>, Timestamp)> {
    let mut to = lagged(window, window.stopped_at.unwrap_or(now))?;
    let mut from = window.earliest_at;
    if let Some(gap) = window.archive_break {
        let before = lagged(window, gap.at)?;
        if gap.complete_from.is_none_or(|start| start > to) {
            to = to.min(before);
        } else if from.is_some_and(|from| before < from) {
            from = gap.complete_from;
        }
    }
    from.is_none_or(|from| to >= from).then_some((from, to))
}

/// When backups stopped, for a schedule that took none at the two times after `newest`.
///
/// `next` is the first time it runs after another. One missed time is not enough: the schedule may
/// just have moved to an earlier hour.
pub fn missed(
    newest: Timestamp,
    now: Timestamp,
    next: impl Fn(Timestamp) -> Option<Timestamp>,
) -> Option<Timestamp> {
    let first = next(newest)?;
    let second = next(first)?;
    (now.duration_since(second) > LATE_AFTER).then_some(first)
}

/// A known missed run takes precedence over an uncertain schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Timing<'a> {
    Missed(Timestamp, &'a str),
    Unknown,
    Current,
}

fn timing(schedule: &Schedule, now: Timestamp) -> Timing<'_> {
    let Some(time) = Time::of_cron(&schedule.cron) else {
        return Timing::Unknown;
    };
    let Some(start) = schedule.last_run.or(schedule.created_at) else {
        return Timing::Unknown;
    };
    let Some(since) = missed(start, now, |after| time.next_after(after)) else {
        return Timing::Current;
    };
    // Earlier runs may have been removed or may not name their schedule.
    if schedule.last_run.is_none() {
        return Timing::Unknown;
    }
    Timing::Missed(since, schedule.name.rsplit('/').next().unwrap_or_default())
}

const fn failed(run: &Run) -> bool {
    matches!(run.outcome, Outcome::Failed | Outcome::PartiallyFailed)
}

/// How the backups of `database` stand at `now`. `unread` is why the objects its backups are read
/// from did not read.
#[must_use]
pub fn standing(database: &Database, unread: Option<&Status>, now: Timestamp) -> Standing {
    let backups = &database.backups;
    if unread.is_some_and(Status::is_not_found) {
        return Standing::of(BackupState::NotInstalled);
    }
    let setup: Vec<Status> = database
        .unread()
        .or(unread)
        .into_iter()
        .chain(&backups.errors)
        .cloned()
        .collect();
    if !setup.is_empty() {
        return Standing {
            errors: setup,
            ..Standing::default()
        };
    }
    let errors: Vec<Status> = backups
        .runs
        .iter()
        .filter_map(|r| r.error.clone())
        .chain(backups.schedules.iter().filter_map(|s| s.error.clone()))
        .collect();
    let read = || backups.runs.iter().filter(|r| r.error.is_none());
    let stored = backups
        .store
        .as_ref()
        .is_some_and(|s| s.destination.is_some());
    let newest = read()
        .filter(|r| stored && r.outcome == Outcome::Succeeded && r.restore_from.is_some())
        .find_map(Run::time);
    let recovery_window = backups.recovery_window.as_ref().filter(|_| stored);
    let window = recovery_window.and_then(|w| any_time(w, now));
    let finished = read().find(|r| r.outcome != Outcome::Running);
    let stalled = stalled(database.engine, &backups.runs, now);
    let active: Vec<_> = backups
        .schedules
        .iter()
        .filter(|s| !s.paused && s.error.is_none())
        .collect();
    let timing = active.iter().map(|s| timing(s, now)).min();
    let missed = match timing {
        Some(Timing::Missed(since, name)) => Some((since, name)),
        _ => None,
    };
    let in_use = backups.store.as_ref().is_some_and(|s| s.in_use);
    let archive = backups.archive_failure.as_ref().filter(|_| in_use);
    let broken = finished.filter(|r| failed(r));
    let state = if !errors.is_empty() {
        BackupState::Unknown
    } else if !in_use {
        BackupState::Off
    } else if archive.is_some() {
        BackupState::Failing
    } else if !stalled.is_empty() {
        BackupState::Stalled
    } else if missed.is_some() || broken.is_some() {
        BackupState::Failing
    } else if active.is_empty() {
        BackupState::Unscheduled
    } else {
        match finished.map(|r| r.outcome) {
            None => BackupState::Waiting,
            Some(Outcome::Unknown) => BackupState::Unknown,
            Some(_) if timing == Some(Timing::Unknown) => BackupState::Unknown,
            Some(_) => BackupState::Ok,
        }
    };
    let missed = missed.filter(|_| state == BackupState::Failing && archive.is_none());
    let (failing_since, message) = match (state, archive, missed, broken) {
        (BackupState::Failing, Some(archive), ..) => (archive.since, archive.message.clone()),
        (BackupState::Failing, None, Some((since, _)), _) => (Some(since), None),
        (BackupState::Failing, None, None, Some(run)) => (run.time(), run.message.clone()),
        _ => (None, None),
    };
    Standing {
        restorable_to: window.map(|(_, to)| to).or(newest),
        any_time: window.is_some(),
        any_time_from: window.and_then(|(from, _)| from),
        archive_break: recovery_window.and_then(|w| w.archive_break),
        before_break_to: recovery_window.and_then(|w| lagged(w, w.archive_break?.at)),
        next_at: active
            .iter()
            .filter(|_| in_use)
            .filter_map(|s| Time::of_cron(&s.cron)?.next_after(now))
            .min(),
        failing_since,
        missed_schedule: missed.map(|(_, name)| name.to_owned()),
        message,
        stalled,
        errors,
        ..Standing::of(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backups::Coverage;
    use crate::databases::{ArchiveFailure, Backups, DatabaseProvider, Store};

    fn at(time: &str) -> Timestamp {
        time.parse().unwrap()
    }

    const NOW: &str = "2026-10-26T09:00:00Z";

    fn run(name: &str, outcome: Outcome, started: &str) -> Run {
        Run {
            name: name.to_owned(),
            provider: "p".to_owned(),
            targets: Vec::new(),
            outcome,
            started_at: Some(at(started)),
            finished_at: None,
            message: (outcome == Outcome::Failed).then(|| "403 Forbidden".to_owned()),
            restore_from: (outcome == Outcome::Succeeded).then(|| name.to_owned()),
            location: None,
            location_unknown: false,
            recorded: None,
            object: None,
            error: None,
        }
    }

    /// A database set up to back up every day at 03:00, with `runs`, newest first.
    fn database(kind: (&str, &str), runs: Vec<Run>) -> Database {
        let provider = DatabaseProvider::of(kind.0, kind.1).unwrap();
        let object = serde_json::from_value(serde_json::json!({
            "apiVersion": kind.0, "kind": kind.1, "metadata": {"name": "db"}
        }))
        .unwrap();
        let mut database = Database::unreadable(
            provider,
            "shop",
            &object,
            &crate::NotReadable {
                api_version: kind.0.to_owned(),
                kind: kind.1.to_owned(),
                name: "db".to_owned(),
                error: String::new(),
            },
        );
        database.errors.clear();
        database.backups = Backups {
            store: Some(Store {
                name: "db-backups".to_owned(),
                destination: Some("s3://b/db".to_owned()),
                endpoint: None,
                secret_name: None,
                region: None,
                retention: None,
                in_use: true,
            }),
            schedules: vec![Schedule {
                name: "shop/db".to_owned(),
                cron: "0 3 * * *".to_owned(),
                last_run: runs.iter().filter_map(Run::time).max(),
                ..Schedule::default()
            }],
            runs,
            ..Backups::default()
        };
        database
    }

    const POSTGRES: (&str, &str) = ("postgresql.cnpg.io/v1", "Cluster");
    const MYSQL: (&str, &str) = ("moco.cybozu.com/v1beta2", "MySQLCluster");

    fn of(database: &Database) -> Standing {
        standing(database, None, at(NOW))
    }

    #[test]
    fn a_backed_up_database_restores_to_its_newest_backup_and_says_when_the_next_one_runs() {
        let found = of(&database(
            MYSQL,
            vec![
                run("b", Outcome::Succeeded, "2026-10-26T03:00:00Z"),
                run("a", Outcome::Succeeded, "2026-10-25T03:00:00Z"),
            ],
        ));
        assert_eq!(found.state, BackupState::Ok);
        assert_eq!(found.restorable_to, Some(at("2026-10-26T03:00:00Z")));
        assert_eq!(found.any_time_from, None);
        assert_eq!(found.next_at, Some(at("2026-10-27T03:00:00Z")));
    }

    #[test]
    fn a_failed_backup_leaves_the_one_before_it_to_restore() {
        let found = of(&database(
            MYSQL,
            vec![
                run("b", Outcome::Failed, "2026-10-26T03:00:00Z"),
                run("a", Outcome::Succeeded, "2026-10-25T03:00:00Z"),
            ],
        ));
        assert_eq!(found.state, BackupState::Failing);
        assert_eq!(found.failing_since, Some(at("2026-10-26T03:00:00Z")));
        assert_eq!(found.message.as_deref(), Some("403 Forbidden"));
        assert_eq!(found.restorable_to, Some(at("2026-10-25T03:00:00Z")));
    }

    #[test]
    fn a_schedule_that_misses_two_times_fails_and_one_is_not_enough() {
        let at_its_last = |started| {
            of(&database(
                MYSQL,
                vec![run("a", Outcome::Succeeded, started)],
            ))
        };
        assert_eq!(at_its_last("2026-10-25T03:00:00Z").state, BackupState::Ok);
        let stopped = at_its_last("2026-10-24T03:00:00Z");
        assert_eq!(stopped.state, BackupState::Failing);
        assert_eq!(stopped.failing_since, Some(at("2026-10-25T03:00:00Z")));
        assert_eq!(stopped.restorable_to, Some(at("2026-10-24T03:00:00Z")));
    }

    #[test]
    fn only_the_daily_schedule_is_late_when_both_last_ran_on_friday() {
        let mut db = database(
            POSTGRES,
            vec![run("a", Outcome::Succeeded, "2026-10-23T03:00:00Z")],
        );
        db.backups.schedules.push(Schedule {
            name: "shop/weekly".to_owned(),
            cron: "0 4 * * 0".to_owned(),
            ..db.backups.schedules[0].clone()
        });
        let found = of(&db);
        assert_eq!(found.state, BackupState::Failing);
        assert_eq!(found.failing_since, Some(at("2026-10-24T03:00:00Z")));
    }

    #[test]
    fn an_archived_log_restores_to_now_and_to_the_failure_once_archiving_fails() {
        let mut db = database(
            POSTGRES,
            vec![run("a", Outcome::Succeeded, "2026-10-25T03:00:00Z")],
        );
        db.backups.recovery_window = Some(RecoveryWindow {
            earliest_at: Some(at("2026-10-20T03:05:00Z")),
            lag_seconds: 300,
            stopped_at: None,
            archive_break: None,
        });
        let working = of(&db);
        assert_eq!(working.any_time_from, Some(at("2026-10-20T03:05:00Z")));
        assert_eq!(working.restorable_to, Some(at("2026-10-26T08:55:00Z")));

        let since = at("2026-10-26T01:58:00Z");
        db.backups.recovery_window.as_mut().unwrap().stopped_at = Some(since);
        db.backups.archive_failure = Some(ArchiveFailure {
            message: Some("exit status 4".to_owned()),
            destination: None,
            since: Some(since),
        });
        let failing = of(&db);
        assert_eq!(failing.state, BackupState::Failing);
        assert_eq!(failing.restorable_to, Some(at("2026-10-26T01:53:00Z")));
        assert_eq!(failing.failing_since, Some(since));

        // A later backup does not make the time between the log's end and it restorable.
        db.backups
            .runs
            .insert(0, run("b", Outcome::Succeeded, "2026-10-26T03:00:00Z"));
        assert_eq!(of(&db).restorable_to, Some(at("2026-10-26T01:53:00Z")));
    }

    #[test]
    fn a_postgresql_backup_past_an_hour_has_stalled() {
        let running = |started| run("b", Outcome::Running, started);
        let postgres = |started| of(&database(POSTGRES, vec![running(started)]));
        assert_eq!(postgres("2026-10-26T07:59:00Z").stalled, ["b"]);
        assert_eq!(postgres("2026-10-26T07:59:00Z").state, BackupState::Stalled);
        assert_eq!(postgres("2026-10-26T08:01:00Z").state, BackupState::Waiting);
        // The runs a schedule misses behind it have the same cause.
        assert_eq!(postgres("2026-10-20T03:00:00Z").state, BackupState::Stalled);
        let mysql = of(&database(MYSQL, vec![running("2026-10-26T01:00:00Z")]));
        assert_eq!(mysql.state, BackupState::Waiting);
    }

    #[test]
    fn backups_that_did_not_read_are_unknown_and_not_missing() {
        let refused: Status = serde_json::from_value(serde_json::json!({
            "reason": "Forbidden", "code": 403, "message": "jobs is forbidden"
        }))
        .unwrap();
        let db = database(MYSQL, Vec::new());
        let found = standing(&db, Some(&refused), at(NOW));
        assert_eq!(found.state, BackupState::Unknown);
        assert_eq!(found.errors, std::slice::from_ref(&refused));

        let mut odd = run("odd", Outcome::Unknown, "2026-10-26T03:00:00Z");
        odd.error = Some(refused);
        let db = database(
            MYSQL,
            vec![odd, run("a", Outcome::Succeeded, "2026-10-25T03:00:00Z")],
        );
        let found = of(&db);
        assert_eq!(found.state, BackupState::Unknown);
        assert_eq!(found.restorable_to, Some(at("2026-10-25T03:00:00Z")));
    }

    #[test]
    fn turned_off_backups_still_restore_and_ones_without_a_store_do_not() {
        let mut db = database(
            MYSQL,
            vec![run("a", Outcome::Succeeded, "2026-10-25T03:00:00Z")],
        );
        db.backups.store.as_mut().unwrap().in_use = false;
        let off = of(&db);
        assert_eq!(off.state, BackupState::Off);
        assert_eq!(off.restorable_to, Some(at("2026-10-25T03:00:00Z")));
        assert_eq!(off.next_at, None);

        db.backups.store = None;
        assert_eq!(of(&db).restorable_to, None);
    }

    #[test]
    fn paused_schedules_back_nothing_up() {
        let mut db = database(
            MYSQL,
            vec![run("a", Outcome::Succeeded, "2026-10-25T03:00:00Z")],
        );
        db.backups.schedules[0].paused = true;
        assert_eq!(of(&db).state, BackupState::Unscheduled);
        assert_eq!(of(&db).next_at, None);
    }

    #[test]
    fn a_good_backup_older_than_the_points_listed_still_counts_in_the_row() {
        let failed = (2..=26).rev().map(|day| {
            run(
                "no",
                Outcome::Failed,
                &format!("2026-10-{day:02}T03:00:00Z"),
            )
        });
        let mut db = database(MYSQL, failed.collect());
        let row = |mut db: Database| {
            db.backups.standing = of(&db);
            Coverage::from(db)
        };
        assert!(!row(db.clone()).backed_up);
        db.backups
            .runs
            .push(run("ok", Outcome::Succeeded, "2026-10-01T03:00:00Z"));
        let found = row(db);
        assert!(found.backed_up);
        assert_eq!(found.state, BackupState::Failing);
        assert!(found.points.iter().all(|r| r.name == "no"));
        assert_eq!(
            found.standing.unwrap().restorable_to,
            Some(at("2026-10-01T03:00:00Z"))
        );
    }
}
