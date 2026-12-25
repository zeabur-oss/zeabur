//! Times the in-memory projection on two fixed, generated distributions.
//!
//! The namespaces come from `tests/generated`: each Deployment has its own ConfigMap, Secret, PVC,
//! Service and Ingress, and imports one ConfigMap they all share, so a case of `n` Deployments
//! holds `6n + 1` objects. In `one-to-one` a Service's selector matches its own Deployment only;
//! in `overlap` every Service's selector matches every Deployment, so the relations grow with the
//! square of the Deployments.
//!
//! `--pods` adds what a project that has run for a while holds: ten ReplicaSets and two running
//! pods for each Deployment, a CronJob with four Jobs for every fifth one, and a ConfigMap of 200
//! keys that 200 variables of the first Deployment read.
//!
//! The snapshot is built before timing; no API request or JSON parsing is timed. `attribution`
//! times [`zeabur_graph::attribution`], `project` times [`zeabur_graph::project`], which includes
//! the attribution, `place` times [`zeabur_graph::placement::place`], and `project + JSON` adds
//! serialising it with `serde_json` to a byte counter. Each is run once to warm up, then in 15
//! batches of enough runs to last about 50 ms; the table gives the median, fastest and slowest
//! batch per run.
//!
//! `JSON MiB` is the length of the project serialised with `serde_json`; the `services`,
//! `endpoints`, `routes` and `resources` MiB are the lengths of those lists alone.
//!
//! ```sh
//! cargo run --release -p zeabur-graph --example projection-bench               # every case
//! cargo run --release -p zeabur-graph --example projection-bench -- overlap:400 # one case
//! cargo run --release -p zeabur-graph --example projection-bench -- --pods one-to-one:50
//! cargo run --release -p zeabur-graph --example projection-bench -- --json DIR  # also writes
//!                                                     # each case's project, to compare outputs
//! ```

#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "example, not shipped"
)]
#![expect(
    clippy::print_stdout,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "a development tool that prints a table; fixed generated input and batch count"
)]

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use zeabur_graph::placement::{Input, LISTED_KINDS, place};
use zeabur_graph::{Snapshot, attribution, project, relations};
use zeabur_model::placement::KindRef;

#[path = "../tests/generated/mod.rs"]
mod generated;

use generated::{Distribution, snapshot};

/// The cases run when none is named.
const CASES: [(Distribution, usize); 5] = [
    (Distribution::OneToOne, 100),
    (Distribution::OneToOne, 400),
    (Distribution::OneToOne, 2_000),
    (Distribution::Overlap, 100),
    (Distribution::Overlap, 400),
];

const BATCHES: usize = 15;
const BATCH_TARGET: Duration = Duration::from_millis(50);

impl Distribution {
    const fn name(self) -> &'static str {
        match self {
            Self::OneToOne => "one-to-one",
            Self::Overlap => "overlap",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "one-to-one" => Some(Self::OneToOne),
            "overlap" => Some(Self::Overlap),
            _ => None,
        }
    }
}

/// Median, fastest and slowest time per run of `run`, over the batches.
fn time<T>(mut run: impl FnMut() -> T) -> [Duration; 3] {
    let start = Instant::now();
    drop(run());
    let once = start.elapsed().max(Duration::from_micros(1));
    let runs = u32::try_from(BATCH_TARGET.as_nanos() / once.as_nanos())
        .unwrap_or(u32::MAX)
        .max(1);
    let mut batches: Vec<Duration> = (0..BATCHES)
        .map(|_| {
            let start = Instant::now();
            for _ in 0..runs {
                drop(run());
            }
            start.elapsed() / runs
        })
        .collect();
    batches.sort();
    [batches[BATCHES / 2], batches[0], batches[BATCHES - 1]]
}

/// Counts the bytes written to it, so a large project is measured without being held in memory.
#[derive(Default)]
struct Counter(usize);

impl std::io::Write for Counter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The length of `value` serialised as JSON, in MiB.
fn mib(value: &impl serde::Serialize) -> String {
    let mut counter = Counter::default();
    serde_json::to_writer(&mut counter, value).expect("a serialisable project");
    #[expect(
        clippy::cast_precision_loss,
        reason = "a size printed with one decimal place"
    )]
    let size = counter.0 as f64 / 1_048_576.0;
    format!("{size:.1}")
}

/// Adds what `--pods` promises to a generated `snapshot`, and tells how many objects that is.
fn add_pods(snapshot: &mut Snapshot) -> Result<usize, serde_json::Error> {
    let owned = |name: String, api_version: &str, kind: &str, owner: &str| {
        json!({"name": name, "namespace": "bench", "uid": format!("uid-{name}"),
            "creationTimestamp": "2026-10-01T10:00:00Z",
            "ownerReferences": [{"apiVersion": api_version, "kind": kind, "name": owner,
                "uid": format!("uid-{owner}"), "controller": true}]})
    };
    let mut objects = Vec::new();
    for (i, deployment) in snapshot.deployments.iter_mut().enumerate() {
        let name = deployment.metadata.name.clone().unwrap_or_default();
        deployment.metadata.uid = Some(format!("uid-{name}"));
        for revision in 0..10 {
            objects.push(json!({"apiVersion": "apps/v1", "kind": "ReplicaSet",
                "metadata": owned(format!("{name}-{revision}"), "apps/v1", "Deployment", &name)}));
        }
        for replica in 0..2 {
            objects.push(json!({"apiVersion": "v1", "kind": "Pod",
                "metadata": owned(format!("{name}-9-{replica}"), "apps/v1", "ReplicaSet",
                    &format!("{name}-9")),
                "spec": {"containers": [{"name": "app"}]},
                "status": {"phase": "Running", "startTime": "2026-10-01T10:00:00Z"}}));
        }
        if i % 5 == 0 {
            let cron_job = format!("{name}-cron");
            objects.push(json!({"apiVersion": "batch/v1", "kind": "CronJob",
                "metadata": {"name": cron_job, "namespace": "bench",
                    "uid": format!("uid-{cron_job}")}}));
            for run in 0..4 {
                objects.push(json!({"apiVersion": "batch/v1", "kind": "Job",
                    "metadata": owned(format!("{cron_job}-{run}"), "batch/v1", "CronJob",
                        &cron_job)}));
            }
        }
    }
    let keys: Vec<String> = (0..200).map(|i| format!("KEY_{i}")).collect();
    let fields: BTreeMap<String, Value> = keys
        .iter()
        .map(|key| (format!("f:{key}"), json!({})))
        .collect();
    objects.push(json!({"apiVersion": "v1", "kind": "ConfigMap",
        "metadata": {"name": "settings", "namespace": "bench", "managedFields": [
            {"manager": "zeabur", "operation": "Apply", "time": "2026-10-02T10:00:00Z",
                "fieldsV1": {"f:data": fields}}]},
        "data": keys.iter().map(|key| (key.clone(), "x")).collect::<BTreeMap<_, _>>()}));
    let container = snapshot
        .deployments
        .first_mut()
        .and_then(|deployment| deployment.spec.as_mut()?.template.spec.as_mut())
        .and_then(|spec| spec.containers.first_mut())
        .expect("a generated Deployment");
    container.env =
        Some(serde_json::from_value(json!(keys.iter().map(|key| json!(
        {"name": key, "valueFrom": {"configMapKeyRef": {"name": "settings", "key": key}}}
    )).collect::<Vec<_>>()))?);
    let added = objects.len();
    for object in objects {
        snapshot.insert(object)?;
    }
    Ok(added)
}

fn ms(duration: Duration) -> String {
    format!("{:.2}", duration.as_secs_f64() * 1_000.0)
}

fn main() {
    let mut json_dir = None;
    let mut pods = false;
    let mut cases = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--json" {
            json_dir = Some(std::path::PathBuf::from(args.next().expect("--json DIR")));
            continue;
        }
        if arg == "--pods" {
            pods = true;
            continue;
        }
        let (distribution, size) = arg.split_once(':').expect("CASE is DISTRIBUTION:N");
        cases.push((
            Distribution::parse(distribution).expect("one-to-one or overlap"),
            size.parse().expect("a number of Deployments"),
        ));
    }
    if cases.is_empty() {
        cases = CASES.to_vec();
    }
    println!(
        "| distribution | deployments | objects | relations | attribution ms (min-max) | project ms (min-max) | place ms (min-max) | project + JSON ms | JSON MiB | services MiB | endpoints MiB | routes MiB | resources MiB |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    let read_kinds = LISTED_KINDS
        .iter()
        .map(|listed| KindRef::new(listed.group, listed.kind))
        .collect();
    for (distribution, deployments) in cases {
        let mut snapshot = snapshot(distribution, deployments).expect("valid objects");
        let mut objects = 6 * deployments + 1;
        if pods {
            objects += add_pods(&mut snapshot).expect("valid objects");
        }
        let relations = relations(&snapshot).len();
        let projected = project(&snapshot);
        let sizes = [
            mib(&projected),
            mib(&projected.services),
            mib(&projected.endpoints),
            mib(&projected.routes),
            mib(&projected.resources),
        ];
        if let Some(dir) = &json_dir {
            let path = dir.join(format!("{}-{deployments}.json", distribution.name()));
            let text = serde_json::to_vec(&projected).expect("a serialisable project");
            std::fs::write(&path, text).expect("a writable --json directory");
        }
        drop(projected);
        let [a_median, a_min, a_max] = time(|| attribution(&snapshot));
        let [p_median, p_min, p_max] = time(|| project(&snapshot));
        let [l_median, l_min, l_max] = time(|| {
            place(&Input {
                snapshot: &snapshot,
                http_routes: &[],
                declarations: &[],
                read_kinds: &read_kinds,
            })
        });
        let [j_median, _, _] = time(|| {
            let mut counter = Counter::default();
            serde_json::to_writer(&mut counter, &project(&snapshot))
                .expect("a serialisable project");
            counter.0
        });
        println!(
            "| {} | {deployments} | {objects} | {relations} | {} ({}-{}) | {} ({}-{}) | {} ({}-{}) | {} | {} | {} | {} | {} | {} |",
            distribution.name(),
            ms(a_median),
            ms(a_min),
            ms(a_max),
            ms(p_median),
            ms(p_min),
            ms(p_max),
            ms(l_median),
            ms(l_min),
            ms(l_max),
            ms(j_median),
            sizes[0],
            sizes[1],
            sizes[2],
            sizes[3],
            sizes[4],
        );
    }
}
