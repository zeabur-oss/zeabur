//! Which Build to use for each container of a workload.

use std::collections::{BTreeMap, BTreeSet};

use zeabur_model::adapters::images;
use zeabur_model::{BuildMatchReason, BuildSourceMatch};

use crate::pods::WorkloadPods;
use crate::{Snapshot, Workload};

/// Container name to Build name, on the workload itself.
pub const CHOICES: &str = "zeabur.com/builds";

/// The tag a service uses until its first build.
pub const PENDING_TAG: &str = "pending";

/// The temporary tag has no digest.
#[must_use]
pub fn is_placeholder(image: &str) -> bool {
    !image.contains('@') && images::tag(image) == Some(PENDING_TAG)
}

/// Decode the single workload annotation.
#[must_use]
pub fn choices(value: Option<&str>) -> BTreeMap<String, String> {
    value
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default()
}

/// The registry and path, including Docker Hub's defaults.
#[must_use]
pub fn repository(image: &str) -> String {
    let name = images::repository(image.trim()).to_ascii_lowercase();
    let path = match name.split_once('/') {
        Some((
            "docker.io" | "index.docker.io" | "registry-1.docker.io" | "registry.hub.docker.com",
            path,
        )) => path,
        Some((host, _)) if host.contains(['.', ':']) || host == "localhost" => return name,
        _ => &name,
    };
    if path.contains('/') {
        format!("docker.io/{path}")
    } else {
        format!("docker.io/library/{path}")
    }
}

fn digest(image: &str) -> Option<&str> {
    image
        .split_once('@')
        .map(|(_, d)| d)
        .filter(|d| !d.is_empty())
}

/// The project's image producers and their known digests.
#[derive(Debug)]
pub struct Sources<'a> {
    pods: WorkloadPods<'a>,
    builds: BTreeMap<String, BTreeSet<&'a str>>,
    runs_read: bool,
    digests: BTreeSet<(&'a str, &'a str)>,
}

impl<'a> Sources<'a> {
    /// Index each (name, repository, latest image) and (Build, run digest) once.
    pub fn new(
        snapshot: &'a Snapshot,
        builds: impl IntoIterator<Item = (&'a str, &'a str, Option<&'a str>)>,
        runs: Option<impl IntoIterator<Item = (&'a str, &'a str)>>,
    ) -> Self {
        let mut sources = Self {
            pods: WorkloadPods::new(snapshot),
            builds: BTreeMap::new(),
            runs_read: runs.is_some(),
            digests: runs.into_iter().flatten().collect(),
        };
        for (name, repo, latest) in builds {
            sources
                .builds
                .entry(repository(repo))
                .or_default()
                .insert(name);
            if let Some(d) = latest.and_then(digest) {
                sources.digests.insert((name, d));
            }
        }
        sources
    }

    /// Resolve regular and init containers independently.
    #[must_use]
    pub fn resolve(&self, workload: Workload<'_>) -> BTreeMap<String, BuildSourceMatch> {
        let Some(spec) = workload.pod_spec() else {
            return BTreeMap::new();
        };
        let saved = choices(
            workload
                .meta()
                .annotations
                .as_ref()
                .and_then(|a| a.get(CHOICES))
                .map(String::as_str),
        );
        let mut matches = BTreeMap::new();
        for c in spec
            .containers
            .iter()
            .chain(spec.init_containers.iter().flatten())
        {
            let Some(image) = c.image.as_deref() else {
                continue;
            };
            let repo = repository(image);
            let Some(candidates) = self.builds.get(&repo) else {
                continue;
            };
            let choice = saved
                .get(&c.name)
                .and_then(|name| candidates.get(name.as_str()));
            let selected = choice
                .map(|name| (*name, BuildMatchReason::Choice))
                .or_else(|| {
                    if !self.runs_read && candidates.len() > 1 {
                        return None;
                    }
                    let d =
                        digest(image).or_else(|| self.running_digest(workload, &c.name, &repo))?;
                    let mut producers = candidates
                        .iter()
                        .copied()
                        .filter(|name| self.digests.contains(&(*name, d)));
                    let only = producers.next()?;
                    producers
                        .next()
                        .is_none()
                        .then_some((only, BuildMatchReason::Digest))
                })
                .or_else(|| {
                    candidates
                        .first()
                        .filter(|_| candidates.len() == 1)
                        .map(|name| (*name, BuildMatchReason::Repository))
                });
            matches.insert(
                c.name.clone(),
                BuildSourceMatch {
                    candidates: candidates.iter().map(|n| (*n).to_owned()).collect(),
                    build: selected.map(|(name, _)| name.to_owned()),
                    reason: selected.map(|(_, reason)| reason),
                },
            );
        }
        matches
    }

    // During a rollout, replicas can disagree about the image behind a tag.
    fn running_digest<'p>(
        &'p self,
        workload: Workload<'p>,
        container: &str,
        repo: &str,
    ) -> Option<&'p str> {
        let mut ids = self
            .pods
            .of(workload)
            .iter()
            .filter_map(|p| p.status.as_ref())
            .flat_map(|s| {
                s.container_statuses
                    .iter()
                    .chain(&s.init_container_statuses)
                    .flatten()
            })
            .filter(|s| s.name == container && repository(&s.image) == repo)
            .filter_map(|s| {
                digest(&s.image_id).or_else(|| {
                    s.image_id
                        .starts_with("sha256:")
                        .then_some(s.image_id.as_str())
                })
            });
        let first = ids.next()?;
        ids.all(|id| id == first).then_some(first)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_digest_identifies_a_real_image_even_with_the_pending_tag() {
        assert!(is_placeholder("registry:5000/web:pending"));
        assert!(!is_placeholder("registry:5000/web:pending@sha256:abcd"));
    }

    fn deployment(saved: Option<&str>) -> Snapshot {
        let mut deployment: k8s_openapi::api::apps::v1::Deployment =
            serde_json::from_value(json!({
                "metadata":{"name":"manual"},
                "spec":{"selector":{"matchLabels":{"app":"web"}},"template":{"spec":{
                    "containers":[{"name":"web","image":"nginx:prod@sha256:a"}],
                    "initContainers":[{"name":"seed","image":"index.docker.io/library/nginx:other"}]
                }}}
            }))
            .unwrap();
        if let Some(name) = saved {
            deployment.metadata.annotations = Some(BTreeMap::from([(
                CHOICES.into(),
                json!({"web":name}).to_string(),
            )]));
        }
        Snapshot {
            deployments: vec![deployment],
            ..Snapshot::default()
        }
    }

    #[test]
    fn a_kubectl_deployment_needs_no_label() {
        let snapshot = deployment(None);
        let workload = Workload::Deployment(&snapshot.deployments[0]);
        let one = Sources::new(&snapshot, [("stable", "docker.io/nginx", None)], Some([]));
        assert_eq!(
            one.resolve(workload)["web"].reason,
            Some(BuildMatchReason::Repository)
        );
        let none = Sources::new(
            &snapshot,
            [("other", "localhost:5000/nginx", None)],
            Some([]),
        );
        assert!(none.resolve(workload).is_empty());
    }

    #[test]
    fn a_digest_must_identify_one_build() {
        let snapshot = deployment(None);
        let workload = Workload::Deployment(&snapshot.deployments[0]);
        let builds = [
            ("stable", "nginx", Some("nginx:prod@sha256:a")),
            ("other", "nginx", None),
        ];
        let one = Sources::new(&snapshot, builds, Some([])).resolve(workload);
        assert_eq!(one["web"].reason, Some(BuildMatchReason::Digest));
        assert_eq!(one["web"].build.as_deref(), Some("stable"));
        assert_eq!(one["seed"].candidates, ["other", "stable"]);
        assert_eq!(one["seed"].build, None);
        let both = Sources::new(&snapshot, builds, Some([("other", "sha256:a")])).resolve(workload);
        assert_eq!(both["web"].build, None);
    }

    #[test]
    fn replicas_must_agree_about_a_tag() {
        let mut snapshot = deployment(None);
        snapshot.deployments[0].metadata.uid = Some("manual".into());
        snapshot.replica_sets.push(serde_json::from_value(json!({
            "name":"manual-rs","uid":"rs","ownerReferences":[{"apiVersion":"apps/v1","kind":"Deployment","name":"manual","uid":"manual","controller":true}]
        })).unwrap());
        let pod = |name: &str, id: &str| {
            serde_json::from_value(json!({
            "metadata":{"name":name,"ownerReferences":[{"apiVersion":"apps/v1","kind":"ReplicaSet","name":"manual-rs","uid":"rs","controller":true}]},
            "status":{"initContainerStatuses":[{"name":"seed","image":"nginx:other","imageID":id,"ready":true,"restartCount":0}]}
        })).unwrap()
        };
        let resolve = |snapshot: &Snapshot| {
            Sources::new(
                snapshot,
                [("a", "nginx", None), ("b", "nginx", None)],
                Some([("a", "sha256:a")]),
            )
            .resolve(Workload::Deployment(&snapshot.deployments[0]))
        };
        snapshot
            .pods
            .push(pod("one", "docker.io/library/nginx@sha256:a"));
        assert_eq!(resolve(&snapshot)["seed"].build.as_deref(), Some("a"));
        snapshot.pods.push(pod("two", "sha256:b"));
        assert_eq!(resolve(&snapshot)["seed"].build, None);
    }

    #[test]
    fn only_a_valid_choice_overrides_a_run() {
        for (choice, expected, reason) in [
            ("other", "other", BuildMatchReason::Choice),
            ("gone", "stable", BuildMatchReason::Digest),
            ("moved", "stable", BuildMatchReason::Digest),
        ] {
            let snapshot = deployment(Some(choice));
            let matches = Sources::new(
                &snapshot,
                [
                    ("stable", "nginx", None),
                    ("other", "docker.io/library/nginx", None),
                    ("moved", "acme/web", None),
                ],
                Some([("stable", "sha256:a")]),
            )
            .resolve(Workload::Deployment(&snapshot.deployments[0]));
            assert_eq!(matches["web"].build.as_deref(), Some(expected));
            assert_eq!(matches["web"].reason, Some(reason));
            assert_eq!(matches["seed"].build, None);
        }
    }
}
