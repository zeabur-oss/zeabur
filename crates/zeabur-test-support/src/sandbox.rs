//! A namespace on a disposable cluster for one test, with a person in it: the cluster tests'
//! setup (`crates/*/tests/kubernetes.rs`), written once.
//!
//! The person is a ServiceAccount, [`PERSON`], with a Role of the test's rules bound to it and a
//! token from the `TokenRequest` API [k8s-token-request]; Zeabur reads as them through a
//! [`UserClient`]. The cluster admin (the current kubeconfig context) only prepares objects and
//! reads them back.
//!
//! [k8s-token-request]: https://kubernetes.io/docs/reference/kubernetes-api/authentication-resources/token-request-v1/

use std::sync::Mutex;
use std::time::Duration;

use kube::api::{Api, DeleteParams, PostParams};
use kube::{Client, Config};
use serde::{Deserialize as _, Deserializer};
use zeabur_kube::k8s_openapi::api::authentication::v1::{TokenRequest, TokenRequestSpec};
use zeabur_kube::k8s_openapi::api::authorization::v1::{
    ResourceAttributes, SubjectAccessReview, SubjectAccessReviewSpec,
};
use zeabur_kube::k8s_openapi::api::core::v1::{ConfigMap, Namespace, ServiceAccount};
use zeabur_kube::k8s_openapi::api::rbac::v1::{
    ClusterRole, ClusterRoleBinding, PolicyRule, Role, RoleBinding, RoleRef, Subject,
};
use zeabur_kube::k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinition;
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{ClusterEndpoint, UserClient, UserToken};

use crate::wait::until;

/// The name of the person's ServiceAccount, Role and RoleBinding.
pub const PERSON: &str = "alice";

/// A namespace with a person in it; dropping it deletes the namespace (see [`Cleanup`]).
pub struct Sandbox {
    admin: Client,
    endpoint: ClusterEndpoint,
    namespace: String,
    token: String,
    user: UserClient,
    cleanup: Cleanup,
}

impl std::fmt::Debug for Sandbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sandbox")
            .field("namespace", &self.namespace)
            .finish_non_exhaustive()
    }
}

/// Waits until the namespace holds `kube-root-ca.crt`. Its publisher writes it a moment after the
/// namespace is created, and a `ResourceQuota` made before then never counts it.
#[expect(
    clippy::expect_used,
    reason = "a test cannot go on without its sandbox"
)]
async fn root_ca(admin: &Client, namespace: &str) {
    let config_maps = Api::<ConfigMap>::namespaced(admin.clone(), namespace);
    until("kube-root-ca.crt", Duration::from_secs(60), async || {
        config_maps
            .get_opt("kube-root-ca.crt")
            .await
            .expect("read kube-root-ca.crt")
            .ok_or("no such ConfigMap")
    })
    .await;
}

/// Waits until the RBAC authorizer allows the person the first of `rules`. It reads Roles and
/// RoleBindings from an informer cache, so a binding just created can take a moment to count, and a
/// test's first request would be refused meanwhile [k8s-rbac].
///
/// [k8s-rbac]: https://kubernetes.io/docs/reference/access-authn-authz/rbac/
#[expect(
    clippy::expect_used,
    reason = "a test cannot go on without its sandbox"
)]
async fn bound(admin: &Client, namespace: &str, rules: &[PolicyRule]) {
    let first = |values: Option<&Vec<String>>| values.and_then(|v| v.first()).cloned();
    let Some(rule) = rules.first() else {
        return;
    };
    let (Some(verb), Some(group), Some(resource)) = (
        first(Some(&rule.verbs)),
        first(rule.api_groups.as_ref()),
        first(rule.resources.as_ref()),
    ) else {
        return;
    };
    let (resource, subresource) = match resource.split_once('/') {
        Some((resource, sub)) => (resource.to_owned(), Some(sub.to_owned())),
        None => (resource, None),
    };
    let review = SubjectAccessReview {
        spec: SubjectAccessReviewSpec {
            user: Some(format!("system:serviceaccount:{namespace}:{PERSON}")),
            resource_attributes: Some(ResourceAttributes {
                namespace: Some(namespace.to_owned()),
                verb: Some(verb),
                group: Some(group),
                resource: Some(resource),
                subresource,
                ..ResourceAttributes::default()
            }),
            ..SubjectAccessReviewSpec::default()
        },
        ..SubjectAccessReview::default()
    };
    let reviews = Api::<SubjectAccessReview>::all(admin.clone());
    until(
        "the person's RoleBinding to count",
        Duration::from_secs(15),
        async || {
            let status = reviews
                .create(&PostParams::default(), &review)
                .await
                .expect("subject access review")
                .status
                .unwrap_or_default();
            if status.allowed {
                Ok(())
            } else {
                Err(status.reason.unwrap_or_else(|| "refused".to_owned()))
            }
        },
    )
    .await;
}

impl Sandbox {
    /// A new namespace whose person has a Role with `rules` (an array of RBAC `PolicyRule`s).
    /// `rules` is any serde input, a `json!` array for one: the test's own wire-shaped literal.
    ///
    /// # Panics
    ///
    /// When `rules` are not `PolicyRule`s, the cluster cannot be reached or it refuses the admin; a
    /// test cannot go on without its sandbox.
    #[expect(
        clippy::expect_used,
        reason = "a test cannot go on without its sandbox"
    )]
    pub async fn new<'de>(prefix: &str, rules: impl Deserializer<'de>) -> Self {
        let rules = Vec::<PolicyRule>::deserialize(rules).expect("RBAC policy rules");
        let config = Config::infer().await.expect("kubeconfig");
        let endpoint = ClusterEndpoint::from_config(config.clone());
        let admin = Client::try_from(config).expect("admin client");
        let namespace = format!(
            "{prefix}-{}",
            zeabur_core::crypto::random_token::<4>().expect("random")
        );
        // Before anything is created, so a failure halfway is cleaned up too.
        let cleanup = Cleanup {
            namespace: namespace.clone(),
            cluster_roles: Mutex::new(Vec::new()),
            crds: Mutex::new(Vec::new()),
        };
        let named = |name: &str| ObjectMeta {
            name: Some(name.to_owned()),
            ..ObjectMeta::default()
        };
        post(
            &Api::<Namespace>::all(admin.clone()),
            &Namespace {
                metadata: named(&namespace),
                ..Namespace::default()
            },
        )
        .await;
        let accounts = Api::<ServiceAccount>::namespaced(admin.clone(), &namespace);
        post(
            &accounts,
            &ServiceAccount {
                metadata: named(PERSON),
                ..ServiceAccount::default()
            },
        )
        .await;
        post(
            &Api::<Role>::namespaced(admin.clone(), &namespace),
            &Role {
                metadata: named(PERSON),
                rules: Some(rules.clone()),
            },
        )
        .await;
        post(
            &Api::<RoleBinding>::namespaced(admin.clone(), &namespace),
            &RoleBinding {
                metadata: named(PERSON),
                role_ref: RoleRef {
                    api_group: "rbac.authorization.k8s.io".to_owned(),
                    kind: "Role".to_owned(),
                    name: PERSON.to_owned(),
                },
                subjects: Some(vec![Subject {
                    kind: "ServiceAccount".to_owned(),
                    name: PERSON.to_owned(),
                    namespace: Some(namespace.clone()),
                    api_group: None,
                }]),
            },
        )
        .await;
        bound(&admin, &namespace, &rules).await;
        root_ca(&admin, &namespace).await;
        let request = TokenRequest {
            spec: TokenRequestSpec {
                audiences: vec![],
                expiration_seconds: Some(900),
                ..TokenRequestSpec::default()
            },
            ..TokenRequest::default()
        };
        let token = accounts
            .create_token_request(PERSON, &PostParams::default(), &request)
            .await
            .expect("token request")
            .status
            .expect("token")
            .token;
        let user = UserToken::new(token.as_str().into())
            .and_then(|token| UserClient::with_token(&endpoint, &token))
            .expect("user");
        Self {
            admin,
            endpoint,
            namespace,
            token,
            user,
            cleanup,
        }
    }

    /// The cluster admin's connection, which only prepares objects and reads them back.
    #[must_use]
    pub const fn admin(&self) -> &Client {
        &self.admin
    }

    /// Where kube-apiserver is, without a credential.
    #[must_use]
    pub const fn endpoint(&self) -> &ClusterEndpoint {
        &self.endpoint
    }

    /// The namespace: the prefix and eight random hex digits, so runs never collide.
    #[must_use]
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// The person's token.
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// The person.
    #[must_use]
    pub const fn user(&self) -> &UserClient {
        &self.user
    }

    /// Deletes the `ClusterRole` and `ClusterRoleBinding` called `name` with the sandbox.
    pub fn delete_cluster_role(&self, name: &str) {
        if let Ok(mut names) = self.cleanup.cluster_roles.lock() {
            names.push(name.to_owned());
        }
    }

    /// Deletes the `CustomResourceDefinition` called `name` with the sandbox, after its
    /// namespace.
    pub fn delete_crd(&self, name: &str) {
        if let Ok(mut names) = self.cleanup.crds.lock() {
            names.push(name.to_owned());
        }
    }

    /// An admin's handle on the namespace's objects of `K`.
    #[must_use]
    pub fn admin_api<K>(&self) -> Api<K>
    where
        K: kube::Resource<Scope = zeabur_kube::k8s_openapi::NamespaceResourceScope>,
        <K as kube::Resource>::DynamicType: Default,
    {
        Api::namespaced(self.admin.clone(), &self.namespace)
    }

    /// The person's handle on the namespace's objects of `K`, past Zeabur's port.
    #[must_use]
    pub fn user_api<K>(&self) -> Api<K>
    where
        K: kube::Resource<Scope = zeabur_kube::k8s_openapi::NamespaceResourceScope>,
        <K as kube::Resource>::DynamicType: Default,
    {
        Api::namespaced(self.user.kube().clone(), &self.namespace)
    }
}

/// Creates `object` through `api`. `object` is any serde input of `K`'s shape, as a test's
/// `json!` literal.
///
/// # Panics
///
/// When `object` is not an object of its kind or kube-apiserver refuses it.
#[expect(
    clippy::expect_used,
    reason = "a test cannot go on without its objects"
)]
pub async fn create<'de, K>(api: &Api<K>, object: impl Deserializer<'de>)
where
    K: kube::Resource
        + Clone
        + serde::de::DeserializeOwned
        + serde::Serialize
        + std::fmt::Debug
        + Send
        + Sync,
{
    post(api, &K::deserialize(object).expect("an object of its kind")).await;
}

#[expect(
    clippy::expect_used,
    reason = "a test cannot go on without its objects"
)]
async fn post<K>(api: &Api<K>, object: &K)
where
    K: kube::Resource
        + Clone
        + serde::de::DeserializeOwned
        + serde::Serialize
        + std::fmt::Debug
        + Send
        + Sync,
{
    api.create(&PostParams::default(), object)
        .await
        .expect("created");
}

/// Waits until a quota of the namespace refuses `object`, which is over it, with dry runs.
///
/// kube-apiserver admits against its own watch of the quotas, which can be behind the status that
/// a read of the quota returns.
///
/// # Panics
///
/// When `object` is not an object of its kind, or no quota refuses it within a minute.
#[expect(
    clippy::expect_used,
    reason = "a test cannot go on without its objects"
)]
pub async fn quota_refuses<'de, K>(api: &Api<K>, object: impl Deserializer<'de>)
where
    K: kube::Resource
        + Clone
        + serde::de::DeserializeOwned
        + serde::Serialize
        + std::fmt::Debug
        + Send
        + Sync,
{
    let object = K::deserialize(object).expect("an object of its kind");
    let dry_run = PostParams {
        dry_run: true,
        ..PostParams::default()
    };
    until("a quota's refusal", Duration::from_secs(60), async || {
        let answer = api.create(&dry_run, &object).await;
        if matches!(&answer, Err(kube::Error::Api(s)) if s.message.contains("exceeded quota")) {
            Ok(())
        } else {
            Err(format!("{answer:?}"))
        }
    })
    .await;
}

/// Deletes a sandbox's namespace, and the cluster-scoped objects it names, when dropped, also while
/// a failed assertion unwinds, so a failed run leaves nothing behind.
///
/// Rust has no async drop, so `drop` starts a thread with a runtime and a client of its own (a
/// client's connection belongs to the runtime that made it) and waits for the deletes to be sent,
/// for [`CLEANUP`] at most. What it could not delete is in the test's output; the test's result
/// stays its own.
#[derive(Debug)]
struct Cleanup {
    namespace: String,
    cluster_roles: Mutex<Vec<String>>,
    crds: Mutex<Vec<String>>,
}

/// How long the deletes of a sandbox may take.
const CLEANUP: Duration = Duration::from_secs(30);

impl Drop for Cleanup {
    #[expect(
        clippy::print_stderr,
        reason = "a drop cannot return its error, and the test's output is where it is read"
    )]
    fn drop(&mut self) {
        let namespace = std::mem::take(&mut self.namespace);
        let cluster_roles = self
            .cluster_roles
            .get_mut()
            .map_or_else(|_| Vec::new(), std::mem::take);
        let crds = self
            .crds
            .get_mut()
            .map_or_else(|_| Vec::new(), std::mem::take);
        let cleanup = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            runtime.block_on(async {
                tokio::time::timeout(CLEANUP, delete(&namespace, &cluster_roles, &crds))
                    .await
                    .unwrap_or_else(|_| Err(format!("{namespace}: not deleted in {CLEANUP:?}")))
            })
        });
        match cleanup.join() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => eprintln!("sandbox cleanup: {e}"),
            Err(_) => eprintln!("sandbox cleanup panicked"),
        }
    }
}

/// Sends every delete, whatever the others answer; the error names each that failed. An object
/// that is not there counts as deleted.
async fn delete(namespace: &str, cluster_roles: &[String], crds: &[String]) -> Result<(), String> {
    let admin = Client::try_default().await.map_err(|e| e.to_string())?;
    let bindings = Api::<ClusterRoleBinding>::all(admin.clone());
    let roles = Api::<ClusterRole>::all(admin.clone());
    let namespaces = Api::<Namespace>::all(admin.clone());
    let definitions = Api::<CustomResourceDefinition>::all(admin);
    let mut failed = Vec::new();
    for name in cluster_roles {
        failed.extend(delete_one(&bindings, name).await.err());
        failed.extend(delete_one(&roles, name).await.err());
    }
    failed.extend(delete_one(&namespaces, namespace).await.err());
    for name in crds {
        failed.extend(delete_one(&definitions, name).await.err());
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

async fn delete_one<K>(api: &Api<K>, name: &str) -> Result<(), String>
where
    K: Clone + serde::de::DeserializeOwned + std::fmt::Debug,
{
    match api.delete(name, &DeleteParams::background()).await {
        Ok(_) => Ok(()),
        Err(kube::Error::Api(status)) if status.is_not_found() => Ok(()),
        Err(e) => Err(format!("{name}: {e}")),
    }
}
