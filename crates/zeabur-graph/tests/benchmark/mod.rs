//! The service recovery benchmark over `fixtures/recovery`, shared by `tests/recovery.rs` and the
//! `recovery-bench` example.
//!
//! Three methods answer each case: `labels-only` groups objects by their recommended labels,
//! `controller-only` follows controller owner references, and `graph` is the projection
//! ([`zeabur_graph::relations`], the `HTTPRoute`s [`zeabur_graph::with_http_routes`] adds, each
//! workload's controller, and [`zeabur_graph::project`]'s connections). An object belongs to the
//! workloads an edge joins it to, except in `labels-only`, which gives no edges.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use serde::Deserialize;
use serde_json::Value;
use zeabur_graph::{OtherObject, Snapshot, project, relations, with_http_routes};
use zeabur_model::http_route::HttpRoute;
use zeabur_model::{RelationKind, WorkloadKind, WorkloadRef};

/// The kinds that are workloads: each is a service of its own.
pub(crate) const WORKLOADS: [&str; 5] =
    ["Deployment", "StatefulSet", "DaemonSet", "Job", "CronJob"];

/// How a workload is related to an object; see `fixtures/recovery/README.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum EdgeKind {
    Env,
    Volume,
    Claim,
    PullSecret,
    Selector,
    Route,
    Scale,
    Owner,
    ThroughOwner,
    Controller,
}

impl EdgeKind {
    const ALL: [Self; 10] = [
        Self::Env,
        Self::Volume,
        Self::Claim,
        Self::PullSecret,
        Self::Selector,
        Self::Route,
        Self::Scale,
        Self::Owner,
        Self::ThroughOwner,
        Self::Controller,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Env => "env",
            Self::Volume => "volume",
            Self::Claim => "claim",
            Self::PullSecret => "pull-secret",
            Self::Selector => "selector",
            Self::Route => "route",
            Self::Scale => "scale",
            Self::Owner => "owner",
            Self::ThroughOwner => "through-owner",
            Self::Controller => "controller",
        }
    }

    /// `None` for a relation from a declaration: the benchmark reads none.
    const fn of(kind: RelationKind) -> Option<Self> {
        Some(match kind {
            RelationKind::EnvReference | RelationKind::EnvImport => Self::Env,
            RelationKind::Volume => Self::Volume,
            RelationKind::ClaimTemplate => Self::Claim,
            RelationKind::ImagePullSecret => Self::PullSecret,
            RelationKind::Selector => Self::Selector,
            RelationKind::Route => Self::Route,
            RelationKind::ScaleTarget => Self::Scale,
            RelationKind::Owner => Self::Owner,
            RelationKind::ThroughOwner => Self::ThroughOwner,
            RelationKind::Declared => return None,
        })
    }
}

/// A workload, a type and an object, each object as `Kind/name`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct Edge {
    pub(crate) workload: String,
    pub(crate) kind: EdgeKind,
    pub(crate) object: String,
}

impl TryFrom<String> for Edge {
    type Error = String;

    fn try_from(line: String) -> Result<Self, String> {
        let [workload, kind, object] = words(&line)?;
        let kind = EdgeKind::ALL
            .into_iter()
            .find(|k| k.name() == kind)
            .ok_or_else(|| format!("unknown edge type in {line:?}"))?;
        Ok(Self {
            workload: workload.to_owned(),
            kind,
            object: object.to_owned(),
        })
    }
}

/// What supports a connection: a reference field, or only text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Evidence {
    Declared,
    Inferred,
}

impl Evidence {
    const ALL: [Self; 2] = [Self::Declared, Self::Inferred];

    const fn name(self) -> &'static str {
        match self {
            Self::Declared => "declared",
            Self::Inferred => "inferred",
        }
    }
}

/// One workload calling another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct Link {
    pub(crate) from: String,
    pub(crate) evidence: Evidence,
    pub(crate) to: String,
}

impl TryFrom<String> for Link {
    type Error = String;

    fn try_from(line: String) -> Result<Self, String> {
        let [from, evidence, to] = words(&line)?;
        let evidence = Evidence::ALL
            .into_iter()
            .find(|e| e.name() == evidence)
            .ok_or_else(|| format!("unknown evidence in {line:?}"))?;
        Ok(Self {
            from: from.to_owned(),
            evidence,
            to: to.to_owned(),
        })
    }
}

fn words(line: &str) -> Result<[&str; 3], String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    <[&str; 3]>::try_from(words)
        .map_err(|words| format!("expected three words in {line:?}, got {}", words.len()))
}

/// A case's hand-written answer.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Expected {
    pub(crate) services: BTreeMap<String, BTreeSet<String>>,
    #[serde(default)]
    pub(crate) shared: BTreeMap<String, BTreeSet<String>>,
    #[serde(default)]
    pub(crate) orphans: BTreeSet<String>,
    #[serde(default)]
    pub(crate) unknown: BTreeSet<String>,
    pub(crate) edges: BTreeSet<Edge>,
    #[serde(default)]
    pub(crate) connections: BTreeSet<Link>,
}

impl Expected {
    /// The workloads each decided object belongs to; unknown objects are left out.
    pub(crate) fn owners(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut owners: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (workload, members) in &self.services {
            for member in members {
                owners
                    .entry(member.clone())
                    .or_default()
                    .insert(workload.clone());
            }
        }
        for (object, workloads) in &self.shared {
            owners
                .entry(object.clone())
                .or_default()
                .extend(workloads.iter().cloned());
        }
        for orphan in &self.orphans {
            owners.entry(orphan.clone()).or_default();
        }
        owners
    }
}

/// One namespace and its answer.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Case {
    #[serde(skip)]
    pub(crate) id: String,
    #[expect(dead_code, reason = "for the person who reads or labels the case")]
    pub(crate) description: String,
    pub(crate) expected: Expected,
    pub(crate) objects: Vec<Value>,
}

/// An object's kind and metadata.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Object {
    pub(crate) api_version: String,
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) metadata: ObjectMeta,
}

impl Object {
    pub(crate) fn reference(&self) -> String {
        format!(
            "{}/{}",
            self.kind,
            self.metadata.name.as_deref().unwrap_or_default()
        )
    }

    pub(crate) fn is_workload(&self) -> bool {
        WORKLOADS.contains(&self.kind.as_str())
    }

    /// The controller owner reference, as `Kind/name`.
    fn controller(&self) -> Option<String> {
        self.metadata
            .owner_references
            .iter()
            .flatten()
            .find(|owner| owner.controller == Some(true))
            .map(|owner| format!("{}/{}", owner.kind, owner.name))
    }
}

impl Case {
    pub(crate) fn objects(&self) -> Result<Vec<Object>, String> {
        self.objects
            .iter()
            .map(|object| {
                serde_json::from_value(object.clone()).map_err(|e| format!("{}: {e}", self.id))
            })
            .collect()
    }

    /// The snapshot a reader would build: objects of kinds it has no list for by metadata.
    fn snapshot(&self) -> Result<Snapshot, String> {
        let mut snapshot = Snapshot {
            namespace: NAMESPACE.to_owned(),
            ..Snapshot::default()
        };
        for (value, object) in self.objects.iter().zip(self.objects()?) {
            let known = snapshot
                .insert(value.clone())
                .map_err(|e| format!("{}: {e}", self.id))?;
            if !known {
                snapshot.others.push(OtherObject {
                    api_version: object.api_version,
                    kind: object.kind,
                    metadata: object.metadata,
                });
            }
        }
        Ok(snapshot)
    }
}

/// The namespace of every case.
const NAMESPACE: &str = "shop";

/// Every case in `dir`, sorted by ID.
pub(crate) fn load(dir: &Path) -> Result<Vec<Case>, String> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "yaml"))
        .collect();
    files.sort();
    files
        .iter()
        .map(|file| {
            let text =
                std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
            let mut case: Case =
                serde_saphyr::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
            case.id = file
                .file_stem()
                .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
            Ok(case)
        })
        .collect()
}

/// One method's answer to one case.
#[derive(Debug, Default)]
pub(crate) struct Prediction {
    pub(crate) edges: BTreeSet<Edge>,
    /// Object → the workloads it belongs to. An object not listed belongs to none.
    pub(crate) owners: BTreeMap<String, BTreeSet<String>>,
    pub(crate) connections: BTreeSet<Link>,
}

impl Prediction {
    fn from_edges(edges: BTreeSet<Edge>, connections: BTreeSet<Link>) -> Self {
        let mut owners: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for edge in &edges {
            owners
                .entry(edge.object.clone())
                .or_default()
                .insert(edge.workload.clone());
        }
        Self {
            edges,
            owners,
            connections,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    LabelsOnly,
    ControllerOnly,
    Graph,
}

impl Method {
    pub(crate) const ALL: [Self; 3] = [Self::LabelsOnly, Self::ControllerOnly, Self::Graph];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::LabelsOnly => "labels-only",
            Self::ControllerOnly => "controller-only",
            Self::Graph => "graph",
        }
    }

    pub(crate) fn predict(self, case: &Case) -> Result<Prediction, String> {
        match self {
            Self::LabelsOnly => labels_only(case),
            Self::ControllerOnly => controller_only(case),
            Self::Graph => graph(case),
        }
    }
}

/// The recommended labels an object carries, or its `app` label when it has none of them.
fn identity(meta: &ObjectMeta) -> Option<Vec<(&str, &str)>> {
    let labels = meta.labels.as_ref()?;
    let recommended: Vec<(&str, &str)> = [
        "app.kubernetes.io/instance",
        "app.kubernetes.io/name",
        "app.kubernetes.io/component",
    ]
    .into_iter()
    .filter_map(|key| labels.get(key).map(|value| (key, value.as_str())))
    .collect();
    if !recommended.is_empty() {
        return Some(recommended);
    }
    labels.get("app").map(|value| vec![("app", value.as_str())])
}

/// An object belongs to the workloads whose labels are the same as its own.
fn labels_only(case: &Case) -> Result<Prediction, String> {
    let objects = case.objects()?;
    let workloads: Vec<(String, Vec<(&str, &str)>)> = objects
        .iter()
        .filter(|o| o.is_workload())
        .filter_map(|o| Some((o.reference(), identity(&o.metadata)?)))
        .collect();
    let mut owners = BTreeMap::new();
    for object in objects.iter().filter(|o| !o.is_workload()) {
        let Some(mine) = identity(&object.metadata) else {
            continue;
        };
        let matching: BTreeSet<String> = workloads
            .iter()
            .filter(|(_, theirs)| *theirs == mine)
            .map(|(workload, _)| workload.clone())
            .collect();
        if !matching.is_empty() {
            owners.insert(object.reference(), matching);
        }
    }
    Ok(Prediction {
        owners,
        ..Prediction::default()
    })
}

/// An object belongs to the workload up its controller chain (`owner`), or to a workload with the
/// same top controller (`through-owner`); a workload's controllers are `controller` edges.
fn controller_only(case: &Case) -> Result<Prediction, String> {
    let objects = case.objects()?;
    let parents: BTreeMap<String, String> = objects
        .iter()
        .filter_map(|o| Some((o.reference(), o.controller()?)))
        .collect();
    let chain = |start: &str| {
        let mut seen = vec![start.to_owned()];
        while let Some(parent) = seen.last().and_then(|last| parents.get(last)) {
            if seen.contains(parent) {
                break;
            }
            seen.push(parent.clone());
        }
        seen
    };
    let present: BTreeSet<String> = objects.iter().map(Object::reference).collect();
    let workloads: Vec<(String, Vec<String>)> = objects
        .iter()
        .filter(|o| o.is_workload())
        .map(|o| (o.reference(), chain(&o.reference())))
        .collect();
    let mut edges = BTreeSet::new();
    for (workload, ancestors) in &workloads {
        for ancestor in ancestors.iter().skip(1).filter(|a| present.contains(*a)) {
            edges.insert(edge(workload, EdgeKind::Controller, ancestor));
        }
    }
    for object in objects.iter().filter(|o| !o.is_workload()) {
        let reference = object.reference();
        let up = chain(&reference);
        for (workload, ancestors) in &workloads {
            if up.contains(workload) {
                edges.insert(edge(workload, EdgeKind::Owner, &reference));
            } else if up.len() > 1 && ancestors.len() > 1 && up.last() == ancestors.last() {
                edges.insert(edge(workload, EdgeKind::ThroughOwner, &reference));
            }
        }
    }
    Ok(Prediction::from_edges(edges, BTreeSet::new()))
}

fn edge(workload: &str, kind: EdgeKind, object: &str) -> Edge {
    Edge {
        workload: workload.to_owned(),
        kind,
        object: object.to_owned(),
    }
}

const fn workload_kind(kind: WorkloadKind) -> &'static str {
    match kind {
        WorkloadKind::CronJob => "CronJob",
        WorkloadKind::DaemonSet => "DaemonSet",
        WorkloadKind::Deployment => "Deployment",
        WorkloadKind::Job => "Job",
        WorkloadKind::StatefulSet => "StatefulSet",
    }
}

fn workload_ref(workload: &WorkloadRef) -> String {
    format!("{}/{}", workload_kind(workload.kind), workload.name)
}

/// The projection's answer.
fn graph(case: &Case) -> Result<Prediction, String> {
    let snapshot = case.snapshot()?;
    let mut edges: BTreeSet<Edge> = relations(&snapshot)
        .into_iter()
        .filter_map(|relation| {
            Some(Edge {
                workload: workload_ref(&relation.workload),
                kind: EdgeKind::of(relation.kind)?,
                object: format!("{}/{}", relation.object.kind, relation.object.name),
            })
        })
        .collect();
    let routes: Vec<HttpRoute> = case
        .objects
        .iter()
        .zip(case.objects()?)
        .filter(|(_, object)| object.kind == "HTTPRoute")
        .map(|(value, _)| {
            HttpRoute::from_value(value.clone()).map_err(|e| format!("{}: {e}", case.id))
        })
        .collect::<Result<_, _>>()?;
    let mut projected = project(&snapshot);
    with_http_routes(&mut projected, &routes, &snapshot.services);
    for service in &projected.services {
        let workload = format!(
            "{}/{}",
            workload_kind(service.workload.kind),
            service.workload.name
        );
        for route in &routes {
            let name = route.metadata.name.as_deref().unwrap_or_default();
            if service.route_names.iter().any(|r| r == name) {
                edges.insert(edge(
                    &workload,
                    EdgeKind::Route,
                    &format!("HTTPRoute/{name}"),
                ));
            }
        }
        for owner in service
            .workload
            .owner_references
            .iter()
            .filter(|owner| owner.controller == Some(true))
        {
            let reference = format!("{}/{}", owner.kind, owner.name);
            edges.insert(edge(&workload, EdgeKind::Controller, &reference));
        }
    }
    let connections = projected
        .connections
        .iter()
        .map(|connection| Link {
            from: workload_ref(&connection.from),
            evidence: if connection.inferred {
                Evidence::Inferred
            } else {
                Evidence::Declared
            },
            to: workload_ref(&connection.to),
        })
        .collect();
    Ok(Prediction::from_edges(edges, connections))
}

/// True and false positives and false negatives.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) hit: usize,
    pub(crate) extra: usize,
    pub(crate) missed: usize,
}

impl Counts {
    fn of<T: Ord>(expected: &BTreeSet<T>, predicted: &BTreeSet<T>) -> Self {
        let hit = expected.intersection(predicted).count();
        Self {
            hit,
            extra: predicted.len() - hit,
            missed: expected.len() - hit,
        }
    }

    const fn add(&mut self, other: Self) {
        self.hit += other.hit;
        self.extra += other.extra;
        self.missed += other.missed;
    }

    fn precision(self) -> Option<f64> {
        ratio(self.hit, self.hit + self.extra)
    }

    fn recall(self) -> Option<f64> {
        ratio(self.hit, self.hit + self.missed)
    }

    fn f1(self) -> Option<f64> {
        ratio(2 * self.hit, 2 * self.hit + self.extra + self.missed)
    }
}

fn ratio(part: usize, whole: usize) -> Option<f64> {
    let part = u32::try_from(part).ok()?;
    let whole = u32::try_from(whole).ok().filter(|w| *w > 0)?;
    Some(f64::from(part) / f64::from(whole))
}

/// How many of `total` were right.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Tally {
    pub(crate) right: usize,
    pub(crate) total: usize,
}

impl Tally {
    const fn count(&mut self, right: bool) {
        self.total += 1;
        if right {
            self.right += 1;
        }
    }

    const fn add(&mut self, other: Self) {
        self.right += other.right;
        self.total += other.total;
    }
}

/// Which part of the answer a mismatch is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Edge,
    Connection,
    Owners,
}

#[derive(Debug, Clone)]
pub(crate) struct Mismatch {
    pub(crate) case: String,
    pub(crate) part: Part,
    pub(crate) text: String,
}

/// A method's score over one case or many.
#[derive(Debug, Default)]
pub(crate) struct Score {
    pub(crate) edges: BTreeMap<EdgeKind, Counts>,
    /// Workload-object pairs, whatever the type.
    pub(crate) pairs: Counts,
    pub(crate) connections: BTreeMap<Evidence, Counts>,
    /// Services whose decided members, shared ones included, are exactly the expected ones.
    pub(crate) groups: Tally,
    /// Shared and orphan objects with exactly the expected owners.
    pub(crate) decisions: Tally,
    /// Decided objects under at least one workload, as placement coverage counts them.
    pub(crate) placed: Tally,
    /// Decided objects with exactly the expected owners.
    pub(crate) correct: Tally,
    pub(crate) unknown: usize,
    pub(crate) mismatches: Vec<Mismatch>,
}

impl Score {
    pub(crate) fn add(&mut self, other: Self) {
        for (kind, counts) in other.edges {
            self.edges.entry(kind).or_default().add(counts);
        }
        self.pairs.add(other.pairs);
        for (evidence, counts) in other.connections {
            self.connections.entry(evidence).or_default().add(counts);
        }
        self.groups.add(other.groups);
        self.decisions.add(other.decisions);
        self.placed.add(other.placed);
        self.correct.add(other.correct);
        self.unknown += other.unknown;
        self.mismatches.extend(other.mismatches);
    }
}

fn list(items: &BTreeSet<String>) -> String {
    if items.is_empty() {
        return "none".to_owned();
    }
    items.iter().cloned().collect::<Vec<_>>().join(", ")
}

/// Scores the typed edges and the workload-object pairs, leaving out unknown objects.
fn score_edges(case: &Case, prediction: &Prediction, out: &mut Score) {
    let decided = |edges: &BTreeSet<Edge>| -> BTreeSet<Edge> {
        edges
            .iter()
            .filter(|e| !case.expected.unknown.contains(&e.object))
            .cloned()
            .collect()
    };
    let (want_edges, got_edges) = (decided(&case.expected.edges), decided(&prediction.edges));
    for kind in EdgeKind::ALL {
        let of_kind = |edges: &BTreeSet<Edge>| -> BTreeSet<Edge> {
            edges.iter().filter(|e| e.kind == kind).cloned().collect()
        };
        let (want, got) = (of_kind(&want_edges), of_kind(&got_edges));
        out.edges.insert(kind, Counts::of(&want, &got));
        for missing in want.difference(&got) {
            out.mismatches.push(mismatch(
                case,
                Part::Edge,
                format!("missing edge {}", line(missing)),
            ));
        }
        for extra in got.difference(&want) {
            out.mismatches.push(mismatch(
                case,
                Part::Edge,
                format!("extra edge {}", line(extra)),
            ));
        }
    }
    let pairs = |edges: &BTreeSet<Edge>| -> BTreeSet<(String, String)> {
        edges
            .iter()
            .map(|e| (e.workload.clone(), e.object.clone()))
            .collect()
    };
    out.pairs = Counts::of(&pairs(&want_edges), &pairs(&got_edges));
}

fn mismatch(case: &Case, part: Part, text: String) -> Mismatch {
    Mismatch {
        case: case.id.clone(),
        part,
        text,
    }
}

/// Scores `prediction` against `case`'s answer.
pub(crate) fn score(case: &Case, prediction: &Prediction) -> Score {
    let expected = &case.expected;
    let mut out = Score {
        unknown: expected.unknown.len(),
        ..Score::default()
    };
    score_edges(case, prediction, &mut out);
    for evidence in Evidence::ALL {
        let of = |links: &BTreeSet<Link>| -> BTreeSet<Link> {
            links
                .iter()
                .filter(|l| l.evidence == evidence)
                .cloned()
                .collect()
        };
        let (want, got) = (of(&expected.connections), of(&prediction.connections));
        out.connections.insert(evidence, Counts::of(&want, &got));
        for missing in want.difference(&got) {
            out.mismatches.push(mismatch(
                case,
                Part::Connection,
                format!(
                    "missing connection {} {} {}",
                    missing.from,
                    evidence.name(),
                    missing.to
                ),
            ));
        }
        for extra in got.difference(&want) {
            out.mismatches.push(mismatch(
                case,
                Part::Connection,
                format!(
                    "extra connection {} {} {}",
                    extra.from,
                    evidence.name(),
                    extra.to
                ),
            ));
        }
    }
    let none = BTreeSet::new();
    let predicted = |object: &str| prediction.owners.get(object).unwrap_or(&none);
    let owners = expected.owners();
    for (object, want) in &owners {
        let got = predicted(object);
        out.placed.count(!got.is_empty());
        out.correct.count(got == want);
        if expected.shared.contains_key(object) || expected.orphans.contains(object) {
            out.decisions.count(got == want);
        }
        if got != want {
            out.mismatches.push(mismatch(
                case,
                Part::Owners,
                format!("{object}: expected under {}, got {}", list(want), list(got)),
            ));
        }
    }
    for workload in expected.services.keys() {
        let members = |owns: &dyn Fn(&str) -> bool| -> BTreeSet<&String> {
            owners.keys().filter(|object| owns(object)).collect()
        };
        let want = members(&|object| owners.get(object).is_some_and(|w| w.contains(workload)));
        let got = members(&|object| predicted(object).contains(workload));
        out.groups.count(got == want);
    }
    out
}

fn line(edge: &Edge) -> String {
    format!("{} {} {}", edge.workload, edge.kind.name(), edge.object)
}

/// Each method's score over `cases`.
pub(crate) fn scores(cases: &[Case]) -> Result<Vec<(Method, Score)>, String> {
    Method::ALL
        .into_iter()
        .map(|method| {
            let mut total = Score::default();
            for case in cases {
                total.add(score(case, &method.predict(case)?));
            }
            Ok((method, total))
        })
        .collect()
}

fn decimal(value: Option<f64>) -> String {
    value.map_or_else(|| "-".to_owned(), |v| format!("{v:.2}"))
}

fn prf(counts: Counts) -> String {
    format!(
        "{:>5} {:>5} {:>5}",
        decimal(counts.precision()),
        decimal(counts.recall()),
        decimal(counts.f1())
    )
}

fn tally(tally: Tally) -> String {
    format!("{:>17}", format!("{}/{}", tally.right, tally.total))
}

/// The report the `recovery-bench` example prints: a table per part, then the mismatches with
/// their case IDs (every part for `graph`, owners only for the others).
pub(crate) fn report(cases: &[Case]) -> Result<String, String> {
    let scores = scores(cases)?;
    render(cases.len(), &scores).map_err(|e| e.to_string())
}

/// A row of the services table: its name and what it reads from a score.
type Row = (&'static str, fn(&Score) -> Tally);

fn render(cases: usize, scores: &[(Method, Score)]) -> Result<String, std::fmt::Error> {
    let mut out = String::new();
    writeln!(out, "service recovery: {cases} cases\n")?;
    let mut header = format!("{:<22}", "");
    let mut columns = format!("{:<22}", "");
    for (method, _) in scores {
        write!(header, " {:>17}", method.name())?;
        write!(columns, " {:>5} {:>5} {:>5}", "P", "R", "F1")?;
    }
    writeln!(out, "declared edges\n{header}\n{columns}")?;
    for kind in EdgeKind::ALL {
        write!(out, "{:<22}", kind.name())?;
        for (_, score) in scores {
            let counts = score.edges.get(&kind).copied().unwrap_or_default();
            write!(out, " {}", prf(counts))?;
        }
        out.push('\n');
    }
    write!(out, "{:<22}", "any type")?;
    for (_, score) in scores {
        write!(out, " {}", prf(score.pairs))?;
    }
    writeln!(out, "\n\nconnections\n{header}\n{columns}")?;
    for evidence in Evidence::ALL {
        write!(out, "{:<22}", evidence.name())?;
        for (_, score) in scores {
            let counts = score
                .connections
                .get(&evidence)
                .copied()
                .unwrap_or_default();
            write!(out, " {}", prf(counts))?;
        }
        out.push('\n');
    }
    writeln!(out, "\nservices\n{header}")?;
    let rows: [Row; 4] = [
        ("exact service groups", |s| s.groups),
        ("shared/orphan right", |s| s.decisions),
        ("objects placed", |s| s.placed),
        ("objects right", |s| s.correct),
    ];
    for (name, of) in rows {
        write!(out, "{name:<22}")?;
        for (_, score) in scores {
            write!(out, " {}", tally(of(score)))?;
        }
        out.push('\n');
    }
    let unknown = scores.first().map_or(0, |(_, s)| s.unknown);
    writeln!(out, "{:<22} {unknown:>17}", "unknown (not scored)")?;
    for (method, score) in scores {
        let shown: Vec<&Mismatch> = score
            .mismatches
            .iter()
            .filter(|m| *method == Method::Graph || m.part == Part::Owners)
            .collect();
        writeln!(out, "\nmismatches: {} ({})", method.name(), shown.len())?;
        for mismatch in shown {
            writeln!(out, "  {}: {}", mismatch.case, mismatch.text)?;
        }
    }
    Ok(out)
}
