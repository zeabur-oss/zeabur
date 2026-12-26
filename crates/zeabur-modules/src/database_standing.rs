//! How a database's backups stand: how far back its data can be restored, and whether it is still
//! being backed up.
//!
//! Worked out once from what the provider read ([`crate::databases::Backups`]), so every screen
//! gives the same answer. What did not read is never taken for a backup that is not there.

use k8s_openapi::jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_model::Status;

use crate::backups::{Outcome, Run};
use crate::database_backups::Time;
use crate::databases::{Database, Engine, RecoveryWindow};

/// A PostgreSQL backup still running after this long has stalled: CloudNativePG starts no other
/// backup of the cluster until it ends.
const STALLED_AFTER: SignedDuration = SignedDuration::from_hours(1);

/// A scheduled backup may start this long after its time.
const LATE_AFTER: SignedDuration = SignedDuration::from_hours(1);

/// Whether a database is still being backed up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseBackupState)]
pub enum BackupState {
    /// A schedule backs it up, and the newest finished backup succeeded.
    Ok,
    /// Its log archive or its newest finished backup failed, or one of its schedules takes no
    /// backups.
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

/// How a database's backups stand.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DatabaseBackupStanding)]
pub struct Standing {
    /// Whether it is still being backed up.
    pub state: BackupState,
    /// The newest time its data can be restored to: the end of its log when any time can, else the
    /// newest backup. Absent when it cannot be restored, or that is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restorable_to: Option<Timestamp>,
    /// Any time from this one to `restorable_to` can be restored; absent when only the times of
    /// backups can.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub any_time_from: Option<Timestamp>,
    /// Nothing records where the backups that these times need are. A restore finds them only when
    /// the database still keeps its backups there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub any_time_location_unknown: bool,
    /// When the next scheduled backup starts, for a schedule that runs daily or weekly.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_at: Option<Timestamp>,
    /// Since when it is not backed up, while `state` is `failing`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failing_since: Option<Timestamp>,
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
    /// The log is archived too, so a time between two backups can be restored.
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

/// The first and last times `window` can restore at `now`. Once archiving fails, the last one stays
/// where it was then.
fn any_time(window: &RecoveryWindow, now: Timestamp) -> Option<(Timestamp, Timestamp)> {
    let lag = SignedDuration::from_secs(i64::try_from(window.lag_seconds).ok()?);
    let to = window.stopped_at.unwrap_or(now).checked_sub(lag).ok()?;
    (to > window.earliest_at).then_some((window.earliest_at, to))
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

/// When the first of the schedules in `times` stopped, from the newest of `runs`.
///
/// A run does not say which schedule took it. After the newest one, a schedule that missed two of
/// its times has stopped, whatever the others do.
fn any_missed(runs: &[Run], times: &[Time], now: Timestamp) -> Option<Timestamp> {
    let newest = runs
        .iter()
        .filter(|r| r.error.is_none())
        .filter_map(Run::time)
        .max()?;
    times
        .iter()
        .filter_map(|time| missed(newest, now, |after| time.next_after(after)))
        .min()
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
        return Standing {
            state: BackupState::NotInstalled,
            ..Standing::default()
        };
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
    let window = backups
        .recovery_window
        .as_ref()
        .filter(|_| stored)
        .and_then(|w| any_time(w, now));
    let any_time_location_unknown = window.is_some()
        && backups
            .recovery_window
            .as_ref()
            .is_some_and(|w| w.location_unknown);
    let finished = read().find(|r| r.outcome != Outcome::Running);
    let stalled = stalled(database.engine, &backups.runs, now);
    let active: Vec<_> = backups
        .schedules
        .iter()
        .filter(|s| !s.paused && s.error.is_none())
        .collect();
    let times: Vec<Time> = active
        .iter()
        .filter_map(|s| Time::of_cron(&s.cron))
        .collect();
    let missed = any_missed(&backups.runs, &times, now);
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
    } else if broken.is_some() {
        BackupState::Failing
    } else if active.is_empty() {
        BackupState::Unscheduled
    } else if missed.is_some() {
        BackupState::Failing
    } else {
        match finished.map(|r| r.outcome) {
            None => BackupState::Waiting,
            Some(Outcome::Unknown) => BackupState::Unknown,
            Some(_) => BackupState::Ok,
        }
    };
    let (failing_since, message) = match (state, archive, broken) {
        (BackupState::Failing, Some(archive), _) => (archive.since, archive.message.clone()),
        (BackupState::Failing, None, Some(run)) => (run.time(), run.message.clone()),
        (BackupState::Failing, None, None) => (missed, None),
        _ => (None, None),
    };
    Standing {
        state,
        restorable_to: window.map(|(_, to)| to).or(newest),
        any_time_from: window.map(|(from, _)| from),
        any_time_location_unknown,
        next_at: active
            .iter()
            .filter(|_| in_use)
            .filter_map(|s| Time::of_cron(&s.cron)?.next_after(now))
            .min(),
        failing_since,
        message,
        stalled,
        errors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backups::Schedule;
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
    fn a_daily_schedule_that_stopped_fails_while_a_weekly_one_still_runs() {
        // 2026-10-26 is a Monday; the weekly one runs on Fridays.
        let mut db = database(
            MYSQL,
            vec![run("weekly", Outcome::Succeeded, "2026-10-23T04:00:00Z")],
        );
        let daily = db.backups.schedules[0].clone();
        db.backups.schedules.push(Schedule {
            cron: "0 4 * * 5".to_owned(),
            ..daily
        });
        let found = of(&db);
        assert_eq!(found.state, BackupState::Failing);
        assert_eq!(found.failing_since, Some(at("2026-10-24T03:00:00Z")));

        // A daily backup has run since.
        db.backups
            .runs
            .insert(0, run("daily", Outcome::Succeeded, "2026-10-26T03:00:00Z"));
        assert_eq!(of(&db).state, BackupState::Ok);
    }

    #[test]
    fn an_archived_log_restores_to_now_and_to_the_failure_once_archiving_fails() {
        let mut db = database(
            POSTGRES,
            vec![run("a", Outcome::Succeeded, "2026-10-25T03:00:00Z")],
        );
        db.backups.recovery_window = Some(RecoveryWindow {
            earliest_at: at("2026-10-20T03:05:00Z"),
            lag_seconds: 300,
            stopped_at: None,
            location_unknown: false,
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
}
