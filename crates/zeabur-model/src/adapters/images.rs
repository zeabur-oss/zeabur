//! What a container image's name says about the software in it.
//!
//! Image names are a convention, not a contract: `postgres:16` and `bitnami/postgresql` are
//! PostgreSQL by name only. Zeabur uses the name for hints, never for a decision a person cannot
//! see and correct.

pub use crate::kernel::data_store::DataStore;

/// Repository names (the last path segment, without tag or digest) of widely used images for
/// data stores: databases, caches, queues and object stores, with the kind of each.
const DATA_STORES: &[(&str, DataStore)] = &[
    ("arangodb", DataStore::Other),
    ("cassandra", DataStore::Other),
    ("chroma", DataStore::Search),
    ("clickhouse", DataStore::Search),
    ("clickhouse-server", DataStore::Search),
    ("cockroach", DataStore::Postgres),
    ("couchbase", DataStore::Other),
    ("couchdb", DataStore::Other),
    ("cp-kafka", DataStore::Queue),
    ("dragonfly", DataStore::Redis),
    ("eclipse-mosquitto", DataStore::Queue),
    ("elasticsearch", DataStore::Search),
    ("emqx", DataStore::Queue),
    ("etcd", DataStore::Other),
    ("ferretdb", DataStore::Mongo),
    ("influxdb", DataStore::Other),
    ("kafka", DataStore::Queue),
    ("keydb", DataStore::Redis),
    ("kvrocks", DataStore::Redis),
    ("mariadb", DataStore::Mysql),
    ("mariadb-galera", DataStore::Mysql),
    ("meilisearch", DataStore::Search),
    ("memcached", DataStore::Redis),
    ("milvus", DataStore::Search),
    ("minio", DataStore::Other),
    ("mongo", DataStore::Mongo),
    ("mongodb", DataStore::Mongo),
    ("mongodb-community-server", DataStore::Mongo),
    ("mysql", DataStore::Mysql),
    ("mysql-server", DataStore::Mysql),
    ("nats", DataStore::Queue),
    ("neo4j", DataStore::Other),
    ("opensearch", DataStore::Search),
    ("paradedb", DataStore::Postgres),
    ("percona", DataStore::Mysql),
    ("percona-server", DataStore::Mysql),
    ("percona-server-mongodb", DataStore::Mongo),
    ("pgvector", DataStore::Postgres),
    ("postgis", DataStore::Postgres),
    ("postgres", DataStore::Postgres),
    ("postgresql", DataStore::Postgres),
    ("postgresql-repmgr", DataStore::Postgres),
    ("pulsar", DataStore::Queue),
    ("qdrant", DataStore::Search),
    ("questdb", DataStore::Other),
    ("rabbitmq", DataStore::Queue),
    ("redis", DataStore::Redis),
    ("redis-cluster", DataStore::Redis),
    ("redis-stack", DataStore::Redis),
    ("redis-stack-server", DataStore::Redis),
    ("redpanda", DataStore::Queue),
    ("rethinkdb", DataStore::Other),
    ("scylla", DataStore::Other),
    ("seaweedfs", DataStore::Other),
    ("solr", DataStore::Search),
    ("surrealdb", DataStore::Other),
    ("timescaledb", DataStore::Postgres),
    ("timescaledb-ha", DataStore::Postgres),
    ("typesense", DataStore::Search),
    ("valkey", DataStore::Redis),
    ("victoria-metrics", DataStore::Other),
    ("weaviate", DataStore::Search),
];

/// The repository name of `image`: its last path segment without tag or digest, so
/// `ghcr.io/acme/shop-api:2.1` is `shop-api`.
#[must_use]
pub fn repository_name(image: &str) -> &str {
    let last = image.rsplit('/').next().unwrap_or(image);
    last.split(['@', ':']).next().unwrap_or(last)
}

/// The repository of `image`: the reference without its tag and digest, so
/// `ghcr.io/acme/shop-api:2.1` is `ghcr.io/acme/shop-api`.
#[must_use]
pub fn repository(image: &str) -> &str {
    split(image).0
}

/// The tag of `image`, before any digest.
#[must_use]
pub fn tag(image: &str) -> Option<&str> {
    split(image).1
}

/// The repository and the tag of `image`. A colon with a `/` after it is a registry's port.
fn split(image: &str) -> (&str, Option<&str>) {
    let name = image.split_once('@').map_or(image, |(name, _)| name);
    match name.rsplit_once(':') {
        Some((repository, tag)) if !tag.contains('/') => (repository, Some(tag)),
        _ => (name, None),
    }
}

/// The kind of data store `image` is named like, if it is named like a well-known one.
#[must_use]
pub fn data_store_image(image: &str) -> Option<DataStore> {
    let name = repository_name(image);
    DATA_STORES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, kind)| *kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_name_drops_registry_tag_and_digest() {
        assert_eq!(repository_name("ghcr.io/acme/shop-api:2.1"), "shop-api");
        assert_eq!(repository_name("postgres"), "postgres");
        assert_eq!(repository_name("redis@sha256:abc"), "redis");
        assert_eq!(repository_name("localhost:5000/redis:7"), "redis");
    }

    #[test]
    fn data_store_images_are_recognised_by_name_only() {
        assert_eq!(data_store_image("postgres:16"), Some(DataStore::Postgres));
        assert_eq!(
            data_store_image("docker.io/bitnami/postgresql:16.2.0"),
            Some(DataStore::Postgres)
        );
        assert_eq!(data_store_image("valkey/valkey:8"), Some(DataStore::Redis));
        assert_eq!(
            data_store_image("docker.io/redis/redis-stack-server@sha256:798ab84d"),
            Some(DataStore::Redis)
        );
        assert_eq!(
            data_store_image("docker.dragonflydb.io/dragonflydb/dragonfly:v1.30"),
            Some(DataStore::Redis)
        );
        assert_eq!(
            data_store_image("timescale/timescaledb-ha:pg17"),
            Some(DataStore::Postgres)
        );
        assert_eq!(
            data_store_image("getmeili/meilisearch:v1.15"),
            Some(DataStore::Search)
        );
        assert_eq!(data_store_image("oliver006/redis_exporter:v1"), None);
        assert_eq!(data_store_image("mongo-express:1"), None);
        assert_eq!(
            data_store_image("clickhouse/clickhouse-server:25.8"),
            Some(DataStore::Search)
        );
        assert_eq!(data_store_image("couchdb:3"), Some(DataStore::Other));
        assert_eq!(data_store_image("ghcr.io/acme/postgres-exporter:1"), None);
        assert_eq!(data_store_image("nginx:1.27"), None);
    }

    #[test]
    fn every_known_image_is_listed_once() {
        for (index, (name, _)) in DATA_STORES.iter().enumerate() {
            assert!(
                DATA_STORES[index + 1..]
                    .iter()
                    .all(|(other, _)| other != name),
                "{name} is listed twice"
            );
        }
    }
}
