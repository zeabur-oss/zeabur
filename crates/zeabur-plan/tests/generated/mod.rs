//! Small projects whose objects share names, for `generated_projects.rs`.
//!
//! An object is its [`Id`], the owners its `ownerReferences` name, the label that says what it was
//! made for, and the objects its spec names. The JSON that Zeabur reads is written from these.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use proptest::prelude::*;
use proptest::strategy::Union;
use serde_json::{Value, from_value, json};
use zeabur_graph::{DeclaredObject, OwnerObject, Snapshot};
use zeabur_model::adapters::error_pages::MAINTENANCE_PORT;
use zeabur_model::http_route::HttpRoute;
use zeabur_plan::made::MadeReads;
use zeabur_plan::{Fetched, ResourceRef};

/// The names of a project. The first is the deleted object's, and most others have it too.
pub(crate) const NAMES: [&str; 3] = ["db", "db-replica", "web"];

/// Which of the objects that had one name an [`Id`] means: one that is gone, one that is there, or
/// the one that [`Project::replaced`] puts in its place.
const EARLIER: u8 = 1;
const PRESENT: u8 = 2;
const REPLACEMENT: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Deployment,
    StatefulSet,
    DaemonSet,
    CronJob,
    Job,
    Cluster,
    MySQLCluster,
    MariaDB,
    Seaweed,
    MaxScale,
    ReplicaSet,
    Pod,
    Service,
    Ingress,
    /// An Ingress with the maintenance page of another one.
    MaintenanceIngress,
    HTTPRoute,
    Certificate,
    ConfigMap,
    Secret,
    PersistentVolumeClaim,
    NetworkPolicy,
    ScheduledBackup,
    BackupPolicy,
    PhysicalBackup,
}

use Kind::*;

const WORKLOADS: [Kind; 5] = [Deployment, StatefulSet, DaemonSet, CronJob, Job];
const DATABASES: [Kind; 4] = [Cluster, MySQLCluster, MariaDB, Seaweed];

impl Kind {
    pub(crate) fn is_workload(self) -> bool {
        WORKLOADS.contains(&self)
    }

    /// A database or an object store.
    pub(crate) fn is_database(self) -> bool {
        DATABASES.contains(&self)
    }

    /// The kind as Kubernetes writes it.
    pub(crate) fn wire(self) -> String {
        match self {
            MaintenanceIngress => "Ingress".to_owned(),
            kind => format!("{kind:?}"),
        }
    }

    fn resource(self) -> (&'static str, &'static str) {
        match self {
            Deployment => ("apps/v1", "deployments"),
            StatefulSet => ("apps/v1", "statefulsets"),
            DaemonSet => ("apps/v1", "daemonsets"),
            ReplicaSet => ("apps/v1", "replicasets"),
            CronJob => ("batch/v1", "cronjobs"),
            Job => ("batch/v1", "jobs"),
            Cluster => ("postgresql.cnpg.io/v1", "clusters"),
            ScheduledBackup => ("postgresql.cnpg.io/v1", "scheduledbackups"),
            MySQLCluster => ("moco.cybozu.com/v1beta2", "mysqlclusters"),
            BackupPolicy => ("moco.cybozu.com/v1beta2", "backuppolicies"),
            MariaDB => ("k8s.mariadb.com/v1alpha1", "mariadbs"),
            MaxScale => ("k8s.mariadb.com/v1alpha1", "maxscales"),
            PhysicalBackup => ("k8s.mariadb.com/v1alpha1", "physicalbackups"),
            Seaweed => ("seaweed.seaweedfs.com/v1", "seaweeds"),
            Certificate => ("cert-manager.io/v1", "certificates"),
            Pod => ("v1", "pods"),
            Service => ("v1", "services"),
            ConfigMap => ("v1", "configmaps"),
            Secret => ("v1", "secrets"),
            PersistentVolumeClaim => ("v1", "persistentvolumeclaims"),
            Ingress | MaintenanceIngress => ("networking.k8s.io/v1", "ingresses"),
            NetworkPolicy => ("networking.k8s.io/v1", "networkpolicies"),
            HTTPRoute => ("gateway.networking.k8s.io/v1", "httproutes"),
        }
    }

    /// The kinds a snapshot does not hold: the owners among them are read apart.
    fn is_custom(self) -> bool {
        self.is_database()
            || matches!(
                self,
                MaxScale | Certificate | ScheduledBackup | BackupPolicy | PhysicalBackup
            )
    }

    /// The kinds whose controllers own an object of this kind.
    fn owners(self) -> &'static [Self] {
        match self {
            StatefulSet => &[MariaDB, MaxScale, Seaweed],
            Job => &[CronJob],
            MaxScale => &[MariaDB],
            ReplicaSet => &[Deployment],
            Pod => &[StatefulSet, ReplicaSet, DaemonSet, Job],
            Service => &[MySQLCluster, Cluster],
            MaintenanceIngress | Certificate => &[Ingress],
            ConfigMap => &[Deployment, MySQLCluster, CronJob],
            Secret => &[Cluster, Certificate, Deployment, MariaDB],
            PersistentVolumeClaim => &[StatefulSet, Cluster, MySQLCluster],
            Deployment | DaemonSet | CronJob | Cluster | MySQLCluster | MariaDB | Seaweed
            | Ingress | HTTPRoute | NetworkPolicy | ScheduledBackup | BackupPolicy
            | PhysicalBackup => &[],
        }
    }

    /// The kinds an object of this kind names in its spec. A [`Pod`] is the pods with a label.
    fn names(self) -> &'static [Self] {
        match self {
            Deployment | StatefulSet | DaemonSet | CronJob | Job | Pod => {
                &[Secret, ConfigMap, PersistentVolumeClaim]
            }
            Cluster | MySQLCluster | MariaDB | Seaweed | ScheduledBackup | BackupPolicy
            | PhysicalBackup => &[Secret],
            Service | NetworkPolicy => &[Pod],
            Ingress => &[Service, Secret],
            HTTPRoute => &[Service],
            MaintenanceIngress
            | MaxScale
            | ReplicaSet
            | Certificate
            | ConfigMap
            | Secret
            | PersistentVolumeClaim => &[],
        }
    }

    /// The name an object of this kind has for `app`.
    fn name(self, app: &str, ordinal: u8) -> String {
        match self {
            Pod => format!("{app}-{ordinal}"),
            PersistentVolumeClaim => format!("storage-{app}-{ordinal}"),
            NetworkPolicy => format!("{app}-egress-limit"),
            MaintenanceIngress => format!("{app}-maintenance"),
            ScheduledBackup | BackupPolicy | PhysicalBackup => format!("{app}-backups"),
            Secret if ordinal == 1 => format!("{app}-tls"),
            _ => app.to_owned(),
        }
    }
}

/// One object of all that ever had its name.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Id {
    pub(crate) kind: Kind,
    pub(crate) name: String,
    made: u8,
}

impl Id {
    fn uid(&self) -> String {
        format!("{:?}/{}/{}", self.kind, self.name, self.made)
    }

    fn reference(&self, controller: bool) -> Value {
        json!({"apiVersion": self.kind.resource().0, "kind": self.kind.wire(), "name": self.name,
               "uid": self.uid(), "controller": controller})
    }

    pub(crate) fn has_name(&self, (kind, name): &Name) -> bool {
        self.kind == *kind && self.name == *name
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.uid())
    }
}

pub(crate) type Name = (Kind, String);

/// The label Zeabur writes on what it makes, with the name of what it is for, or the annotation of
/// cert-manager.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Label {
    Service(String),
    Database(String),
    ObjectStorage(String),
    /// Made by Zeabur, for nothing it names.
    Zeabur,
    /// Filled by cert-manager for the Certificate of this name.
    CertManager(String),
}

impl Label {
    fn pair(&self) -> (&str, &str) {
        match self {
            Self::Service(name) => ("zeabur.com/service", name),
            Self::Database(name) => ("zeabur.com/database", name),
            Self::ObjectStorage(name) => ("zeabur.com/object-storage", name),
            Self::Zeabur => ("app.kubernetes.io/managed-by", "zeabur"),
            Self::CertManager(name) => ("cert-manager.io/certificate-name", name),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Object {
    pub(crate) id: Id,
    /// The label its pods or it, a pod, have.
    pub(crate) app: String,
    pub(crate) owners: Vec<Id>,
    pub(crate) label: Option<Label>,
    pub(crate) names: Vec<Name>,
}

impl fmt::Debug for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.id)?;
        if !self.owners.is_empty() {
            write!(f, " owned by {:?}", self.owners)?;
        }
        if let Some(label) = &self.label {
            write!(f, " made for {label:?}")?;
        }
        if !self.names.is_empty() {
            write!(f, " names {:?}", self.names)?;
        }
        Ok(())
    }
}

impl Object {
    fn json(&self) -> Value {
        let (api_version, _) = self.id.kind.resource();
        let owners = self.owners.iter().enumerate();
        let (annotations, mut labels): (BTreeMap<_, _>, BTreeMap<_, _>) = self
            .label
            .iter()
            .map(Label::pair)
            .partition(|(key, _)| key.starts_with("cert-manager.io/"));
        if self.id.kind == Pod {
            labels.insert("app", &self.app);
        }
        json!({
            "apiVersion": api_version,
            "kind": self.id.kind.wire(),
            "metadata": {
                "name": self.id.name, "namespace": "demo", "uid": self.id.uid(),
                "resourceVersion": "1", "labels": labels, "annotations": annotations,
                "ownerReferences": owners.map(|(i, o)| o.reference(i == 0)).collect::<Vec<_>>(),
            },
            "spec": self.spec(),
        })
    }

    fn named(&self, kind: Kind) -> impl Iterator<Item = &String> {
        self.names
            .iter()
            .filter(move |(k, _)| *k == kind)
            .map(|(_, name)| name)
    }

    fn spec(&self) -> Value {
        let app = json!({"app": self.app});
        let selected: BTreeMap<&str, &String> = self.named(Pod).map(|n| ("app", n)).collect();
        let backends = |port: Value| -> Vec<Value> {
            self.named(Service)
                .map(|name| {
                    json!({"path": "/", "pathType": "Prefix",
                           "backend": {"service": {"name": name, "port": port}}})
                })
                .collect()
        };
        match self.id.kind {
            Deployment | DaemonSet => json!({"selector": {"matchLabels": app},
                "template": self.template()}),
            StatefulSet => json!({"selector": {"matchLabels": app}, "serviceName": self.id.name,
                "replicas": 1, "template": self.template(),
                "volumeClaimTemplates": [{"metadata": {"name": "storage"}}]}),
            Job => json!({"template": self.template()}),
            CronJob => json!({"schedule": "0 0 * * *",
                "jobTemplate": {"spec": {"template": self.template()}}}),
            Pod => self.pod_spec(),
            Service => json!({"selector": selected, "ports": [{"port": 80}]}),
            NetworkPolicy => json!({"podSelector": {"matchLabels": selected},
                "policyTypes": ["Egress"]}),
            Ingress => json!({
                "rules": [{"http": {"paths": backends(json!({"number": 80}))}}],
                "tls": self.named(Secret).map(|s| json!({"secretName": s})).collect::<Vec<_>>()}),
            MaintenanceIngress => json!({"rules": [{"host": "example.test", "http": {"paths": [
                {"path": "/", "pathType": "Prefix", "backend": {"service":
                    {"name": "error-pages", "port": {"name": MAINTENANCE_PORT}}}}]}}]}),
            HTTPRoute => json!({"rules": [{"backendRefs": self.named(Service)
                .map(|s| json!({"name": s, "port": 80})).collect::<Vec<_>>()}]}),
            _ => json!({"secrets": self.named(Secret)
                .map(|s| json!({"secretName": s})).collect::<Vec<_>>()}),
        }
    }

    fn template(&self) -> Value {
        json!({"metadata": {"labels": {"app": self.app}}, "spec": self.pod_spec()})
    }

    fn pod_spec(&self) -> Value {
        let secrets = self
            .named(Secret)
            .map(|s| json!({"secretRef": {"name": s}}));
        let maps = self
            .named(ConfigMap)
            .map(|c| json!({"configMapRef": {"name": c}}));
        let volumes = self
            .named(PersistentVolumeClaim)
            .map(|c| json!({"name": c, "persistentVolumeClaim": {"claimName": c}}));
        json!({
            "containers": [{"name": "app", "image": "example/app:1",
                            "envFrom": secrets.chain(maps).collect::<Vec<_>>()}],
            "volumes": volumes.collect::<Vec<_>>(),
        })
    }
}

/// A project, the object of it that a person deletes, and what they chose in the review; `None`
/// when they left the review as it was.
#[derive(Clone)]
pub(crate) struct Project {
    pub(crate) deleted: Id,
    pub(crate) chosen: Option<Vec<Name>>,
    pub(crate) objects: Vec<Object>,
}

impl fmt::Debug for Project {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Project")
            .field("deleted", &self.deleted)
            .field("chosen", &format_args!("{:?}", self.chosen))
            .field("objects", &self.objects)
            .finish()
    }
}

/// What Zeabur reads of a [`Project`].
pub(crate) struct Read {
    pub(crate) snapshot: Snapshot,
    pub(crate) http_routes: Vec<HttpRoute>,
    pub(crate) objects: Vec<Fetched>,
    pub(crate) made: MadeReads,
}

impl Project {
    /// The object that has this id now.
    pub(crate) fn get(&self, id: &Id) -> Option<&Object> {
        self.objects.iter().find(|o| o.id == *id)
    }

    /// This project after the deleted object was deleted and made again: it has a new uid, and
    /// everything else is as it was.
    pub(crate) fn replaced(&self) -> Self {
        let mut project = self.clone();
        project.deleted.made = REPLACEMENT;
        for object in &mut project.objects {
            if object.id == self.deleted {
                object.id.made = REPLACEMENT;
            }
        }
        project
    }

    pub(crate) fn read(&self) -> Read {
        let mut snapshot = Snapshot {
            namespace: "demo".to_owned(),
            ..Snapshot::default()
        };
        let mut http_routes = Vec::new();
        let mut objects = Vec::new();
        for object in &self.objects {
            let json = object.json();
            objects.push(Fetched {
                resource: resource(object.id.kind),
                name: object.id.name.clone(),
                object: json.clone(),
            });
            if object.id.kind == HTTPRoute {
                http_routes.push(HttpRoute::from_value(json).unwrap());
            } else if object.id.kind.is_custom() {
                snapshot.declared.push(DeclaredObject {
                    api_version: object.id.kind.resource().0.to_owned(),
                    kind: object.id.kind.wire(),
                    resource: object.id.kind.resource().1.to_owned(),
                    metadata: from_value(json["metadata"].clone()).unwrap(),
                    object: json,
                    ..DeclaredObject::default()
                });
            } else if object.id.kind != NetworkPolicy {
                assert!(snapshot.insert(json).unwrap());
            }
        }
        snapshot.owners = self.owners();
        let of_kind = |wanted: fn(&Object) -> bool| {
            self.objects
                .iter()
                .zip(&objects)
                .filter(|(object, _)| wanted(object))
                .map(|(_, fetched)| fetched.clone())
                .collect()
        };
        let made = MadeReads {
            objects: of_kind(|o| {
                matches!(o.label, Some(Label::Database(_) | Label::ObjectStorage(_)))
            }),
            roots: of_kind(|o| o.id.kind.is_database()),
            unlisted: Vec::new(),
        };
        Read {
            snapshot,
            http_routes,
            objects,
            made,
        }
    }

    /// The owners of other kinds that the objects name. One that is gone is only what its
    /// dependents name.
    fn owners(&self) -> Vec<OwnerObject> {
        let named: BTreeSet<&Id> = self.objects.iter().flat_map(|o| &o.owners).collect();
        named
            .into_iter()
            .filter(|id| id.kind.is_custom())
            .map(|id| {
                let present = self.get(id);
                let metadata = present.map_or_else(
                    || json!({"name": id.name, "namespace": "demo", "uid": id.uid()}),
                    |object| object.json()["metadata"].clone(),
                );
                OwnerObject {
                    api_version: id.kind.resource().0.to_owned(),
                    kind: id.kind.wire(),
                    resource: id.kind.resource().1.to_owned(),
                    metadata: from_value(metadata).unwrap(),
                    status: present.map(|_| <_>::default()),
                }
            })
            .collect()
    }
}

pub(crate) fn resource(kind: Kind) -> ResourceRef {
    let (api_version, plural) = kind.resource();
    let (group, version) = api_version.split_once('/').unwrap_or(("", api_version));
    ResourceRef {
        group: group.to_owned(),
        version: version.to_owned(),
        resource: plural.to_owned(),
    }
}

fn app() -> impl Strategy<Value = &'static str> {
    prop_oneof![5 => Just(NAMES[0]), 3 => Just(NAMES[1]), 1 => Just(NAMES[2])]
}

fn one_of(kinds: &'static [Kind]) -> impl Strategy<Value = Kind> {
    prop::sample::select(kinds)
}

/// A name of one of `kinds`, whether an object has it or not.
fn name(kinds: &'static [Kind]) -> impl Strategy<Value = Name> {
    (one_of(kinds), app(), 0_u8..2).prop_map(|(kind, app, n)| {
        // What selects pods names their label.
        let name = if kind == Pod {
            app.to_owned()
        } else {
            kind.name(app, n)
        };
        (kind, name)
    })
}

fn list<T: fmt::Debug>(
    kinds: &'static [Kind],
    most: usize,
    of: impl Strategy<Value = T> + 'static,
) -> BoxedStrategy<Vec<T>> {
    let most = if kinds.is_empty() { 0 } else { most };
    prop::collection::vec(of, 0..=most).boxed()
}

fn owner(kinds: &'static [Kind]) -> BoxedStrategy<Id> {
    if kinds.is_empty() {
        // Never drawn: `list` is empty for these.
        return Just(Id {
            kind: Deployment,
            name: String::new(),
            made: EARLIER,
        })
        .boxed();
    }
    let made = prop_oneof![3 => Just(PRESENT), 1 => Just(EARLIER)];
    (one_of(kinds), app(), 0_u8..2, made)
        .prop_map(|(kind, app, n, made)| Id {
            kind,
            name: kind.name(app, n),
            made,
        })
        .boxed()
}

fn label(kind: Kind) -> BoxedStrategy<Option<Label>> {
    let names = |to: fn(String) -> Label| app().prop_map(move |app| to(app.to_owned()));
    let label = match kind {
        ScheduledBackup | BackupPolicy | PhysicalBackup => names(Label::Database).boxed(),
        Secret => prop_oneof![
            names(Label::Service),
            names(Label::Database),
            names(Label::ObjectStorage),
            names(|app| Label::CertManager(Secret.name(&app, 1)))
        ]
        .boxed(),
        Service | ConfigMap | Ingress | HTTPRoute | PersistentVolumeClaim => {
            names(Label::Service).boxed()
        }
        NetworkPolicy => Just(Label::Zeabur).boxed(),
        _ => return Just(None).boxed(),
    };
    prop::option::of(label).boxed()
}

fn object(kind: Kind) -> BoxedStrategy<Object> {
    let names: BoxedStrategy<Vec<Name>> = match kind {
        Service | NetworkPolicy => prop::collection::vec(name(kind.names()), 1).boxed(),
        Ingress | HTTPRoute => prop::collection::vec(name(kind.names()), 1..4).boxed(),
        _ if kind.names().is_empty() => Just(Vec::new()).boxed(),
        _ => list(kind.names(), 3, name(kind.names())),
    };
    // A pod, a ReplicaSet and a Job have the controller that made them and no other owner.
    let most = if matches!(kind, Pod | ReplicaSet | Job) {
        1
    } else {
        2
    };
    (
        app(),
        0_u8..2,
        list(kind.owners(), most, owner(kind.owners())),
        label(kind),
        names,
    )
        .prop_map(move |(app, n, mut owners, label, mut names)| {
            owners.dedup();
            names.sort();
            names.dedup();
            // A limit is named after the workload it is for.
            if kind == NetworkPolicy {
                names = vec![(Pod, app.to_owned())];
            }
            Object {
                id: Id {
                    kind,
                    name: kind.name(app, n),
                    made: PRESENT,
                },
                app: app.to_owned(),
                owners,
                label,
                names,
            }
        })
        .boxed()
}

/// A project of up to sixteen objects of `kinds`, around one of `deleted`.
fn around(deleted: &'static [Kind], kinds: &'static [Kind]) -> impl Strategy<Value = Project> {
    let root = Union::new(deleted.iter().map(|kind| object(*kind)));
    let others = Union::new(kinds.iter().map(|kind| object(*kind)));
    let chosen = name(&[
        PersistentVolumeClaim,
        Secret,
        ConfigMap,
        Service,
        Ingress,
        HTTPRoute,
    ]);
    (
        root,
        prop::collection::vec(others, 1..16),
        prop::option::of(prop::collection::vec(chosen, 0..5)),
    )
        .prop_map(|(mut root, others, chosen)| {
            NAMES[0].clone_into(&mut root.app);
            root.id.name = root.id.kind.name(NAMES[0], 0);
            let deleted = root.id.clone();
            let mut taken = BTreeSet::new();
            let objects = std::iter::once(root)
                .chain(others)
                .filter(|o| taken.insert(o.id.clone()))
                .collect();
            // The review of any other object has nothing to choose.
            let chooses = deleted.kind.is_workload() || matches!(deleted.kind, MariaDB | Seaweed);
            Project {
                chosen: chosen.filter(|_| chooses),
                deleted,
                objects,
            }
        })
}

/// `project`, at times with a domain as Zeabur adds one to its first service. Who made the
/// certificate that the route names is open.
fn with_domain(project: impl Strategy<Value = Project>) -> impl Strategy<Value = Project> {
    let app = NAMES[0];
    let made = move |kind: Kind, n: u8, label: Option<Label>, names: Vec<Name>| Object {
        id: Id {
            kind,
            name: kind.name(app, n),
            made: PRESENT,
        },
        app: app.to_owned(),
        owners: Vec::new(),
        label,
        names,
    };
    let certificate = prop::option::of(label(Secret));
    (project, certificate).prop_map(move |(mut project, certificate)| {
        let service = Some(Label::Service(app.to_owned()));
        let domain = certificate.into_iter().flat_map(|label| {
            let backend = (Service, app.to_owned());
            [
                made(Service, 0, service.clone(), vec![(Pod, app.to_owned())]),
                made(
                    Ingress,
                    0,
                    service.clone(),
                    vec![backend, (Secret, Secret.name(app, 1))],
                ),
                made(Secret, 1, label, Vec::new()),
            ]
        });
        for object in domain {
            if project.get(&object.id).is_none() {
                project.objects.push(object);
            }
        }
        project
    })
}

pub(crate) fn project() -> impl Strategy<Value = Project> {
    let service = around(
        &[Deployment, StatefulSet, DaemonSet, CronJob, Job],
        &[
            Deployment,
            StatefulSet,
            StatefulSet,
            CronJob,
            Job,
            ReplicaSet,
            Pod,
            Service,
            ConfigMap,
            Secret,
            PersistentVolumeClaim,
            PersistentVolumeClaim,
            NetworkPolicy,
        ],
    );
    let routed = around(
        &[Deployment, StatefulSet, Service, Ingress],
        &[
            Deployment,
            StatefulSet,
            DaemonSet,
            Service,
            Service,
            Ingress,
            HTTPRoute,
            MaintenanceIngress,
            Certificate,
            Secret,
        ],
    );
    let database = around(
        &DATABASES,
        &[
            Cluster,
            Cluster,
            MySQLCluster,
            MySQLCluster,
            MariaDB,
            MariaDB,
            Seaweed,
            MaxScale,
            StatefulSet,
            StatefulSet,
            Pod,
            Secret,
            Secret,
            PersistentVolumeClaim,
            PersistentVolumeClaim,
            ScheduledBackup,
            ScheduledBackup,
            BackupPolicy,
            BackupPolicy,
            PhysicalBackup,
            PhysicalBackup,
            Deployment,
        ],
    );
    prop_oneof![service, with_domain(routed), database]
}
