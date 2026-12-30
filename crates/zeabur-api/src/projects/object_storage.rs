//! The object stores of a project, in its document (`GET /projects/{p}`) and in the plans that
//! delete one or revoke a key.
//!
//! They are the `Seaweed` objects of the `SeaweedFS` Operator, with their buckets, where to connect
//! and the Secret holding the access key (see `zeabur_modules::seaweedfs`), read as the person. An
//! operator whose API is not served is "not installed"; a refused read is named in `errors`. A
//! store that does not read as its kind is one row that says so. No Secret is read: the interface
//! reveals the keys, as the person, only when asked (`POST /projects/{p}/secrets/{name}/reveal`).

use futures_util::future::join_all;
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Status;
use zeabur_graph::Snapshot;
use zeabur_kube::{Cluster, ClusterError, DynamicObject};
use zeabur_modules::Read;
use zeabur_modules::seaweedfs::{self, Iam, ObjectStorage};

use crate::cluster::catalog::Current;
use crate::projects::databases::{WITHIN, read_one};
use crate::projects::members::Members;

/// A project's object storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectObjectStorage {
    /// The operator's module (`seaweedfs-operator`).
    pub module: String,
    /// Why its objects could not be read: `404 NotFound` when its API is not served, the refusal
    /// when the person may not read them. Absent when they were read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Status>,
    /// The catalogue component that installs the operator.
    pub component: Option<zeabur_catalog::ComponentRef>,
    /// The stores, by name.
    pub items: Vec<ObjectStorage>,
    /// What could not be read.
    pub errors: Vec<Status>,
}

/// The objects a store consists of, besides its `Seaweed`.
const PARTS: [&Read; 5] = [
    &seaweedfs::BUCKETS,
    &seaweedfs::CREDENTIALS,
    &seaweedfs::IDENTITIES,
    &seaweedfs::POLICIES,
    &seaweedfs::BINDINGS,
];

/// The operator's objects in a project. The parts are listed only when it has a store.
#[expect(
    clippy::disallowed_types,
    reason = "a module reads any kind through the generic list path"
)]
pub(crate) struct Listed {
    stores: Result<Vec<DynamicObject>, Status>,
    /// In the order of [`PARTS`]; empty where the list was refused.
    parts: [Vec<DynamicObject>; PARTS.len()],
    /// The lists that were refused.
    errors: Vec<Status>,
}

impl Listed {
    /// Each object with its kind.
    #[expect(
        clippy::disallowed_types,
        reason = "a module reads any kind through the generic list path"
    )]
    pub(crate) fn objects(&self) -> impl Iterator<Item = (&'static Read, &DynamicObject)> {
        let stores = self.stores.iter().flatten();
        let parts = PARTS.into_iter().zip(&self.parts);
        stores
            .map(|store| (&seaweedfs::SEAWEEDS, store))
            .chain(parts.flat_map(|(read, objects)| objects.iter().map(move |o| (read, o))))
    }

    /// Whether the project has the object `name` of `read`.
    pub(crate) fn has(&self, read: &Read, name: &str) -> bool {
        self.objects()
            .any(|(of, object)| of == read && object.metadata.name.as_deref() == Some(name))
    }

    /// The lists that were refused, as `<plural>.<group>`.
    pub(crate) fn unlisted(&self) -> impl Iterator<Item = String> {
        self.errors.iter().map(Status::resource)
    }

    /// The stores, by name, without their pods and claims.
    pub(crate) fn stores(&self, project: &str) -> Vec<ObjectStorage> {
        let [buckets, credentials, identities, policies, bindings] = &self.parts;
        let iam = Iam {
            identities,
            policies,
            bindings,
        };
        let mut stores: Vec<ObjectStorage> = self
            .stores
            .iter()
            .flatten()
            .map(|s| {
                let mut store = seaweedfs::object_storage(project, s, buckets, credentials, iam)
                    .unwrap_or_else(|error| ObjectStorage::unreadable(project, s, &error));
                store.without_lists(&self.errors);
                store
            })
            .collect();
        stores.sort_by(|a, b| a.name.cmp(&b.name));
        stores
    }
}

/// The object stores of `project`, read as the person.
///
/// # Errors
///
/// When kube-apiserver does not answer a read, or answers with an error other than a refusal.
pub(crate) async fn read(cluster: &dyn Cluster, project: &str) -> Result<Listed, ClusterError> {
    let (stores, mut errors) = read_one(cluster, &seaweedfs::SEAWEEDS, project).await?;
    let mut parts = [const { Vec::new() }; PARTS.len()];
    if stores.as_ref().is_ok_and(|stores| !stores.is_empty()) {
        let reads = join_all(PARTS.map(|read| read_one(cluster, read, project))).await;
        for (part, read) in parts.iter_mut().zip(reads) {
            match read?.0 {
                Ok(objects) => *part = objects,
                Err(refused) => errors.push(refused),
            }
        }
    }
    Ok(Listed {
        stores,
        parts,
        errors,
    })
}

/// [`read`] for the project document: one that fails or takes longer than [`WITHIN`] is an error of
/// the operator, so it does not keep the services back.
pub(crate) async fn list(cluster: &dyn Cluster, project: &str) -> Listed {
    let status = match tokio::time::timeout(WITHIN, read(cluster, project)).await {
        Ok(Ok(listed)) => return listed,
        Ok(Err(error)) => crate::views::status_of(error),
        Err(_elapsed) => super::databases::late(&seaweedfs::SEAWEEDS),
    };
    let request = seaweedfs::SEAWEEDS.resource().listed_in(Some(project));
    let status = crate::views::refused(request, status);
    Listed {
        stores: Err(status.clone()),
        parts: [const { Vec::new() }; PARTS.len()],
        errors: vec![status],
    }
}

impl ProjectObjectStorage {
    /// `listed`, with the pods and claims among `snapshot`'s that each store owns and the release
    /// of `catalog` that updates it.
    pub(crate) fn new(
        listed: Listed,
        catalog: &Current,
        project: &str,
        snapshot: &Snapshot,
    ) -> Self {
        let mut items = listed.stores(project);
        if !items.is_empty() {
            let members = Members::of_project(snapshot);
            for store in &mut items {
                let (pods, claims) = members.of(&store.object);
                store.pods = pods;
                store.claims = members.mounted_with(claims, seaweedfs::VOLUME_SERVER);
                store.patch_version = catalog
                    .store_patch
                    .as_ref()
                    .filter(|patch| patch.applies_to_store(store.image.as_deref()))
                    .map(|patch| patch.version.clone());
            }
        }
        Self {
            module: seaweedfs::MODULE.id.to_owned(),
            error: listed.stores.err(),
            component: crate::cluster::modules::component(&catalog.components, &seaweedfs::MODULE),
            items,
            errors: listed.errors,
        }
    }
}
