//! Whether a database or object store can be opened to the internet.
//!
//! An open port is a `LoadBalancer` copy of the Service the connection string uses, with that
//! Service's selector (`zeabur_plan`'s `public_port`). So a database can be opened only when that
//! selector alone leads to the member that takes writes:
//!
//! - CloudNativePG, MOCO and the Dragonfly Operator label the primary's pod and select by that
//!   label [cnpg-rw] [moco-primary] [df-master], so the copy follows a failover.
//! - mariadb-operator's `<name>-primary` selects one pod by name, which the operator rewrites on
//!   its own Service only [mdb-primary]. Percona's `<name>-<replset>` selects every member
//!   [psmdb-svc], and a replica set gives clients addresses that lead nowhere outside the cluster.
//!   With one member, neither matters.
//!
//! A database that lets someone in without a password is never offered.
//!
//! [cnpg-rw]: https://github.com/cloudnative-pg/cloudnative-pg/blob/v1.31.0/pkg/specs/services.go
//! [moco-primary]: https://github.com/cybozu-go/moco/blob/v0.39.0/controllers/mysqlcluster_controller.go
//! [df-master]: https://github.com/dragonflydb/dragonfly-operator/blob/v1.9.0/internal/resources/resources.go
//! [mdb-primary]: https://github.com/mariadb-operator/mariadb-operator/blob/v26.10.2/internal/controller/mariadb_controller.go
//! [psmdb-svc]: https://github.com/percona/percona-server-mongodb-operator/blob/v1.24.0/pkg/psmdb/service.go

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::databases::Connection;

/// Whether it can be opened to the internet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", tag = "type")]
#[schema(as = InternetAccess)]
pub enum Internet {
    /// It can, with a public port of this Service port.
    Offered(Opening),
    /// It cannot.
    Refused {
        /// Why not.
        reason: NotOffered,
    },
}

/// The Service port to open, and how a client outside connects to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = InternetOpening)]
pub struct Opening {
    /// The Service.
    pub service: String,
    /// Its port.
    pub port: u16,
    /// The options of a connection string from outside, in place of the ones inside.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<String>,
    /// A client that uses the connection string is encrypted, or refused. When `false`, the data
    /// may cross the internet readable.
    pub encrypted: bool,
}

/// Why it cannot be opened to the internet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = InternetNotOffered)]
pub enum NotOffered {
    /// Someone can get in without a password.
    NoPassword,
    /// It has several members, and one address does not lead to the one that takes writes.
    SeveralMembers,
    /// Another tool manages it, and Zeabur only shows it.
    Unmanaged,
    /// Its object does not read, so nothing says that a password protects it.
    Unread,
}

impl Internet {
    /// Refused because of `reason`.
    #[must_use]
    pub const fn refused(reason: NotOffered) -> Self {
        Self::Refused { reason }
    }

    /// Offered on the Service and port of `connection`.
    #[must_use]
    pub fn offered(connection: &Connection, options: Option<&str>, encrypted: bool) -> Self {
        connection
            .host
            .split('.')
            .next()
            .filter(|service| !service.is_empty())
            .map_or(Self::refused(NotOffered::Unread), |service| {
                Self::Offered(Opening {
                    service: service.to_owned(),
                    port: connection.port,
                    options: options.map(str::to_owned),
                    encrypted,
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::databases::{DatabaseProvider, Objects};

    /// The conclusion for the database `kind` of `api_version` with `spec`.
    fn internet(api_version: &str, kind: &str, spec: &serde_json::Value) -> Internet {
        let provider = DatabaseProvider::of(api_version, kind).unwrap();
        let object = serde_json::from_value(json!({
            "apiVersion": api_version, "kind": kind,
            "metadata": {"name": "db", "namespace": "shop"}, "spec": spec
        }))
        .unwrap();
        (provider.database)("shop", &object, &Objects::default())
            .unwrap()
            .internet
    }

    fn postgresql(rules: &serde_json::Value) -> Internet {
        internet(
            "postgresql.cnpg.io/v1",
            "Cluster",
            &json!({"instances": 3, "storage": {"size": "1Gi"}, "postgresql": {"pg_hba": rules}}),
        )
    }

    fn mongodb(size: i64, configuration: &str) -> Internet {
        internet(
            "psmdb.percona.com/v1",
            "PerconaServerMongoDB",
            &json!({"image": "m:8.0", "replsets": [
                {"name": "rs0", "size": size, "configuration": configuration}]}),
        )
    }

    fn mariadb(replicas: i64, more: &serde_json::Value) -> Internet {
        let mut spec = json!({"image": "mariadb:11.8", "replicas": replicas,
            "storage": {"size": "1Gi"}, "username": "app",
            "passwordSecretKeyRef": {"name": "db-app", "key": "password"}});
        spec.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        internet("k8s.mariadb.com/v1alpha1", "MariaDB", &spec)
    }

    fn encrypted(internet: &Internet) -> Option<bool> {
        match internet {
            Internet::Offered(opening) => Some(opening.encrypted),
            Internet::Refused { .. } => None,
        }
    }

    const NO_PASSWORD: Internet = Internet::refused(NotOffered::NoPassword);
    const SEVERAL: Internet = Internet::refused(NotOffered::SeveralMembers);

    #[test]
    fn postgresql_is_offered_encrypted_on_the_primarys_service() {
        assert_eq!(
            postgresql(&json!(["hostssl app app 10.0.0.0/8 scram-sha-256"])),
            Internet::Offered(Opening {
                service: "db-rw".to_owned(),
                port: 5432,
                options: Some("sslmode=require".to_owned()),
                encrypted: true,
            })
        );
    }

    #[test]
    fn a_database_that_may_let_someone_in_without_a_password_is_refused() {
        assert_eq!(
            postgresql(&json!(["host all all 0.0.0.0/0 trust"])),
            NO_PASSWORD
        );
        assert_eq!(
            postgresql(&json!(["host all all all \"trust\""])),
            NO_PASSWORD
        );
        assert_eq!(postgresql(&json!(["include rules.conf"])), NO_PASSWORD);
        assert_eq!(
            mongodb(1, "security:\n  authorization: disabled\n"),
            NO_PASSWORD
        );
        assert_eq!(
            mongodb(1, "security: {transitionToAuth: true}"),
            NO_PASSWORD
        );
        assert_eq!(
            mongodb(1, "security:\n  authorization: disabled # not enabled\n"),
            NO_PASSWORD
        );
        assert_eq!(mariadb(1, &json!({"rootEmptyPassword": true})), NO_PASSWORD);
        assert_eq!(
            mariadb(1, &json!({"myCnf": "[mariadb]\nskip-grant-tables\n"})),
            NO_PASSWORD
        );
        assert_eq!(
            mariadb(1, &json!({"passwordSecretKeyRef": null})),
            NO_PASSWORD
        );
        assert_eq!(
            internet(
                "dragonflydb.io/v1alpha1",
                "Dragonfly",
                &json!({"replicas": 1})
            ),
            NO_PASSWORD
        );
    }

    #[test]
    fn one_address_opens_only_a_database_whose_service_leads_to_the_primary() {
        assert_eq!(mongodb(3, ""), SEVERAL);
        assert_eq!(mariadb(3, &json!({})), SEVERAL);
        assert_eq!(encrypted(&mongodb(1, "")), Some(false));
        let mysql = internet(
            "moco.cybozu.com/v1beta2",
            "MySQLCluster",
            &json!({"replicas": 3,
                "podTemplate": {"spec": {"containers": [{"name": "mysqld", "image": "m:8.4"}]}},
                "volumeClaimTemplates": [{"metadata": {"name": "mysql-data"}, "spec": {}}]}),
        );
        assert_eq!(encrypted(&mysql), Some(false));
        let cache = internet(
            "dragonflydb.io/v1alpha1",
            "Dragonfly",
            &json!({"replicas": 2, "authentication": {
                "passwordFromSecret": {"name": "cache", "key": "password"}}}),
        );
        assert_eq!(encrypted(&cache), Some(false));
    }

    #[test]
    fn mariadb_is_encrypted_only_when_it_refuses_a_plain_connection() {
        assert_eq!(encrypted(&mariadb(1, &json!({}))), Some(false));
        assert_eq!(
            encrypted(&mariadb(1, &json!({"tls": {"enabled": true}}))),
            Some(false)
        );
        assert_eq!(
            encrypted(&mariadb(1, &json!({"tls": {"required": true}}))),
            Some(true)
        );
    }
}
