//! What backing a database up to an S3 bucket needs of every engine.
//!
//! The names Zeabur gives the objects, the time as cron, the keys Secret's keys, and the form as
//! the backups are now. Each engine's objects are in its own module's `writes`.

use std::collections::BTreeMap;

use k8s_openapi::api::core::v1::Secret;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use k8s_openapi::jiff::Timestamp;
use kube::Resource;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_model::kernel::s3::is_bucket_name;
use zeabur_plan::{Change, CopyS3KeysChange, DataEdit, DataKind};

use crate::backups::Schedule;
use crate::changes::{Changes, NoChange, created, write_object};
use crate::databases::{Database, Engine, labelled};
use crate::{Read, percona_mongodb};

/// The most days of backups a database keeps.
pub const MAX_KEEP_DAYS: u32 = 365;

/// The days of backups a database keeps when its backups do not say.
pub const DEFAULT_KEEP_DAYS: u32 = 7;

/// The change that makes one backup of a database, with this name.
pub type BackUpNow = fn(&Database, &str) -> Result<Change, NoChange>;

/// The changes to the backups of an operator's databases.
#[derive(Debug, Clone, Copy)]
pub struct BackupChanges {
    /// Backs a database up to a target, from where it backs up to now when Zeabur set that up.
    pub set_up: fn(&Database, &Target, Option<&Target>, KeysSecret) -> Changes,
    /// Turns its backups off; the keys Secret and the backups stay.
    pub stop: fn(&Database) -> Changes,
    /// Makes one backup of this name now; none for an operator that backs up only on a schedule.
    pub now: Option<BackUpNow>,
    /// The kind of a backup's record, where deleting one frees the operator for the next backup.
    pub record: Option<Read>,
}

/// The names Zeabur gives what backs a database up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Names {
    /// The keys Secret.
    pub secret: String,
    /// Where the backups go: an `ObjectStore` or a `BackupPolicy`.
    pub store: String,
    /// The schedule.
    pub schedule: String,
    /// MOCO's backup Jobs' ServiceAccount.
    pub account: String,
}

impl Names {
    /// The initial MariaDB schedule or one named for a later place.
    #[must_use]
    pub fn mariadb_schedule(&self, name: &str) -> bool {
        name == self.schedule
            || self
                .schedule
                .strip_suffix("scheduled")
                .and_then(|prefix| name.strip_prefix(prefix))
                .is_some_and(|suffix| {
                    suffix.len() == 8
                        && suffix
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                })
    }

    /// The names for the database `name`.
    #[must_use]
    pub fn of(name: &str) -> Self {
        Self {
            secret: format!("{name}-backups-s3"),
            store: format!("{name}-backups"),
            schedule: format!("{name}-scheduled"),
            account: format!("{name}-backup"),
        }
    }
}

/// The minutes of a day, and of a week.
const DAY: u32 = 24 * 60;
const WEEK: u32 = 7 * DAY;

/// When a backup runs, in UTC: daily, or weekly on `day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = BackupTime)]
pub struct Time {
    /// Weekly on `day`; daily when false.
    pub weekly: bool,
    /// The day of a weekly backup, Sunday 0.
    #[schema(maximum = 6)]
    pub day: u32,
    /// Minutes past midnight.
    #[schema(maximum = 1439)]
    pub minute: u32,
}

/// 03:00 every day.
pub const DEFAULT_TIME: Time = Time {
    weekly: false,
    day: 0,
    minute: 3 * 60,
};

impl Time {
    /// The time as five cron fields, or six with a first field of seconds.
    #[must_use]
    pub fn cron(self, seconds: bool) -> String {
        let day = if self.weekly {
            self.day.to_string()
        } else {
            "*".to_owned()
        };
        let fields = format!("{} {} * * {day}", self.minute % 60, self.minute / 60);
        if seconds {
            format!("0 {fields}")
        } else {
            fields
        }
    }

    /// The time `minutes` later, onto the next day after midnight.
    #[must_use]
    pub const fn later(self, minutes: u32) -> Self {
        let at = (self.day * DAY + self.minute + minutes) % WEEK;
        Self {
            weekly: self.weekly,
            day: at / DAY,
            minute: at % DAY,
        }
    }

    /// The first time it runs after `now`.
    #[must_use]
    pub fn next_after(self, now: Timestamp) -> Option<Timestamp> {
        const SECONDS: i64 = 24 * 60 * 60;
        let today = now.as_second().div_euclid(SECONDS);
        (today..=today + 7)
            // 1970-01-01 was a Thursday.
            .filter(|day| !self.weekly || (day + 4).rem_euclid(7) == i64::from(self.day))
            .map(|day| day * SECONDS + i64::from(self.minute) * 60)
            .find(|second| *second > now.as_second())
            .and_then(|second| Timestamp::from_second(second).ok())
    }

    /// The time of a cron expression of the shape [`Time::cron`] writes; none for another shape.
    #[must_use]
    pub fn of_cron(cron: &str) -> Option<Self> {
        let mut fields: Vec<&str> = cron.split_whitespace().collect();
        if fields.len() == 6 && fields.first() == Some(&"0") {
            fields.remove(0);
        }
        let [minute, hour, "*", "*", day] = fields.as_slice() else {
            return None;
        };
        let minute = field(minute, 59)?;
        let hour = field(hour, 23)?;
        let weekly = *day != "*";
        let day = if weekly { field(day, 7)? } else { 0 };
        Some(Self {
            weekly,
            day: day % 7,
            minute: hour * 60 + minute,
        })
    }
}

/// One or two digits no greater than `max`.
fn field(text: &str, max: u32) -> Option<u32> {
    digits(text)
        .filter(|_| text.len() <= 2)
        .filter(|n| *n <= max)
}

fn digits(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Where and when a database's backups go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The bucket's endpoint.
    pub endpoint: String,
    /// The bucket.
    pub bucket: String,
    /// The folder in the bucket; the database's name when empty.
    pub path: String,
    /// The region; empty for the default.
    pub region: String,
    /// The access key ID; empty keeps the keys Secret's.
    pub access_key: String,
    /// The secret access key; empty keeps the keys Secret's.
    pub secret_key: String,
    /// The S3 destination whose keys the Secret gets instead.
    pub destination: Option<String>,
    /// When backups run.
    pub time: Time,
    /// How many days of backups stay.
    pub keep_days: u32,
}

impl Target {
    /// The folder of the backups of the database `name`.
    #[must_use]
    pub fn folder(&self, name: &str) -> String {
        let folder = self.path.trim().trim_matches('/');
        if folder.is_empty() {
            name.to_owned()
        } else {
            folder.to_owned()
        }
    }

    /// The keys Secret exists and the target names no other keys, so the Secret stays.
    #[must_use]
    pub fn keeps_keys(&self, keys_exist: bool) -> bool {
        keys_exist
            && self.destination.is_none()
            && self.access_key.trim().is_empty()
            && self.secret_key.trim().is_empty()
    }

    /// The target names typed keys and one of them is empty.
    #[must_use]
    pub fn needs_keys(&self) -> bool {
        self.destination.is_none()
            && (self.access_key.trim().is_empty() || self.secret_key.trim().is_empty())
    }
}

/// Where and when a database's backups go now, as the form shows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = CurrentDatabaseBackups)]
pub struct Current {
    /// The bucket's endpoint; empty for AWS S3.
    pub endpoint: String,
    /// The bucket.
    pub bucket: String,
    /// The folder in the bucket; empty when the operator names it.
    pub path: String,
    /// The region; empty when only the keys Secret holds it.
    pub region: String,
    /// When backups run; 03:00 every day when they have no schedule, or one that is neither daily
    /// nor weekly.
    pub time: Time,
    /// How many days of backups stay.
    pub keep_days: u32,
}

impl Current {
    /// The backups of `database`; none when it has nowhere to back up to.
    #[must_use]
    pub fn of(database: &Database) -> Option<Self> {
        database.backups.store.as_ref()?;
        let target = current_target(database);
        Some(Self {
            endpoint: target.endpoint,
            bucket: target.bucket,
            path: target.path,
            region: target.region,
            time: target.time,
            keep_days: target.keep_days,
        })
    }
}

/// The bucket and folder of `s3://bucket/folder`.
#[must_use]
pub fn split_destination(destination: Option<&str>) -> (String, String) {
    let path = destination.unwrap_or_default();
    let path = path.strip_prefix("s3://").unwrap_or(path);
    match path.split_once('/') {
        Some((bucket, folder)) => (bucket.to_owned(), folder.to_owned()),
        None => (path.to_owned(), String::new()),
    }
}

/// Whole days in a duration such as `7d` or `168h`.
#[must_use]
pub fn days_of(duration: &str) -> Option<u32> {
    if let Some(days) = duration.strip_suffix('d').and_then(digits) {
        return Some(days);
    }
    duration
        .strip_suffix('h')
        .and_then(digits)
        .filter(|hours| hours % 24 == 0)
        .map(|hours| hours / 24)
}

/// The days MongoDB's `runs` backups cover. The most days, weekly, round up to one more week,
/// which reads back as those days.
const fn mongo_days(runs: u32, weekly: bool) -> u32 {
    if !weekly {
        return runs;
    }
    let days = runs.saturating_mul(7);
    if days.saturating_sub(7) < MAX_KEEP_DAYS && days > MAX_KEEP_DAYS {
        MAX_KEEP_DAYS
    } else {
        days
    }
}

/// The name of the object Zeabur keeps the destination in, as [`crate::databases::Store::name`]
/// says it; none for an engine Zeabur does not back up.
#[must_use]
pub fn store_name(database: &Database) -> Option<String> {
    let names = Names::of(&database.name);
    match database.engine {
        Engine::Postgresql | Engine::Mysql => Some(names.store),
        Engine::Mongodb => Some("backups".to_owned()),
        Engine::Mariadb => database
            .backups
            .store
            .as_ref()
            .filter(|s| names.mariadb_schedule(&s.name))
            .map(|s| s.name.clone()),
        Engine::Dragonfly => None,
    }
}

/// The schedule Zeabur set up, by its name after the namespace.
#[must_use]
pub fn own_schedule(database: &Database) -> Option<&Schedule> {
    let names = Names::of(&database.name);
    let name = match database.engine {
        Engine::Postgresql => names.schedule,
        Engine::Mariadb => store_name(database)?,
        Engine::Mongodb => format!("{}/scheduled", database.name),
        Engine::Mysql => names.store,
        Engine::Dragonfly => return None,
    };
    let suffix = format!("/{name}");
    database
        .backups
        .schedules
        .iter()
        .find(|s| s.name.ends_with(&suffix))
}

/// Whether the schedule Zeabur set up is paused.
pub(crate) fn paused(database: &Database) -> bool {
    own_schedule(database).is_some_and(|s| s.paused)
}

/// The database's backups are the ones Zeabur set up, so the form can change them.
#[must_use]
pub fn own_backups(database: &Database) -> bool {
    database.backups.store.as_ref().is_some_and(|store| {
        Some(&store.name) == store_name(database).as_ref()
            && store.secret_name.as_deref() == Some(Names::of(&database.name).secret.as_str())
    })
}

/// The form as the database's backups are, with no keys.
#[must_use]
pub fn current_target(database: &Database) -> Target {
    let store = database.backups.store.as_ref();
    let (bucket, folder) = split_destination(store.and_then(|s| s.destination.as_deref()));
    let task = if database.engine == Engine::Mongodb {
        percona_mongodb::writes::scheduled_task(&database.object)
    } else {
        None
    };
    let cron = task
        .as_ref()
        .and_then(|t| t.schedule.clone())
        .or_else(|| own_schedule(database).map(|s| s.cron.clone()))
        .unwrap_or_default();
    let time = Time::of_cron(&cron).unwrap_or(DEFAULT_TIME);
    let days = task.as_ref().map_or_else(
        || store.and_then(|s| s.retention.as_deref()).and_then(days_of),
        |task| task.count.map(|runs| mongo_days(runs, time.weekly)),
    );
    Target {
        endpoint: store.and_then(|s| s.endpoint.clone()).unwrap_or_default(),
        bucket,
        path: if database.engine == Engine::Mysql {
            String::new()
        } else {
            folder
        },
        region: store.and_then(|s| s.region.clone()).unwrap_or_default(),
        access_key: String::new(),
        secret_key: String::new(),
        destination: None,
        time,
        keep_days: days.filter(|d| *d != 0).unwrap_or(DEFAULT_KEEP_DAYS),
    }
}

/// The keys of a database's keys Secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecretKeys {
    /// The access key ID's.
    pub access_key_id: &'static str,
    /// The secret access key's.
    pub secret_access_key: &'static str,
    /// The region's, where the Secret holds it.
    pub region: Option<&'static str>,
}

const AWS_ACCESS_KEY_ID: &str = "AWS_ACCESS_KEY_ID";
const AWS_SECRET_ACCESS_KEY: &str = "AWS_SECRET_ACCESS_KEY";

/// The keys Secret's keys of `engine`; none for an engine Zeabur does not back up.
#[must_use]
pub const fn secret_keys(engine: Engine) -> Option<SecretKeys> {
    match engine {
        Engine::Postgresql => Some(SecretKeys {
            access_key_id: "ACCESS_KEY_ID",
            secret_access_key: "ACCESS_SECRET_KEY",
            region: Some("REGION"),
        }),
        Engine::Mongodb => Some(SecretKeys {
            access_key_id: AWS_ACCESS_KEY_ID,
            secret_access_key: AWS_SECRET_ACCESS_KEY,
            region: None,
        }),
        Engine::Mysql | Engine::Mariadb => Some(SecretKeys {
            access_key_id: AWS_ACCESS_KEY_ID,
            secret_access_key: AWS_SECRET_ACCESS_KEY,
            region: Some("AWS_REGION"),
        }),
        Engine::Dragonfly => None,
    }
}

/// Engines whose region only the keys Secret holds.
const fn region_in_secret(engine: Engine) -> bool {
    matches!(engine, Engine::Postgresql | Engine::Mysql)
}

/// What the person may know of the keys Secret.
#[derive(Debug, Clone, Copy)]
pub struct KeysSecret {
    /// The Secret exists.
    pub exist: bool,
    /// It holds the region; Secrets made before regions were saved do not.
    pub region_saved: bool,
}

/// An `http` or `https` URL with a host.
#[must_use]
pub fn is_endpoint(endpoint: &str) -> bool {
    endpoint
        .strip_prefix("https://")
        .or_else(|| endpoint.strip_prefix("http://"))
        .and_then(|rest| rest.chars().next())
        .is_some_and(|c| c != '/' && !c.is_whitespace())
}

/// Refuses a target the operators cannot use; empty keys need a keys Secret to keep.
///
/// # Errors
///
/// The sentence that says what the target gets wrong.
pub fn check_target(target: &Target, keys: KeysSecret) -> Result<(), String> {
    if !is_endpoint(target.endpoint.trim()) {
        return Err(format!(
            "{:?} is not an http or https URL.",
            target.endpoint.trim()
        ));
    }
    if !is_bucket_name(target.bucket.trim()) {
        return Err(format!(
            "{:?} is not a bucket name: 3 to 63 lower-case letters, digits, dots and hyphens.",
            target.bucket.trim()
        ));
    }
    if target.needs_keys() && !target.keeps_keys(keys.exist) {
        return Err("The backups need both keys of the bucket.".to_owned());
    }
    if target.time.day > 6 || target.time.minute >= 24 * 60 {
        return Err("The time is a day from 0 to 6 and a minute before midnight.".to_owned());
    }
    if !(1..=MAX_KEEP_DAYS).contains(&target.keep_days) {
        return Err(format!("Keep 1 to {MAX_KEEP_DAYS} days of backups."));
    }
    Ok(())
}

/// The region the keys Secret gets, unless a kept Secret keeps its own.
pub(crate) fn region_entry(
    database: &Database,
    target: &Target,
    keys: KeysSecret,
) -> Option<(String, String)> {
    let key = secret_keys(database.engine)?.region?;
    let region = target.region.trim();
    if keys.exist && region_in_secret(database.engine) && region.is_empty() {
        return None;
    }
    let region = if region.is_empty() {
        "us-east-1"
    } else {
        region
    };
    Some((key.to_owned(), region.to_owned()))
}

/// The keys Secret's changes: none when it stays, else typed keys, or the keys of a destination.
/// Where the Secret holds the region, an empty region keeps the one it has.
pub(crate) fn key_changes(database: &Database, target: &Target, keys: KeysSecret) -> Changes {
    let Some(names) = secret_keys(database.engine) else {
        return Ok(Vec::new());
    };
    let name = Names::of(&database.name).secret;
    let region = region_entry(database, target, keys);
    let typed = [
        (names.access_key_id, &target.access_key),
        (names.secret_access_key, &target.secret_key),
    ]
    .map(|(key, value)| (key.to_owned(), value.trim().to_owned()))
    .into_iter()
    .filter(|_| target.destination.is_none() && !target.keeps_keys(keys.exist));
    if keys.exist && target.destination.is_none() {
        let changes: Vec<DataEdit> = typed
            .chain(region.filter(|_| region_in_secret(database.engine)))
            .map(|(key, value)| DataEdit {
                op: "set".to_owned(),
                key,
                value: Some(value),
            })
            .collect();
        if changes.is_empty() {
            return Ok(Vec::new());
        }
        return Ok(vec![Change::Data {
            resource_version: None,
            kind: DataKind::Secret,
            name,
            changes,
        }]);
    }
    let secret = labelled(
        Secret {
            metadata: ObjectMeta {
                name: Some(name),
                ..ObjectMeta::default()
            },
            type_: Some("Opaque".to_owned()),
            string_data: Some(typed.chain(region).collect()),
            ..Secret::default()
        },
        &database.name,
    );
    Ok(vec![match &target.destination {
        None => created(&secret, "Secret")?,
        Some(destination) => Change::CopyS3Keys(CopyS3KeysChange {
            destination: destination.clone(),
            object: serde_json::to_value(&secret).map_err(NoChange::unwritten("Secret"))?,
            access_key_id: names.access_key_id.to_owned(),
            secret_access_key: names.secret_access_key.to_owned(),
            generate: BTreeMap::new(),
        }),
    }])
}

/// `after` created with the database's label, or, when the object exists as the form last wrote
/// it, `before`, edited where the form changes it.
pub(crate) fn write<K>(
    database: &Database,
    after: K,
    before: Option<&K>,
) -> Result<Option<Change>, NoChange>
where
    K: Resource<DynamicType = ()> + Serialize,
{
    if before.is_none() {
        return write_object(&labelled(after, &database.name), None);
    }
    write_object(&after, before)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_endpoint_is_http_or_https_with_a_host() {
        assert!(is_endpoint("https://s3.example.com"));
        assert!(is_endpoint("http://10.0.0.1:9000/"));
        assert!(!is_endpoint("s3.example.com"));
        assert!(!is_endpoint("https:///bucket"));
        assert!(!is_endpoint("https://"));
    }

    #[test]
    fn a_time_is_cron_and_reads_back() {
        assert_eq!(DEFAULT_TIME.cron(true), "0 0 3 * * *");
        let weekly = Time {
            weekly: true,
            ..DEFAULT_TIME
        };
        assert_eq!(weekly.cron(false), "0 3 * * 0");
        assert_eq!(Time::of_cron("0 0 3 * * 0"), Some(weekly));
        assert_eq!(Time::of_cron("0 3 * * 7"), Some(weekly));
        assert_eq!(Time::of_cron("*/30 * * * *"), None);
        assert_eq!(Time::of_cron("0 0 0 * * *").map(|t| t.minute), Some(0));
        assert_eq!(Time::of_cron("0 0 * * * *"), None);
    }

    #[test]
    fn the_next_run_is_the_first_one_after_now() {
        let next = |time: Time, now: &str| {
            time.next_after(now.parse().unwrap())
                .map(|t| t.to_string())
                .unwrap()
        };
        assert_eq!(
            next(DEFAULT_TIME, "2026-10-26T02:59:59Z"),
            "2026-10-26T03:00:00Z"
        );
        assert_eq!(
            next(DEFAULT_TIME, "2026-10-26T03:00:00Z"),
            "2026-10-27T03:00:00Z"
        );
        // A Monday; the next Sunday, and a Monday whose hour has passed.
        let weekly = |day| Time {
            weekly: true,
            day,
            ..DEFAULT_TIME
        };
        assert_eq!(
            next(weekly(0), "2026-10-26T09:00:00Z"),
            "2026-11-01T03:00:00Z"
        );
        assert_eq!(
            next(weekly(1), "2026-10-26T09:00:00Z"),
            "2026-11-02T03:00:00Z"
        );
    }

    #[test]
    fn days_read_from_days_or_whole_days_of_hours() {
        assert_eq!(days_of("7d"), Some(7));
        assert_eq!(days_of("72h"), Some(3));
        assert_eq!(days_of("5h"), None);
        assert_eq!(days_of("2"), None);
    }

    #[test]
    fn weekly_runs_kept_a_year_read_as_a_year() {
        assert_eq!(mongo_days(53, true), MAX_KEEP_DAYS);
        assert_eq!(mongo_days(5, true), 35);
        assert_eq!(mongo_days(90, false), 90);
    }

    #[test]
    fn a_destination_splits_at_its_first_slash() {
        assert_eq!(
            split_destination(Some("s3://backups/moco/shop/db")),
            ("backups".to_owned(), "moco/shop/db".to_owned())
        );
        assert_eq!(split_destination(None), (String::new(), String::new()));
    }
}
