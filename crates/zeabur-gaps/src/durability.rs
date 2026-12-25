//! Databases whose data a failure can take: one whose data directory is on no persistent volume,
//! and one on a volume that no backup schedule covers and no operator runs.
//!
//! A container's own filesystem lasts as long as the container, and an `emptyDir` volume as long
//! as the pod [k8s-volumes] [k8s-emptydir]; a new pod, from a rollout, an eviction or a node
//! drain, starts empty. Only a PersistentVolumeClaim outlives it [k8s-pv].
//!
//! Zeabur does not read image configurations, so it cannot see the `VOLUME`s an image declares.
//! It knows the data directories of the Docker official images that declare one, by repository
//! name, as each image's Dockerfile declares it [docker-postgres] [docker-mysql] [docker-mariadb]
//! [docker-mongo] [docker-redis] [docker-valkey] [docker-rabbitmq]. `postgres` 18 and later keep
//! their data under `/var/lib/postgresql`, earlier majors under `/var/lib/postgresql/data`;
//! `PGDATA` moves it. An
//! image from another publisher (`bitnami/postgresql`) keeps its data elsewhere and is not judged.
//!
//! The gap has no plan. A new disk starts empty and mounting it replaces the pod, so the change
//! would lose the data it is meant to keep: a person exports the data first and imports it after.
//! A StatefulSet's `volumeClaimTemplates` cannot change after it is created [k8s-sts-limitations],
//! so there the person also creates the service again.
//!
//! A directory counts as kept when a persistent mount is at it or above it. A mount below it holds
//! only a part: the files beside that mount go with the container.
//!
//! [k8s-volumes]: https://kubernetes.io/docs/concepts/storage/volumes/
//! [k8s-emptydir]: https://kubernetes.io/docs/concepts/storage/volumes/#emptydir
//! [k8s-pv]: https://kubernetes.io/docs/concepts/storage/persistent-volumes/
//! [k8s-sts-limitations]: https://kubernetes.io/docs/concepts/workloads/controllers/statefulset/#limitations
//! [docker-postgres]: https://github.com/docker-library/postgres
//! [docker-mysql]: https://github.com/docker-library/mysql
//! [docker-mariadb]: https://github.com/MariaDB/mariadb-docker
//! [docker-mongo]: https://github.com/docker-library/mongo
//! [docker-redis]: https://github.com/docker-library/redis
//! [docker-valkey]: https://github.com/valkey-io/valkey-container
//! [docker-rabbitmq]: https://github.com/docker-library/rabbitmq

use zeabur_graph::{OwnerGraph, created_by_claim_template};
use zeabur_model::{
    Citation, Container, Fix, Gap, Message, MountCategory, Project, ResourceKind, Service,
    Severity, WorkloadKind, WorkloadRef,
};

use crate::rules::{Input, Rule};

/// Where an official image keeps its data, by repository; `None` for an image this rule does
/// not know.
fn data_directory(image: &str) -> Option<(&'static str, &'static str)> {
    let (path, tag) = match image.rsplit_once(':') {
        Some((path, tag)) if !tag.contains('/') => (path, tag),
        _ => (image, ""),
    };
    let path = path.split('@').next().unwrap_or(path);
    let official = |name: &str| {
        [
            name.to_owned(),
            format!("library/{name}"),
            format!("docker.io/{name}"),
            format!("docker.io/library/{name}"),
        ]
        .contains(&path.to_owned())
    };
    let major: Option<u32> = tag.split(['.', '-']).next().and_then(|m| m.parse().ok());
    if official("postgres") {
        return Some(match major {
            Some(m) if m < 18 => ("postgres", "/var/lib/postgresql/data"),
            _ => ("postgres", "/var/lib/postgresql"),
        });
    }
    [
        ("mysql", "/var/lib/mysql"),
        ("mariadb", "/var/lib/mysql"),
        ("mongo", "/data/db"),
        ("redis", "/data"),
        ("rabbitmq", "/var/lib/rabbitmq"),
    ]
    .into_iter()
    .find(|(name, _)| official(name))
    .or_else(|| (path == "valkey/valkey").then_some(("valkey", "/data")))
}

/// The software of `image` and its data directory, for a known image. `env` has the variables,
/// each with its value when that is a literal.
///
/// `PGDATA` moves the directory of `postgres`; when it is read from elsewhere, the directory is not
/// known.
fn directory_with<'a>(
    image: &str,
    mut env: impl Iterator<Item = (&'a str, Option<&'a str>)>,
) -> Option<(&'static str, &'a str)> {
    let (software, directory) = data_directory(image)?;
    match env.find(|(name, _)| software == "postgres" && *name == "PGDATA") {
        Some((_, moved)) => Some((software, moved?)),
        None => Some((software, directory)),
    }
}

/// [`directory_with`] of `container`.
fn data_of(container: &Container) -> Option<(&'static str, &str)> {
    let env = container.env.iter();
    directory_with(
        container.image.as_deref()?,
        env.map(|variable| (variable.name.as_str(), variable.value.as_deref())),
    )
}

/// Whether a mount at `mount` holds all of `directory`.
fn holds(mount: &str, directory: &str) -> bool {
    directory
        .trim_end_matches('/')
        .strip_prefix(mount.trim_end_matches('/'))
        .is_some_and(|below| below.is_empty() || below.starts_with('/'))
}

/// What keeps `directory` in `container`: a persistent mount, an `emptyDir`, or nothing.
fn kept_by(container: &Container, directory: &str) -> Option<MountCategory> {
    let at = |category: MountCategory| {
        container
            .mounts
            .iter()
            .any(|m| m.category == category && holds(&m.mount_path, directory))
    };
    if at(MountCategory::Persistent) {
        Some(MountCategory::Persistent)
    } else if at(MountCategory::Ephemeral) {
        Some(MountCategory::Ephemeral)
    } else {
        None
    }
}

/// The data directory of `image`, an official database image, when none of `mounts` holds it. The
/// data is then in the container's own filesystem and goes with the container.
///
/// `env` has the container's variables, each with its value when that is a literal.
#[must_use]
pub fn data_in_container<'a>(
    image: &str,
    env: impl Iterator<Item = (&'a str, Option<&'a str>)>,
    mut mounts: impl Iterator<Item = &'a str>,
) -> Option<&'a str> {
    let (_, directory) = directory_with(image, env)?;
    (!mounts.any(|path| holds(path, directory))).then_some(directory)
}

/// A database whose data directory is on no persistent volume; see the module documentation.
#[derive(Debug, Clone, Copy)]
pub struct EphemeralData;

impl Rule for EphemeralData {
    fn id(&self) -> &'static str {
        "ephemeral-data"
    }

    fn citations(&self) -> Vec<Citation> {
        vec![
            Citation {
                title: "Volumes".to_owned(),
                url: "https://kubernetes.io/docs/concepts/storage/volumes/".to_owned(),
            },
            Citation {
                title: "Persistent Volumes".to_owned(),
                url: "https://kubernetes.io/docs/concepts/storage/persistent-volumes/".to_owned(),
            },
        ]
    }

    fn check(&self, input: &Input<'_>) -> Vec<Gap> {
        let mut gaps = Vec::new();
        for service in &input.project.services {
            for container in service.containers.iter().filter(|c| !c.init) {
                let Some((software, directory)) = data_of(container) else {
                    continue;
                };
                let kept = kept_by(container, directory);
                if kept == Some(MountCategory::Persistent) {
                    continue;
                }
                let variant = if service.workload.kind == WorkloadKind::StatefulSet {
                    "statefulSet"
                } else if kept.is_some() {
                    "ephemeral"
                } else {
                    "none"
                };
                gaps.push(Gap {
                    rule: self.id().to_owned(),
                    severity: if matches!(software, "redis" | "valkey") {
                        Severity::Advice
                    } else {
                        Severity::Warning
                    },
                    subject: container.origin.clone(),
                    service: Some(service.id.clone()),
                    message: Message::new(&format!("gap.ephemeralData.{variant}"))
                        .with("container", &container.name)
                        .with("software", software)
                        .with("path", directory),
                    fix: Fix::Manual,
                    citations: self.citations(),
                });
            }
        }
        gaps
    }
}

/// The id of the rule for databases without an operator or a backup.
pub const DATABASE_WITHOUT_OPERATOR: &str = "database-without-operator";

/// The operator of Zeabur Catalog that runs a database.
#[derive(Debug, Clone, Copy)]
pub struct Operator {
    /// The official image it replaces.
    pub software: &'static str,
    /// The engine, as the create form names it.
    pub engine: &'static str,
    /// The component that installs it.
    pub component: &'static str,
    /// Its name.
    pub name: &'static str,
    /// Its documentation of backups and failover.
    pub documentation: &'static str,
}

/// The operator for each official database image. Dragonfly speaks the Redis protocol; it is not
/// Redis.
pub static OPERATORS: [Operator; 6] = [
    Operator {
        software: "postgres",
        engine: "postgresql",
        component: "cloudnative-pg",
        name: "CloudNativePG",
        documentation: "https://cloudnative-pg.io/documentation/current/backup/",
    },
    Operator {
        software: "mysql",
        engine: "mysql",
        component: "moco",
        name: "MOCO",
        documentation: "https://github.com/cybozu-go/moco/blob/v0.37.0/README.md",
    },
    Operator {
        software: "mariadb",
        engine: "mariadb",
        component: "mariadb-operator",
        name: "MariaDB Operator",
        documentation: "https://github.com/mariadb-operator/mariadb-operator/blob/v26.10.1/README.md",
    },
    Operator {
        software: "mongo",
        engine: "mongodb",
        component: "percona-mongodb",
        name: "Percona Operator for MongoDB",
        documentation: "https://docs.percona.com/percona-operator-for-mongodb/backups.html",
    },
    Operator {
        software: "redis",
        engine: "dragonfly",
        component: "dragonfly-operator",
        name: "Dragonfly Operator",
        documentation: "https://github.com/dragonflydb/dragonfly-operator/blob/main/README.md",
    },
    Operator {
        software: "valkey",
        engine: "dragonfly",
        component: "dragonfly-operator",
        name: "Dragonfly Operator",
        documentation: "https://github.com/dragonflydb/dragonfly-operator/blob/main/README.md",
    },
];

/// Databases that run from an official image on a persistent volume, with no controller and with
/// no backup schedule for the volume. `unscheduled` has the claims that no schedule covers.
///
/// It is advice: the data survives a new pod. The fix is the form that creates a database of the
/// same engine, which also installs a missing operator. A database on no volume is
/// [`EphemeralData`]'s.
#[must_use]
pub fn databases_without_operator(project: &Project, unscheduled: &[&str]) -> Vec<Gap> {
    project
        .services
        .iter()
        .filter(|service| OwnerGraph::workload_controller(&service.workload).is_none())
        .flat_map(|service| {
            service
                .containers
                .iter()
                .filter(|c| !c.init)
                .filter_map(|container| without_operator(project, service, container, unscheduled))
        })
        .collect()
}

fn without_operator(
    project: &Project,
    service: &Service,
    container: &Container,
    unscheduled: &[&str],
) -> Option<Gap> {
    let (software, directory) = data_of(container)?;
    let operator = OPERATORS.iter().find(|o| o.software == software)?;
    let claims = claims_at(project, service, container, directory);
    if claims.is_empty() || !claims.iter().all(|claim| unscheduled.contains(claim)) {
        return None;
    }
    let mut message = Message::new(if operator.engine == "dragonfly" {
        "gap.databaseWithoutOperator.dragonfly"
    } else {
        "gap.databaseWithoutOperator.s3"
    })
    .with("service", &service.workload.name)
    .with("software", software)
    .with("operator", operator.name);
    if let Some(tool) = service.workload.provenance.tool {
        message = message.with("tool", tool.name());
    }
    Some(Gap {
        rule: DATABASE_WITHOUT_OPERATOR.to_owned(),
        severity: Severity::Advice,
        subject: container.origin.clone(),
        service: Some(service.id.clone()),
        message,
        fix: Fix::CreateDatabase {
            engine: operator.engine.to_owned(),
            component: operator.component.to_owned(),
        },
        citations: vec![Citation {
            title: operator.name.to_owned(),
            url: operator.documentation.to_owned(),
        }],
    })
}

/// The claims that `container` of `service` mounts at `directory`. A claim template gives one for
/// each replica.
fn claims_at<'a>(
    project: &'a Project,
    service: &Service,
    container: &Container,
    directory: &str,
) -> Vec<&'a str> {
    let workload = WorkloadRef {
        kind: service.workload.kind,
        name: service.workload.name.clone(),
    };
    let mounted: Vec<&str> = container
        .mounts
        .iter()
        .filter(|m| m.category == MountCategory::Persistent && holds(&m.mount_path, directory))
        .filter_map(|m| m.claim_name.as_deref())
        .collect();
    project
        .resources
        .iter()
        .filter(|r| {
            r.kind == ResourceKind::PersistentVolumeClaim
                && r.attribution.owners.contains(&workload)
        })
        .map(|r| r.name.as_str())
        .filter(|name| {
            mounted.iter().any(|claim| {
                name == claim || created_by_claim_template(name, claim, &workload.name)
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_official_images_have_a_known_directory() {
        assert_eq!(
            data_directory("postgres:16"),
            Some(("postgres", "/var/lib/postgresql/data"))
        );
        assert_eq!(
            data_directory("postgres:18-alpine"),
            Some(("postgres", "/var/lib/postgresql"))
        );
        assert_eq!(
            data_directory("postgres"),
            Some(("postgres", "/var/lib/postgresql"))
        );
        assert_eq!(
            data_directory("docker.io/library/mysql:8.4"),
            Some(("mysql", "/var/lib/mysql"))
        );
        assert_eq!(data_directory("valkey/valkey:8"), Some(("valkey", "/data")));
        assert_eq!(data_directory("bitnami/postgresql:16"), None);
        assert_eq!(data_directory("ghcr.io/acme/redis:1"), None);
        assert_eq!(data_directory("registry.local:5000/redis"), None);
    }

    fn gaps(volumes: &serde_json::Value, mounts: &serde_json::Value) -> Vec<Gap> {
        gaps_of("Deployment", volumes, mounts)
    }

    fn gaps_of(kind: &str, volumes: &serde_json::Value, mounts: &serde_json::Value) -> Vec<Gap> {
        let workload = serde_json::json!({"apiVersion": "apps/v1", "kind": kind,
            "metadata": {"name": "db"},
            "spec": {"selector": {"matchLabels": {"app": "db"}},
                "template": {"metadata": {"labels": {"app": "db"}},
                    "spec": {"volumes": volumes, "containers": [{"name": "postgres",
                        "image": "postgres:17", "volumeMounts": mounts}]}}}});
        let mut snapshot = zeabur_graph::Snapshot {
            namespace: "shop".to_owned(),
            ..zeabur_graph::Snapshot::default()
        };
        snapshot.insert(workload).unwrap();
        let project = zeabur_graph::project(&snapshot);
        EphemeralData.check(&Input {
            project: &project,
            snapshot: &snapshot,
            http_routes: &[],
            services_readable: true,
            cluster: &crate::ClusterTraits::default(),
        })
    }

    #[test]
    fn a_database_on_the_pod_alone_is_a_warning_and_a_person_moves_the_data() {
        let none = gaps(&serde_json::json!([]), &serde_json::json!([]));
        assert_eq!(none.len(), 1);
        assert_eq!(none[0].severity, Severity::Warning);
        assert_eq!(none[0].message.key, "gap.ephemeralData.none");
        assert_eq!(none[0].fix, Fix::Manual);
        let scratch = gaps(
            &serde_json::json!([{"name": "data", "emptyDir": {}}]),
            &serde_json::json!([{"name": "data", "mountPath": "/var/lib/postgresql/data"}]),
        );
        assert_eq!(scratch[0].message.key, "gap.ephemeralData.ephemeral");
        assert_eq!(scratch[0].fix, Fix::Manual);
        let kept = gaps(
            &serde_json::json!([{"name": "data",
                "persistentVolumeClaim": {"claimName": "db-data"}}]),
            &serde_json::json!([{"name": "data", "mountPath": "/var/lib/postgresql/data"}]),
        );
        assert_eq!(kept, Vec::new());
    }

    #[test]
    fn a_stateful_set_gets_no_plan_as_its_volumes_cannot_change() {
        let none = gaps_of(
            "StatefulSet",
            &serde_json::json!([]),
            &serde_json::json!([]),
        );
        assert_eq!(none.len(), 1);
        assert_eq!(none[0].message.key, "gap.ephemeralData.statefulSet");
        assert_eq!(none[0].fix, Fix::Manual);
    }

    #[test]
    fn only_a_mount_at_or_above_the_directory_keeps_it() {
        let kept = |mount: &str, image: &str| {
            data_in_container(image, std::iter::empty(), std::iter::once(mount)).is_none()
        };
        assert!(kept("/var/lib/postgresql", "postgres:17"));
        assert!(kept("/data/", "redis:8"));
        assert!(kept("/", "redis:8"));
        assert!(!kept("/var/lib/postgresql/data", "postgres:18"));
        assert!(!kept("/var/lib/mysql/backup", "mysql:8.4"));
        assert!(!kept("/var/lib/mysql-files", "mysql:8.4"));
    }

    #[test]
    fn a_disk_that_holds_pgdata_holds_the_data_of_postgres() {
        let lost = |value| {
            data_in_container(
                "postgres:18",
                std::iter::once(("PGDATA", value)),
                std::iter::once("/var/lib/postgresql/data"),
            )
        };
        assert_eq!(lost(Some("/var/lib/postgresql/data/pgdata")), None);
        assert_eq!(lost(Some("/pgdata")), Some("/pgdata"));
        // Read from a ConfigMap, so not known.
        assert_eq!(lost(None), None);
    }

    #[test]
    fn postgres_keeps_its_data_where_pgdata_says() {
        let mut project = on_a_volume("postgres:18", &serde_json::json!({}));
        let container = &mut project.services[0].containers[0];
        container.mounts[0].mount_path = "/pgdata".to_owned();
        assert_eq!(
            data_of(container),
            Some(("postgres", "/var/lib/postgresql"))
        );
        container.env = vec![
            serde_json::from_value(serde_json::json!({"name": "PGDATA", "value": "/pgdata/18",
                "source": {"kind": "Literal"}, "origin": container.origin}))
            .unwrap(),
        ];
        assert_eq!(
            databases_without_operator(&project, &["data-db-0"]).len(),
            1
        );
    }

    /// A StatefulSet of `image` with its data on the claim template `data`, and the claim.
    fn on_a_volume(image: &str, metadata: &serde_json::Value) -> Project {
        let mut set = serde_json::json!({"apiVersion": "apps/v1", "kind": "StatefulSet",
            "metadata": {"name": "db"},
            "spec": {"selector": {"matchLabels": {"app": "db"}},
                "volumeClaimTemplates": [{"metadata": {"name": "data"}}],
                "template": {"metadata": {"labels": {"app": "db"}},
                    "spec": {"containers": [{"name": "db", "image": image,
                        "volumeMounts": [{"name": "data", "mountPath":
                            data_directory(image).map_or("/data", |(_, d)| d)}]}]}}}});
        for (key, value) in metadata.as_object().unwrap() {
            set["metadata"][key] = value.clone();
        }
        let claim = serde_json::json!({"apiVersion": "v1", "kind": "PersistentVolumeClaim",
            "metadata": {"name": "data-db-0"}, "spec": {}});
        let mut snapshot = zeabur_graph::Snapshot {
            namespace: "shop".to_owned(),
            ..zeabur_graph::Snapshot::default()
        };
        snapshot.insert(set).unwrap();
        snapshot.insert(claim).unwrap();
        zeabur_graph::project(&snapshot)
    }

    #[test]
    fn a_database_on_a_volume_without_a_backup_is_advice_to_use_an_operator() {
        let plain = serde_json::json!({});
        let gaps = databases_without_operator(&on_a_volume("postgres:17", &plain), &["data-db-0"]);
        let gap = &gaps[0];
        assert_eq!(gap.severity, Severity::Advice);
        assert_eq!(gap.message.key, "gap.databaseWithoutOperator.s3");
        assert_eq!(gap.message.params["operator"], "CloudNativePG");
        assert_eq!(gap.message.params.get("tool"), None);
        assert_eq!(
            gap.fix,
            Fix::CreateDatabase {
                engine: "postgresql".to_owned(),
                component: "cloudnative-pg".to_owned(),
            }
        );
        let store =
            databases_without_operator(&on_a_volume("valkey/valkey:8", &plain), &["data-db-0"]);
        assert_eq!(
            store[0].message.key,
            "gap.databaseWithoutOperator.dragonfly"
        );
    }

    #[test]
    fn another_disk_of_the_database_with_a_backup_does_not_count_for_its_data() {
        let mut project = on_a_volume("postgres:17", &serde_json::json!({}));
        let mut cache = project
            .resources
            .iter()
            .find(|r| r.name == "data-db-0")
            .unwrap()
            .clone();
        cache.name = "data-db-cache".to_owned();
        project.resources.push(cache);
        assert_eq!(
            databases_without_operator(&project, &["data-db-0"]).len(),
            1
        );
    }

    #[test]
    fn a_database_that_helm_manages_names_helm() {
        let helm = serde_json::json!({"labels": {"app.kubernetes.io/managed-by": "Helm"},
            "annotations": {"meta.helm.sh/release-name": "db"}});
        let gaps = databases_without_operator(&on_a_volume("mysql:8.4", &helm), &["data-db-0"]);
        assert_eq!(gaps[0].message.params["tool"], "Helm");
    }

    #[test]
    fn a_database_with_a_backup_or_an_operator_or_no_volume_is_not_reported() {
        let plain = serde_json::json!({});
        let backed_up = on_a_volume("postgres:17", &plain);
        assert_eq!(databases_without_operator(&backed_up, &[]), Vec::new());
        let controlled = serde_json::json!({"ownerReferences": [{"apiVersion": "example.com/v1",
            "kind": "Database", "name": "db", "uid": "1", "controller": true}]});
        assert_eq!(
            databases_without_operator(&on_a_volume("postgres:17", &controlled), &["data-db-0"]),
            Vec::new()
        );
        // The data directory is not on the volume.
        let elsewhere = {
            let mut project = on_a_volume("postgres:17", &plain);
            project.services[0].containers[0].mounts[0].mount_path = "/backup".to_owned();
            project
        };
        assert_eq!(
            databases_without_operator(&elsewhere, &["data-db-0"]),
            Vec::new()
        );
        assert_eq!(
            databases_without_operator(&on_a_volume("nginx:1", &plain), &["data-db-0"]),
            Vec::new()
        );
    }
}
