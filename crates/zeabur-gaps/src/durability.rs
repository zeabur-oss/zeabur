//! Databases whose data goes with the container: their data directory is on no persistent volume.
//!
//! A container's own filesystem lasts as long as the container, and an `emptyDir` volume as long
//! as the pod [k8s-volumes] [k8s-emptydir]; a new pod, from a rollout, an eviction or a node
//! drain, starts empty. Only a PersistentVolumeClaim outlives it [k8s-pv].
//!
//! Zeabur does not read image configurations, so it cannot see the `VOLUME`s an image declares.
//! It knows the data directories of a few official images by repository
//! name, as each image's Dockerfile declares it [docker-postgres] [docker-mysql] [docker-mariadb]
//! [docker-mongo] [docker-redis] [docker-valkey] [docker-rabbitmq]. `postgres` 18 and later keep
//! their data under `/var/lib/postgresql`, earlier majors under `/var/lib/postgresql/data`;
//! `PGDATA` moves it. An image from another publisher (`bitnami/postgresql`) keeps its data
//! elsewhere and is not judged. Valkey and Redis from 8.6 use `/data` without declaring a
//! volume [redis-84] [docker-redis] [docker-valkey].
//!
//! The gap has no plan. A new disk starts empty and mounting it replaces the pod, so the change
//! would lose the data it is meant to keep: a person exports the data first and imports it after.
//! A StatefulSet's `volumeClaimTemplates` cannot change after it is created [k8s-sts-limitations],
//! so there the person also creates the service again.
//!
//! containerd mounts a private volume at each image volume unless a mount has that same
//! destination [image-volumes]. It hides even a disk mounted on the parent directory.
//!
//! [image-volumes]: https://github.com/containerd/containerd/blob/v2.1.5/internal/cri/server/container_create.go#L479-L517
//! [k8s-volumes]: https://kubernetes.io/docs/concepts/storage/volumes/
//! [k8s-emptydir]: https://kubernetes.io/docs/concepts/storage/volumes/#emptydir
//! [k8s-pv]: https://kubernetes.io/docs/concepts/storage/persistent-volumes/
//! [k8s-sts-limitations]: https://kubernetes.io/docs/concepts/workloads/controllers/statefulset/#limitations
//! [docker-postgres]: https://github.com/docker-library/postgres
//! [docker-mysql]: https://github.com/docker-library/mysql
//! [docker-mariadb]: https://github.com/MariaDB/mariadb-docker
//! [docker-mongo]: https://github.com/docker-library/mongo
//! [redis-84]: https://github.com/redis/docker-library-redis/blob/v8.4.10/debian/Dockerfile#L112
//! [docker-redis]: https://github.com/redis/docker-library-redis/blob/v8.6.0/debian/Dockerfile#L124
//! [docker-valkey]: https://github.com/valkey-io/valkey-container/blob/mainline/8.1/debian/Dockerfile
//! [docker-rabbitmq]: https://github.com/docker-library/rabbitmq

use zeabur_model::adapters::images;
use zeabur_model::{
    Citation, Container, Fix, Gap, GapRule, Message, MountCategory, Service, Severity, WorkloadKind,
};

use crate::rules::{Input, Rule};

/// Where an official image keeps its data, by repository; `None` for an image this rule does
/// not know.
fn data_directory(image: &str) -> Option<(&'static str, &'static str)> {
    let path = images::repository(image);
    let tag = images::tag(image).unwrap_or_default();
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
) -> Option<(&'static str, &'a str, Option<&'static str>)> {
    let (software, default) = data_directory(image)?;
    let mut version = images::tag(image).unwrap_or_default().split(['.', '-']);
    let major = version.next().and_then(|s| s.parse::<u32>().ok());
    let volume = match software {
        "valkey" => None,
        "redis" => {
            let minor = version.next().and_then(|s| s.parse::<u32>().ok());
            let declares =
                matches!(major, Some(0..=7)) || (major == Some(8) && minor.is_some_and(|m| m < 6));
            declares.then_some(default)
        }
        _ => Some(default),
    };
    let directory = match env.find(|(name, _)| software == "postgres" && *name == "PGDATA") {
        Some((_, moved)) => moved?,
        None if software == "postgres" && major == Some(18) => "/var/lib/postgresql/18/docker",
        None => default,
    };
    Some((software, directory, volume))
}

/// [`directory_with`] of `container`.
fn data_of(container: &Container) -> Option<(&'static str, &str, Option<&'static str>)> {
    let env = container.env.iter();
    directory_with(
        container.image.as_deref()?,
        env.map(|variable| (variable.name.as_str(), variable.value.as_deref())),
    )
}

fn holds(mount: &str, directory: &str, volume: Option<&str>) -> bool {
    contains(mount, directory)
        && volume.is_none_or(|v| !contains(v, directory) || contains(v, mount))
}

fn contains(mount: &str, directory: &str) -> bool {
    directory
        .trim_end_matches('/')
        .strip_prefix(mount.trim_end_matches('/'))
        .is_some_and(|below| below.is_empty() || below.starts_with('/'))
}

/// What keeps `directory` in `container`: a persistent mount, an `emptyDir`, or nothing.
fn kept_by(container: &Container, directory: &str, volume: Option<&str>) -> Option<MountCategory> {
    container
        .mounts
        .iter()
        .filter(|m| holds(&m.mount_path, directory, volume))
        .max_by_key(|m| m.mount_path.trim_end_matches('/').len())
        .map(|m| m.category)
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
    let (_, directory, volume) = directory_with(image, env)?;
    (!mounts.any(|path| holds(path, directory, volume))).then_some(directory)
}

/// A database whose data directory is on no persistent volume; see the module documentation.
#[derive(Debug, Clone, Copy)]
pub struct EphemeralData;

impl Rule for EphemeralData {
    fn id(&self) -> GapRule {
        GapRule::EphemeralData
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
        // A Job uses the tools of the image, such as `pg_dump`, and keeps no data.
        let runs = |service: &&Service| {
            matches!(
                service.workload.kind,
                WorkloadKind::Job | WorkloadKind::CronJob
            )
        };
        for service in input.project.services.iter().filter(|s| !runs(s)) {
            for container in service.containers.iter().filter(|c| !c.init) {
                let Some((software, directory, volume)) = data_of(container) else {
                    continue;
                };
                let kept = kept_by(container, directory, volume);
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
                    rule: self.id(),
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
        gaps_with(kind, volumes, mounts, &serde_json::json!([]))
    }

    fn gaps_with(
        kind: &str,
        volumes: &serde_json::Value,
        mounts: &serde_json::Value,
        env: &serde_json::Value,
    ) -> Vec<Gap> {
        let version = if kind == "Job" { "batch/v1" } else { "apps/v1" };
        let workload = serde_json::json!({"apiVersion": version, "kind": kind,
            "metadata": {"name": "db"},
            "spec": {"selector": {"matchLabels": {"app": "db"}},
                "template": {"metadata": {"labels": {"app": "db"}},
                    "spec": {"volumes": volumes, "containers": [{"name": "postgres",
                        "image": "postgres:17", "volumeMounts": mounts, "env": env}]}}}});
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
    fn a_job_that_dumps_a_database_keeps_no_data() {
        let none = serde_json::json!([]);
        assert_eq!(gaps_of("Job", &none, &none), []);
    }

    #[test]
    fn an_image_volume_hides_a_mount_above_it() {
        let kept = |mount: &str, image: &str| {
            data_in_container(image, std::iter::empty(), std::iter::once(mount)).is_none()
        };
        assert!(!kept("/var/lib/postgresql", "postgres:17"));
        assert!(!kept("/var/lib/postgresql", "postgres:17@sha256:abcd"));
        assert!(kept("/var/lib/postgresql", "postgres:18"));
        assert!(!kept("/data", "mongo:8"));
        assert!(kept("/", "valkey/valkey:8"));
        assert!(kept("/data/", "redis:8"));
        assert!(!kept("/", "redis:8.4"));
        assert!(kept("/", "redis:8.6"));
        assert!(kept("/", "redis:8"));
        assert!(kept("/var/lib/postgresql/18", "postgres:18"));
        assert!(!kept("/var/lib/postgresql/data", "postgres:18"));
        assert!(!kept("/var/lib/mysql/backup", "mysql:8.4"));
        assert!(!kept("/var/lib/mysql-files", "mysql:8.4"));
    }

    #[test]
    fn neither_a_disk_nor_scratch_space_above_the_image_volume_holds_the_data() {
        let mounts = serde_json::json!([{"name": "db", "mountPath": "/var/lib/postgresql"}]);
        for volumes in [
            serde_json::json!([{"name": "db", "emptyDir": {}}]),
            serde_json::json!([{"name": "db", "persistentVolumeClaim": {"claimName": "data"}}]),
        ] {
            assert_eq!(
                gaps(&volumes, &mounts)[0].message.key,
                "gap.ephemeralData.none"
            );
        }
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
    fn the_mount_closest_to_pgdata_wins_in_either_order() {
        let volumes = serde_json::json!([
            {"name": "disk", "persistentVolumeClaim": {"claimName": "db-data"}},
            {"name": "scratch", "emptyDir": {}}
        ]);
        let env = serde_json::json!([{"name": "PGDATA", "value": "/pg/data"}]);
        for (outer, inner) in [("disk", "scratch"), ("scratch", "disk")] {
            let parent = serde_json::json!({"name": outer, "mountPath": "/pg"});
            let child = serde_json::json!({"name": inner, "mountPath": "/pg/data"});
            for mounts in [
                serde_json::json!([parent, child]),
                serde_json::json!([child, parent]),
            ] {
                let found = gaps_with("Deployment", &volumes, &mounts, &env);
                if inner == "scratch" {
                    assert_eq!(
                        found.first().map(|g| g.message.key.as_str()),
                        Some("gap.ephemeralData.ephemeral")
                    );
                } else {
                    assert_eq!(found, []);
                }
            }
        }
    }

    #[test]
    fn postgres_keeps_its_data_where_pgdata_says() {
        let volumes = serde_json::json!([{"name": "data",
            "persistentVolumeClaim": {"claimName": "db-data"}}]);
        let mounts = serde_json::json!([{"name": "data", "mountPath": "/pgdata"}]);
        let found = |env| gaps_with("Deployment", &volumes, &mounts, &env);
        assert_eq!(found(serde_json::json!([])).len(), 1);
        let moved = serde_json::json!([{"name": "PGDATA", "value": "/pgdata/17"}]);
        assert_eq!(found(moved), []);
    }
}
