//! What an API token can do, as kube-apiserver answers it: one `SubjectAccessReview` per
//! [`TokenAct`] in each place a binding names the token's ServiceAccount
//! [k8s-authz]. The bindings say only where to ask and which of them Zeabur did not make, so a
//! role changed by hand is answered as it is now.
//!
//! [k8s-authz]: https://kubernetes.io/docs/reference/access-authn-authz/authorization/#checking-api-access

#![expect(
    clippy::disallowed_types,
    reason = "the bindings say where to ask; kube-apiserver says what is allowed"
)]

use std::collections::BTreeMap;

use axum::extract::State;
use futures_util::{StreamExt as _, TryStreamExt as _};
use serde::Serialize;
use utoipa::ToSchema;
use zeabur_core::problem::Denied;
use zeabur_kube::k8s_openapi::api::rbac::v1::{ClusterRoleBinding, RoleBinding, RoleRef, Subject};
use zeabur_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, Identity, ResourceRef};
use zeabur_model::ObjectReference;
use zeabur_plan::api_token::NAMESPACE;

use super::access::{BASELINE_ROLE, Holder, ProjectRole, REGISTRY_ROLE};
use super::tokens;
use crate::error::{ApiError, Problems, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// Reviews at once.
const CONCURRENCY: usize = 8;
/// The most namespaces asked about; the answer counts the rest.
const MOST_PLACES: usize = 50;
const RBAC: &str = "rbac.authorization.k8s.io/v1";

/// Something an API token may do, and the one request that stands for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TokenAct {
    /// See the services and their status: `list pods`.
    See,
    /// Deploy and change services: `patch deployments.apps`.
    Deploy,
    /// Read logs: `get pods/log`.
    ReadLogs,
    /// Read the values of Secrets: `get secrets`.
    ReadSecrets,
    /// Run commands in containers: `create pods/exec`.
    RunCommands,
    /// Give rights to others: `create rolebindings.rbac.authorization.k8s.io`.
    GiveRights,
}

impl TokenAct {
    const ALL: [Self; 6] = [
        Self::See,
        Self::Deploy,
        Self::ReadLogs,
        Self::ReadSecrets,
        Self::RunCommands,
        Self::GiveRights,
    ];

    fn request(self, namespace: Option<&str>) -> Denied {
        let (verb, group, resource) = match self {
            Self::See => ("list", "", "pods"),
            Self::Deploy => ("patch", "apps", "deployments"),
            Self::ReadLogs => ("get", "", "pods/log"),
            Self::ReadSecrets => ("get", "", "secrets"),
            Self::RunCommands => ("create", "", "pods/exec"),
            Self::GiveRights => ("create", "rbac.authorization.k8s.io", "rolebindings"),
        };
        Denied::new(verb, group, resource, namespace, None)
    }
}

/// What an API token can do now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TokenRightsView {
    /// Where it can do something: the whole cluster first, then each namespace by name.
    pub places: Vec<TokenPlace>,
    /// How many more namespaces have a binding for it and were not asked about.
    pub not_checked: usize,
}

/// What an API token can do in one place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TokenPlace {
    /// The namespace; absent for the whole cluster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// What it can do there. A namespace leaves out what it can do in the whole cluster.
    pub can: Vec<TokenAct>,
    /// The bindings there that give it rights and that Zeabur did not make, or that were changed
    /// since.
    pub outside: Vec<ObjectReference>,
}

/// What the token can do, from kube-apiserver. Only a person who may create a
/// `SubjectAccessReview` and list every RoleBinding gets an answer: an administrator.
#[utoipa::path(get, path = "/api/v1/members/tokens/{name}/rights", tag = "members",
    operation_id = "getTokenRights",
    params(("name" = String, Path, description = "The token's name")),
    responses((status = 200, body = TokenRightsView),
              Problems<403>,
              Problems<404>))]
pub(crate) async fn get(
    State(_state): State<AppState>,
    Person(cluster): Person,
    Path(name): Path<String>,
) -> Result<Json<TokenRightsView>, ApiError> {
    let cluster = cluster.as_ref();
    tokens::existing(cluster, &name).await?;
    let (everywhere, namespaced) = futures_util::join!(
        cluster.list::<ClusterRoleBinding>(None),
        cluster.list::<RoleBinding>(None),
    );
    let refused = |error, resource| {
        read_problem(
            error,
            &format!("the bindings of API token {name}"),
            ResourceRef::listed_in(&resource, None),
        )
    };
    let everywhere = everywhere.map_err(|e| refused(e, ResourceRef::of::<ClusterRoleBinding>()))?;
    let namespaced = namespaced.map_err(|e| refused(e, ResourceRef::of::<RoleBinding>()))?;

    let token = Account::new(&name);
    let mut found = BTreeMap::<Option<String>, Vec<ObjectReference>>::from([(None, Vec::new())]);
    for binding in &everywhere {
        let binding = Bound::cluster(binding);
        token.note(&mut found, &binding);
    }
    for binding in &namespaced {
        token.note(&mut found, &Bound::namespaced(binding));
    }
    let not_checked = found.len().saturating_sub(MOST_PLACES + 1);
    let mut places: Vec<TokenPlace> = futures_util::stream::iter(found)
        .take(MOST_PLACES + 1)
        .map(|(namespace, outside)| token.place(cluster, namespace, outside))
        .buffered(CONCURRENCY)
        .try_collect()
        .await
        .map_err(|error| {
            read_problem(
                error,
                &format!("what API token {name} can do"),
                Denied::new(
                    "create",
                    "authorization.k8s.io",
                    "subjectaccessreviews",
                    None,
                    None,
                ),
            )
        })?;
    let cluster_wide = places
        .first()
        .filter(|p| p.namespace.is_none())
        .map_or_default(|p| p.can.clone());
    for place in places.iter_mut().filter(|p| p.namespace.is_some()) {
        place.can.retain(|c| !cluster_wide.contains(c));
    }
    places.retain(|p| !p.can.is_empty() || !p.outside.is_empty());
    Ok(Json(TokenRightsView {
        places,
        not_checked,
    }))
}

/// A binding of either kind.
struct Bound<'a> {
    kind: &'static str,
    metadata: &'a ObjectMeta,
    role: &'a RoleRef,
    subjects: &'a [Subject],
}

impl<'a> Bound<'a> {
    fn cluster(binding: &'a ClusterRoleBinding) -> Self {
        Self {
            kind: "ClusterRoleBinding",
            metadata: &binding.metadata,
            role: &binding.role_ref,
            subjects: binding.subjects.as_deref().unwrap_or_default(),
        }
    }

    fn namespaced(binding: &'a RoleBinding) -> Self {
        Self {
            kind: "RoleBinding",
            metadata: &binding.metadata,
            role: &binding.role_ref,
            subjects: binding.subjects.as_deref().unwrap_or_default(),
        }
    }

    fn name(&self) -> &str {
        self.metadata.name.as_deref().unwrap_or_default()
    }

    fn namespace(&self) -> Option<&str> {
        self.metadata.namespace.as_deref().filter(|n| !n.is_empty())
    }
}

/// The token's ServiceAccount.
struct Account {
    holder: Holder,
    identity: Identity,
}

impl Account {
    fn new(name: &str) -> Self {
        Self {
            holder: Holder::token(name),
            // The name and groups kube-apiserver gives a ServiceAccount's token:
            // https://kubernetes.io/docs/reference/access-authn-authz/service-accounts-admin/#user-accounts-versus-service-accounts
            identity: Identity {
                username: format!("system:serviceaccount:{NAMESPACE}:{name}"),
                groups: vec![
                    "system:serviceaccounts".to_owned(),
                    format!("system:serviceaccounts:{NAMESPACE}"),
                    "system:authenticated".to_owned(),
                ],
                ..Identity::default()
            },
        }
    }

    /// Adds the place of `binding` to `found` when it is for this account, and the binding when
    /// it names the account and Zeabur did not make it.
    fn note(
        &self,
        found: &mut BTreeMap<Option<String>, Vec<ObjectReference>>,
        binding: &Bound<'_>,
    ) {
        let named = binding
            .subjects
            .iter()
            .any(|s| self.is(s, binding.namespace()));
        let grouped = binding
            .subjects
            .iter()
            .any(|s| s.kind == "Group" && self.identity.groups.contains(&s.name));
        if !named && !grouped {
            return;
        }
        let place = found
            .entry(binding.namespace().map(str::to_owned))
            .or_default();
        if named && !self.is_ours(binding) {
            place.push(ObjectReference::complete(
                RBAC,
                binding.kind,
                binding.namespace(),
                binding.name(),
            ));
        }
    }

    fn is(&self, subject: &Subject, namespace: Option<&str>) -> bool {
        match subject.kind.as_str() {
            "User" => subject.name == self.identity.username,
            "ServiceAccount" => {
                let namespace = subject.namespace.as_deref().or(namespace);
                namespace == Some(NAMESPACE) && self.holder == Holder::token(&subject.name)
            }
            _ => false,
        }
    }

    /// Whether `binding` is one Zeabur makes for the token, with a role it gives.
    fn is_ours(&self, binding: &Bound<'_>) -> bool {
        let role = binding.role;
        if role.kind != "ClusterRole" {
            return false;
        }
        if binding.name() == self.holder.registry_binding_name() {
            return role.name == REGISTRY_ROLE;
        }
        binding.name() == self.holder.binding_name()
            && match binding.namespace() {
                None => role.name == BASELINE_ROLE,
                Some(_) => ProjectRole::of_cluster_role(&role.name).is_some(),
            }
    }

    async fn place(
        &self,
        cluster: &dyn Cluster,
        namespace: Option<String>,
        outside: Vec<ObjectReference>,
    ) -> Result<TokenPlace, ClusterError> {
        let requests = TokenAct::ALL.map(|c| (c, c.request(namespace.as_deref())));
        let answers = futures_util::future::try_join_all(
            requests
                .iter()
                .map(|(_, request)| cluster.review_access_of(&self.identity, request)),
        )
        .await?;
        let can = requests
            .iter()
            .zip(answers)
            .filter_map(|((act, _), allowed)| allowed.then_some(*act))
            .collect();
        Ok(TokenPlace {
            namespace,
            can,
            outside,
        })
    }
}
