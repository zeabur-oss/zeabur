//! Database operators: the kinds of their databases, and their own controller Deployments.

use std::collections::BTreeMap;

use crate::adapters::group::{COMPONENT_LABEL, NAME_LABEL};
use crate::adapters::label;

/// A database engine an operator runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Engine {
    /// PostgreSQL.
    PostgreSql,
    /// MongoDB.
    MongoDb,
    /// MySQL.
    MySql,
    /// MariaDB.
    MariaDb,
    /// Dragonfly, a Redis-compatible store.
    Dragonfly,
    /// `SeaweedFS`, an S3-compatible object store.
    SeaweedFs,
}

impl Engine {
    /// The engine's name as people write it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PostgreSql => "PostgreSQL",
            Self::MongoDb => "MongoDB",
            Self::MySql => "MySQL",
            Self::MariaDb => "MariaDB",
            Self::Dragonfly => "Dragonfly",
            Self::SeaweedFs => "SeaweedFS",
        }
    }
}

/// A kind whose objects are databases.
struct DatabaseOwner {
    /// Its API group.
    group: &'static str,
    /// Its kind.
    kind: &'static str,
    engine: Engine,
}

const DATABASE_OWNERS: [DatabaseOwner; 10] = [
    DatabaseOwner {
        group: "postgresql.cnpg.io",
        kind: "Cluster",
        engine: Engine::PostgreSql,
    },
    DatabaseOwner {
        group: "upstream.pgv2.percona.com",
        kind: "PostgresCluster",
        engine: Engine::PostgreSql,
    },
    DatabaseOwner {
        group: "postgres-operator.crunchydata.com",
        kind: "PostgresCluster",
        engine: Engine::PostgreSql,
    },
    DatabaseOwner {
        group: "mongodbcommunity.mongodb.com",
        kind: "MongoDBCommunity",
        engine: Engine::MongoDb,
    },
    DatabaseOwner {
        group: "psmdb.percona.com",
        kind: "PerconaServerMongoDB",
        engine: Engine::MongoDb,
    },
    DatabaseOwner {
        group: "pxc.percona.com",
        kind: "PerconaXtraDBCluster",
        engine: Engine::MySql,
    },
    DatabaseOwner {
        group: "moco.cybozu.com",
        kind: "MySQLCluster",
        engine: Engine::MySql,
    },
    DatabaseOwner {
        group: "k8s.mariadb.com",
        kind: "MariaDB",
        engine: Engine::MariaDb,
    },
    DatabaseOwner {
        group: "dragonflydb.io",
        kind: "Dragonfly",
        engine: Engine::Dragonfly,
    },
    DatabaseOwner {
        group: "seaweed.seaweedfs.com",
        kind: "Seaweed",
        engine: Engine::SeaweedFs,
    },
];

/// Labels on the controller Deployments of known database operators, whose charts set no
/// component label on the Deployment.
const OPERATOR_LABELS: [&str; 2] = [
    "pgv2.percona.com/control-plane",
    "postgres-operator.crunchydata.com/control-plane",
];

/// `app.kubernetes.io/name` values of known database operators.
const OPERATOR_NAMES: [&str; 14] = [
    "cloudnative-pg",
    "plugin-barman-cloud",
    "psmdb-operator",
    "mongodb-kubernetes-operator",
    "percona-server-mongodb-operator",
    "percona-xtradb-cluster-operator",
    "pg-operator",
    "percona-postgresql-operator",
    "moco",
    "mariadb-operator",
    "mariadb-operator-webhook",
    "mariadb-operator-cert-controller",
    "dragonfly-operator",
    "seaweedfs-operator",
];

/// The engine of a database object of this API group and kind, such as a CloudNativePG
/// `Cluster`.
#[must_use]
pub fn database_engine(group: &str, kind: &str) -> Option<Engine> {
    DATABASE_OWNERS
        .iter()
        .find(|owner| owner.group == group && owner.kind == kind)
        .map(|owner| owner.engine)
}

/// Whether a Deployment with these labels, and these pod template labels, is an operator's
/// controller.
///
/// The pod template's component label counts only when the Deployment sets none itself: some
/// charts label only the pods.
#[must_use]
pub fn is_operator(
    labels: Option<&BTreeMap<String, String>>,
    pod_labels: Option<&BTreeMap<String, String>>,
) -> bool {
    OPERATOR_LABELS
        .iter()
        .any(|key| label(labels, key).is_some())
        || label(labels, NAME_LABEL).is_some_and(|name| OPERATOR_NAMES.contains(&name))
        || label(labels, COMPONENT_LABEL).map_or_else(
            || label(pod_labels, COMPONENT_LABEL) == Some("operator"),
            |component| component == "operator",
        )
}
