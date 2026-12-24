//! Database operators: the kinds of their databases.

use serde::{Deserialize, Serialize};

/// A database engine an operator runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = StoreEngine))]
#[serde(rename_all = "lowercase")]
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

/// The engine of a database object of this API group and kind, such as a CloudNativePG
/// `Cluster`.
#[must_use]
pub fn database_engine(group: &str, kind: &str) -> Option<Engine> {
    DATABASE_OWNERS
        .iter()
        .find(|owner| owner.group == group && owner.kind == kind)
        .map(|owner| owner.engine)
}
