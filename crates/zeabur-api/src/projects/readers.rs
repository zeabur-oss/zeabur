//! The services that use a project's databases and object stores, for the project document and for
//! the plans that delete one.

use std::collections::{BTreeMap, BTreeSet};

use zeabur_graph::{Address, OwnerGraph, Snapshot, Source};
use zeabur_model::{Reader, Service, WorkloadKind, WorkloadRef, WorkloadSummary};
use zeabur_modules::seaweedfs::{self, ObjectStorage};

use super::databases::DatabaseSummary;

/// A project's services, as far as they can use a database or an object store.
pub(crate) struct Users<'a> {
    services: &'a [Service],
    /// The Jobs that ended: their pods read nothing any more.
    finished: BTreeSet<WorkloadRef>,
    /// The API group of the object each workload leads up to by its owners.
    roots: BTreeMap<WorkloadRef, String>,
}

/// A database or an object store that services use.
pub(crate) struct Root<'a> {
    /// The API group of its object. The workloads that its operator runs do not use it.
    group: &'a str,
    source: Source<'a>,
}

impl<'a> From<&'a DatabaseSummary> for Root<'a> {
    fn from(database: &'a DatabaseSummary) -> Self {
        let connection = &database.overview.connection;
        let app = database
            .overview
            .app
            .iter()
            .map(|app| app.secret_name.as_str());
        Self {
            group: &database.id.api_group,
            source: Source {
                secrets: app.chain([connection.secret_name.as_str()]).collect(),
                address: Address::of(&connection.host, connection.port),
            },
        }
    }
}

impl<'a> From<&'a ObjectStorage> for Root<'a> {
    fn from(store: &'a ObjectStorage) -> Self {
        Self {
            group: seaweedfs::SEAWEEDS.group,
            source: Source {
                secrets: store
                    .keys
                    .iter()
                    .filter_map(|k| k.secret.as_deref())
                    .collect(),
                address: Address::of(&store.gateway.host, store.gateway.port),
            },
        }
    }
}

impl<'a> Users<'a> {
    /// The users among `services`, the projection of `snapshot`.
    pub(crate) fn new(snapshot: &Snapshot, services: &'a [Service]) -> Self {
        let graph = OwnerGraph::new(snapshot);
        let roots = graph
            .nodes()
            .filter_map(|key| {
                let workload = WorkloadRef {
                    kind: WorkloadKind::parse(&key.kind)?,
                    name: key.name.clone(),
                };
                Some((workload, graph.root(key).group.clone()))
            })
            .collect();
        let finished = services
            .iter()
            .filter(|service| finished(&service.workload))
            .map(|service| WorkloadRef {
                kind: service.workload.kind,
                name: service.workload.name.clone(),
            })
            .collect();
        Self {
            services,
            finished,
            roots,
        }
    }

    /// The services that use each of `roots`, the databases and object stores of the project.
    pub(crate) fn of_each(&self, roots: &[Root<'_>]) -> Vec<Vec<Reader>> {
        roots
            .iter()
            .enumerate()
            .map(|(at, root)| {
                let others: Vec<Address<'_>> = roots
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != at)
                    .filter_map(|(_, other)| other.source.address)
                    .collect();
                self.of(root.group, &root.source, &others)
            })
            .collect()
    }

    /// The services that read the Secret `name`, which an operator of `group` makes.
    pub(crate) fn of_secret(&self, group: &str, name: &str) -> Vec<Reader> {
        let source = Source {
            secrets: vec![name],
            address: None,
        };
        self.of(group, &source, &[])
    }

    fn of(&self, group: &str, source: &Source<'_>, others: &[Address<'_>]) -> Vec<Reader> {
        let mut readers = zeabur_graph::readers(self.services, source, others);
        readers.retain(|reader| {
            !self.finished.contains(&reader.workload)
                && self
                    .roots
                    .get(&reader.workload)
                    .is_none_or(|of| of != group)
        });
        readers
    }
}

fn finished(workload: &WorkloadSummary) -> bool {
    workload.kind == WorkloadKind::Job
        && workload
            .conditions
            .iter()
            .any(|c| matches!(c.type_.as_str(), "Complete" | "Failed") && c.status == "True")
}
