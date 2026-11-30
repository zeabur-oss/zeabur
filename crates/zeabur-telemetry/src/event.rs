//! The events and their properties.

use serde::ser::SerializeMap as _;
use serde::{Serialize, Serializer};

/// The random identifier of one installation. It comes from nothing about the machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallationId(String);

impl InstallationId {
    /// A version 4 UUID made from 16 random bytes (RFC 9562 §5.4), which should come from a CSPRNG.
    #[must_use]
    pub fn from_random(bytes: [u8; 16]) -> Self {
        Self(uuid_v4(bytes))
    }

    /// Reads a UUID in the hex-and-dash form of RFC 9562 §4, in any case.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let groups: Vec<&str> = text.split('-').collect();
        let sizes = [8, 4, 4, 4, 12];
        let canonical = groups.len() == sizes.len()
            && groups.iter().zip(sizes).all(|(group, size)| {
                group.len() == size && group.bytes().all(|b| b.is_ascii_hexdigit())
            });
        canonical.then(|| Self(text.to_ascii_lowercase()))
    }

    /// The identifier as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A version 4 UUID made from 16 random bytes: version 4 in the high bits of octet 6 and
/// variant `10` in octet 8, as RFC 9562 §5.4 (<https://www.rfc-editor.org/rfc/rfc9562#section-5.4>)
/// lays out. The bytes should come from a CSPRNG (§6.9).
fn uuid_v4(mut bytes: [u8; 16]) -> String {
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    let mut text = String::with_capacity(36);
    for (i, byte) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        text.extend(char::from_digit(u32::from(byte >> 4), 16));
        text.extend(char::from_digit(u32::from(byte & 0x0F), 16));
    }
    text
}

/// A day in UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day(i64);

impl Day {
    /// The UTC day that contains `seconds` since the Unix epoch.
    #[must_use]
    pub const fn from_unix(seconds: i64) -> Self {
        Self(seconds.div_euclid(86_400))
    }

    /// Days since 1970-01-01.
    #[must_use]
    pub const fn since_epoch(self) -> i64 {
        self.0
    }
}

impl Serialize for Day {
    /// `YYYY-MM-DD`, by Howard Hinnant's `civil_from_days`.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let z = self.0 + 719_468;
        let era = z.div_euclid(146_097);
        let day_of_era = z.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
        let month = if shifted_month < 10 {
            shifted_month + 3
        } else {
            shifted_month - 9
        };
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        serializer.serialize_str(&format!("{year:04}-{month:02}-{day:02}"))
    }
}

/// How Zeabur runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// In the cluster it manages.
    InCluster,
    /// On the person's computer with their kubeconfig: `zeaburctl ui` or Zeabur Desktop.
    Local,
}

/// The program a local run belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Client {
    /// Zeabur Desktop.
    Desktop,
    /// `zeaburctl ui`.
    Zeaburctl,
}

/// Someone signed in to Zeabur. It names nobody.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignedIn {
    /// The version of Zeabur.
    pub zeabur_version: &'static str,
    /// Tells people apart within this installation and UTC day, and nowhere else: 32
    /// hexadecimal digits under a key that never leaves the installation.
    pub person: String,
    /// How Zeabur runs.
    pub mode: Mode,
}

/// How a service was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// From a Git repository.
    Git,
    /// From an uploaded folder.
    Upload,
    /// From a container image.
    Image,
    /// From a template of Zeabur Catalog, by its ID. A `&'static str`, so only an ID the
    /// embedded catalog carries can be named.
    Template(&'static str),
}

impl Source {
    const fn name(self) -> &'static str {
        match self {
            Self::Git => "git",
            Self::Upload => "upload",
            Self::Image => "image",
            Self::Template(_) => "template",
        }
    }
}

/// The kind of a database or of object storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DatabaseKind {
    /// PostgreSQL.
    Postgresql,
    /// MongoDB.
    Mongodb,
    /// MySQL.
    Mysql,
    /// MariaDB.
    Mariadb,
    /// Dragonfly, which speaks the Redis protocol.
    Dragonfly,
    /// S3-compatible object storage.
    ObjectStorage,
}

/// Where a domain's name comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DomainKind {
    /// Under one of the suffixes Zeabur offers new services.
    Generated,
    /// Any other name.
    Custom,
}

/// What limits who reaches a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessLimit {
    /// Only some client addresses.
    IpAllow,
    /// A user name and password.
    BasicAuth,
    /// The maintenance page in place of the service.
    Maintenance,
}

/// Which new image versions an automatic update takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePolicy {
    /// A new image under the same tag.
    SameTag,
    /// Patch versions.
    Patch,
    /// Minor and patch versions.
    Minor,
    /// Any newer version.
    Major,
}

/// What a restore got back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RestoreKind {
    /// One volume, from its own backups.
    Volume,
    /// A project, from a cluster backup.
    Project,
}

/// A feature someone used, with the one enum value that tells uses of it apart.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Feature {
    /// A service was created.
    ServiceCreated(Source),
    /// A running service was given what Zeabur Builder builds it from: Git or an uploaded folder.
    BuildSourceSet(Source),
    /// A database or object storage was created.
    DatabaseCreated(DatabaseKind),
    /// A domain was added.
    DomainAdded(DomainKind),
    /// A log stream was opened.
    LogsViewed,
    /// A terminal session was opened.
    TerminalOpened,
    /// Someone was invited.
    MemberInvited,
    /// Services were created from a Docker Compose file.
    Compose,
    /// Zeabur's backup schedule was set or resumed.
    BackupEnabled,
    /// A notification channel was added or changed.
    NotificationsConfigured,
    /// The last step of a component's install was written. The ID is one the catalog lists.
    ComponentInstalled(String),
    /// The GitHub App was connected or its grants changed.
    GithubAppConnected,
    /// A node was cordoned or uncordoned.
    NodeMaintenance,
    /// How admin accounts sign in was changed.
    SignInConfigured,
    /// A port was opened to the internet.
    PublicPortOpened,
    /// A limit on who reaches a service was turned on.
    AccessLimited(AccessLimit),
    /// Automatic updates to new image versions were turned on.
    AutoUpdateEnabled(UpdatePolicy),
    /// A scheduled task was made.
    CronJobCreated,
    /// A workload went back to an earlier release.
    RollbackUsed,
    /// A plan that a suggestion's fix made was applied.
    SuggestionApplied,
    /// Data was restored from a backup.
    DataRestored(RestoreKind),
    /// The way to a service, or the evidence about it, was read.
    TraceViewed,
    /// A database dump started.
    DatabaseExported,
}

impl Feature {
    const fn name(&self) -> &'static str {
        match self {
            Self::ServiceCreated(_) => "service_created",
            Self::BuildSourceSet(_) => "build_source_set",
            Self::DatabaseCreated(_) => "database_created",
            Self::DomainAdded(_) => "domain_added",
            Self::LogsViewed => "logs_viewed",
            Self::TerminalOpened => "terminal_opened",
            Self::MemberInvited => "member_invited",
            Self::Compose => "compose",
            Self::BackupEnabled => "backup_enabled",
            Self::NotificationsConfigured => "notifications_configured",
            Self::ComponentInstalled(_) => "component_installed",
            Self::GithubAppConnected => "github_app_connected",
            Self::NodeMaintenance => "node_maintenance",
            Self::SignInConfigured => "sign_in_configured",
            Self::PublicPortOpened => "public_port_opened",
            Self::AccessLimited(_) => "access_limited",
            Self::AutoUpdateEnabled(_) => "auto_update_enabled",
            Self::CronJobCreated => "cron_job_created",
            Self::RollbackUsed => "rollback_used",
            Self::SuggestionApplied => "suggestion_applied",
            Self::DataRestored(_) => "data_restored",
            Self::TraceViewed => "trace_viewed",
            Self::DatabaseExported => "database_exported",
        }
    }
}

impl Serialize for Feature {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("feature", self.name())?;
        match self {
            Self::ServiceCreated(source) => {
                map.serialize_entry("source", source.name())?;
                if let Source::Template(id) = source {
                    map.serialize_entry("template", id)?;
                }
            }
            Self::BuildSourceSet(source) => map.serialize_entry("source", source.name())?,
            Self::DatabaseCreated(kind) => map.serialize_entry("kind", kind)?,
            Self::DomainAdded(kind) => map.serialize_entry("kind", kind)?,
            Self::ComponentInstalled(id) => map.serialize_entry("component", id)?,
            Self::AccessLimited(kind) => map.serialize_entry("kind", kind)?,
            Self::AutoUpdateEnabled(policy) => map.serialize_entry("policy", policy)?,
            Self::DataRestored(kind) => map.serialize_entry("kind", kind)?,
            Self::LogsViewed
            | Self::TerminalOpened
            | Self::MemberInvited
            | Self::Compose
            | Self::BackupEnabled
            | Self::NotificationsConfigured
            | Self::GithubAppConnected
            | Self::NodeMaintenance
            | Self::SignInConfigured
            | Self::PublicPortOpened
            | Self::CronJobCreated
            | Self::RollbackUsed
            | Self::SuggestionApplied
            | Self::TraceViewed
            | Self::DatabaseExported => {}
        }
        map.end()
    }
}

/// A feature was used, for the first time that day with these values. It names nobody.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeatureUsed {
    /// The version of Zeabur.
    pub zeabur_version: &'static str,
    /// The UTC day.
    pub day: Day,
    /// How Zeabur runs.
    pub mode: Mode,
    /// Which program ran; only a local run names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<Client>,
    /// What was used.
    #[serde(flatten)]
    pub feature: Feature,
}

/// How connecting to a cluster with a kubeconfig ended, by the cluster's answer to the first
/// request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    /// The cluster said who the credential signs in as.
    Connected,
    /// No answer: a network error or a timeout.
    Unreachable,
    /// 401: the credential was refused.
    CredentialRefused,
    /// 403: the credential cannot read what Zeabur needs.
    NoReadRight,
    /// Anything else.
    Other,
}

/// Someone connected to a cluster with a kubeconfig, or tried to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClusterConnected {
    /// The version of Zeabur.
    pub zeabur_version: &'static str,
    /// How Zeabur runs.
    pub mode: Mode,
    /// Which program ran.
    pub client: Client,
    /// How it ended.
    pub result: Connection,
}

/// The answer Zeabur gave the person for a save, by HTTP status class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Submitted {
    /// The cluster accepted the write.
    Accepted,
    /// 403: the person may not write it.
    Forbidden,
    /// 422: the cluster or Zeabur refused the values.
    Invalid,
    /// 409: something else changed it first.
    Conflict,
    /// 502, 503 or 504: the cluster did not answer.
    Unreachable,
    /// Any other status.
    Other,
}

/// Someone saved changes, and Zeabur answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppChangeSubmitted {
    /// The version of Zeabur.
    pub zeabur_version: &'static str,
    /// How Zeabur runs.
    pub mode: Mode,
    /// The person, as `signed_in` hashes them for the UTC day of the save.
    pub person: String,
    /// The answer.
    pub result: Submitted,
}

/// Everything that can be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Someone signed in.
    SignedIn(SignedIn),
    /// A feature was used.
    FeatureUsed(FeatureUsed),
    /// Someone connected to a cluster with a kubeconfig, or tried to.
    ClusterConnected(ClusterConnected),
    /// Someone saved changes, and Zeabur answered.
    AppChangeSubmitted(AppChangeSubmitted),
}

impl Event {
    /// The event's name.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::SignedIn(_) => "signed_in",
            Self::FeatureUsed(_) => "feature_used",
            Self::ClusterConnected(_) => "cluster_connected",
            Self::AppChangeSubmitted(_) => "app_change_submitted",
        }
    }

    /// The event's own properties.
    const fn properties(&self) -> Properties<'_> {
        match self {
            Self::SignedIn(signed_in) => Properties::SignedIn(signed_in),
            Self::FeatureUsed(used) => Properties::FeatureUsed(used),
            Self::ClusterConnected(connected) => Properties::ClusterConnected(connected),
            Self::AppChangeSubmitted(submitted) => Properties::AppChangeSubmitted(submitted),
        }
    }

    /// The body of the request to `PostHog`'s batch endpoint. The identifier is the only
    /// identity, no person profile is made, and `PostHog` is told not to look up a location.
    #[must_use]
    pub fn body(&self, key: &str, id: &InstallationId) -> String {
        self.body_as(key, id.as_str())
    }

    /// [`Event::body`] with `distinct_id` as given.
    pub(crate) fn body_as(&self, key: &str, distinct_id: &str) -> String {
        Self::batch(key, distinct_id, std::slice::from_ref(self))
    }

    /// The body of one request that carries `events`, all under `distinct_id`.
    pub(crate) fn batch(key: &str, distinct_id: &str, events: &[Self]) -> String {
        let batch = events
            .iter()
            .map(|event| Entry {
                event: event.name(),
                distinct_id,
                properties: Sent {
                    own: event.properties(),
                    process_person_profile: false,
                    geoip_disable: true,
                },
            })
            .collect();
        serde_json::to_string(&Batch {
            api_key: key,
            batch,
        })
        .unwrap_or_default()
    }
}

/// The properties of one event, as the event's own struct holds them.
#[derive(Serialize)]
#[serde(untagged)]
enum Properties<'a> {
    SignedIn(&'a SignedIn),
    FeatureUsed(&'a FeatureUsed),
    ClusterConnected(&'a ClusterConnected),
    AppChangeSubmitted(&'a AppChangeSubmitted),
}

/// The properties `PostHog` receives: the event's own, and two that switch its profile and
/// location features off.
#[derive(Serialize)]
struct Sent<'a> {
    #[serde(flatten)]
    own: Properties<'a>,
    #[serde(rename = "$process_person_profile")]
    process_person_profile: bool,
    #[serde(rename = "$geoip_disable")]
    geoip_disable: bool,
}

#[derive(Serialize)]
struct Entry<'a> {
    event: &'static str,
    distinct_id: &'a str,
    properties: Sent<'a>,
}

#[derive(Serialize)]
struct Batch<'a> {
    api_key: &'a str,
    batch: Vec<Entry<'a>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn serialized(day: Day) -> String {
        serde_json::to_value(day)
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn a_day_reads_as_its_utc_date() {
        assert_eq!(serialized(Day::from_unix(0)), "1970-01-01");
        assert_eq!(serialized(Day::from_unix(1_782_864_000)), "2026-07-01");
        assert_eq!(serialized(Day::from_unix(1_782_863_999)), "2026-06-30");
        assert_eq!(serialized(Day::from_unix(951_782_400)), "2000-02-29");
        assert_eq!(serialized(Day::from_unix(-1)), "1969-12-31");
    }

    #[test]
    fn a_random_identifier_is_a_version_4_uuid_and_reads_back() {
        let id = InstallationId::from_random([0xFF; 16]);
        assert_eq!(id.as_str(), "ffffffff-ffff-4fff-bfff-ffffffffffff");
        assert_eq!(InstallationId::parse(id.as_str()), Some(id));
        assert_eq!(
            InstallationId::parse(" 0A1B2C3D-0000-4000-8000-000000000000\n")
                .unwrap()
                .as_str(),
            "0a1b2c3d-0000-4000-8000-000000000000"
        );
        for bad in [
            "",
            "abc",
            "0a1b2c3d-0000-4000-8000-00000000000",
            "g-g-g-g-g",
        ] {
            assert_eq!(InstallationId::parse(bad), None, "{bad}");
        }
    }
}
