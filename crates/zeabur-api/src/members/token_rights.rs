//! Where an API token can do more or less than its roles in Zeabur say. kube-apiserver answers
//! what it can do, with a `SubjectAccessReview` per [`TokenAct`] in each place the token has a
//! role or a binding [k8s-authz]. The bindings say only where to ask, which role the list of
//! tokens shows there and which of them Zeabur did not make.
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

use super::access::{BASELINE_ROLE, Holder, ProjectRole, REGISTRY_ROLE, bindings_of, grants_of};
use super::tokens;
use crate::error::{ApiError, Problems, read_problem};
use crate::extract::{Json, Path};
use crate::handlers::{AppState, Person};

/// Places asked about at once, each with one review at a time.
const CONCURRENCY: usize = 8;
/// The most namespaces asked about; the answer counts the rest.
const MOST_PLACES: usize = 50;
const RBAC: &str = "rbac.authorization.k8s.io/v1";

/// Something an API token may do, and the requests of which any one lets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TokenAct {
    /// See the services and their status: `list pods`.
    See,
    /// Deploy and change services: `patch deployments.apps`.
    Deploy,
    /// Read logs: `get pods/log`.
    ReadLogs,
    /// Read the values of Secrets: `get`, `list` or `watch secrets`, which all return them.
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

    fn requests(self, namespace: Option<&str>) -> Vec<Denied> {
        let (verbs, group, resource): (&[&str], _, _) = match self {
            Self::See => (&["list"], "", "pods"),
            Self::Deploy => (&["patch"], "apps", "deployments"),
            Self::ReadLogs => (&["get"], "", "pods/log"),
            Self::ReadSecrets => (&["get", "list", "watch"], "", "secrets"),
            Self::RunCommands => (&["create"], "", "pods/exec"),
            Self::GiveRights => (&["create"], "rbac.authorization.k8s.io", "rolebindings"),
        };
        verbs
            .iter()
            .map(|verb| Denied::new(verb, group, resource, namespace, None))
            .collect()
    }

    /// What the chart's `ClusterRole` for `role` gives.
    const fn of_role(role: Option<ProjectRole>) -> &'static [Self] {
        match role {
            None => &[],
            Some(ProjectRole::Viewer) => &[Self::See],
            Some(ProjectRole::Developer) => &[
                Self::See,
                Self::Deploy,
                Self::ReadLogs,
                Self::ReadSecrets,
                Self::RunCommands,
            ],
        }
    }
}

/// Where an API token's rights differ from its roles in Zeabur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TokenRightsView {
    /// The places with a difference: the whole cluster first, then each namespace by name.
    pub places: Vec<TokenPlace>,
    /// How many more namespaces have a binding for it and were not asked about.
    pub not_checked: usize,
}

/// How an API token's rights in one place differ from its role there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TokenPlace {
    /// The namespace; absent for the whole cluster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// What it can do there that its role does not give. A namespace leaves out what it can do in
    /// the whole cluster.
    pub more: Vec<TokenAct>,
    /// What its role gives and it cannot do.
    pub missing: Vec<TokenAct>,
    /// The bindings there that give it rights and that Zeabur did not make, or that were changed
    /// since.
    pub outside: Vec<ObjectReference>,
    /// The bindings there for a group the token is in, when it can do more than its role gives.
    /// Those that every cluster has are left out.
    pub groups: Vec<ObjectReference>,
}

/// Where the token can do more or less than its roles say, from kube-apiserver. Only a person who
/// may create a `SubjectAccessReview` and list every RoleBinding gets an answer: an administrator.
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
    let mut found = BTreeMap::<Option<String>, Found>::from([(None, Found::default())]);
    // The roles the list of tokens shows, also where the binding no longer names the token.
    for grant in grants_of(&bindings_of(namespaced.clone()), &token.holder) {
        found.entry(Some(grant.project)).or_default().role = Some(grant.role);
    }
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
        .map(|(namespace, found)| token.place(cluster, namespace, found))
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
        .map_or_default(|p| p.more.clone());
    for place in places.iter_mut().filter(|p| p.namespace.is_some()) {
        place.more.retain(|c| !cluster_wide.contains(c));
    }
    for place in places.iter_mut().filter(|p| p.more.is_empty()) {
        place.groups.clear();
    }
    places.retain(|p| !p.more.is_empty() || !p.missing.is_empty() || !p.outside.is_empty());
    Ok(Json(TokenRightsView {
        places,
        not_checked,
    }))
}

/// What the bindings of one place say about the token.
#[derive(Default)]
struct Found {
    /// Its role there, as the list of tokens shows it.
    role: Option<ProjectRole>,
    outside: Vec<ObjectReference>,
    groups: Vec<ObjectReference>,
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

    fn reference(&self) -> ObjectReference {
        ObjectReference::complete(RBAC, self.kind, self.namespace(), self.name())
    }

    /// Whether kube-apiserver makes this binding in every cluster:
    /// <https://kubernetes.io/docs/reference/access-authn-authz/rbac/#default-roles-and-role-bindings>
    fn is_default(&self) -> bool {
        self.metadata.labels.as_ref().is_some_and(|labels| {
            labels
                .get("kubernetes.io/bootstrapping")
                .is_some_and(|value| value == "rbac-defaults")
        })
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
    fn note(&self, found: &mut BTreeMap<Option<String>, Found>, binding: &Bound<'_>) {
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
            place.outside.push(binding.reference());
        }
        if grouped && !binding.is_default() {
            place.groups.push(binding.reference());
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

    /// Whether `binding` is one Zeabur makes for the token.
    fn is_ours(&self, binding: &Bound<'_>) -> bool {
        let role = binding.role;
        if role.kind != "ClusterRole" {
            return false;
        }
        if binding.name() == self.holder.registry_binding_name() {
            return role.name == REGISTRY_ROLE;
        }
        match binding.namespace() {
            None => binding.name() == self.holder.binding_name() && role.name == BASELINE_ROLE,
            Some(_) => {
                ProjectRole::of(role).is_some()
                    && Holder::of(binding.metadata).as_ref() == Some(&self.holder)
            }
        }
    }

    /// Whether kube-apiserver allows any of `requests`.
    async fn may(
        &self,
        cluster: &dyn Cluster,
        requests: Vec<Denied>,
    ) -> Result<bool, ClusterError> {
        for request in &requests {
            if cluster.review_access_of(&self.identity, request).await? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn place(
        &self,
        cluster: &dyn Cluster,
        namespace: Option<String>,
        Found {
            role,
            outside,
            groups,
        }: Found,
    ) -> Result<TokenPlace, ClusterError> {
        let mut answers = Vec::with_capacity(TokenAct::ALL.len());
        for act in TokenAct::ALL {
            let requests = act.requests(namespace.as_deref());
            answers.push(self.may(cluster, requests).await?);
        }
        let given = TokenAct::of_role(role);
        let differs = |can: bool| {
            TokenAct::ALL
                .into_iter()
                .zip(&answers)
                .filter(|(act, allowed)| **allowed == can && given.contains(act) != can)
                .map(|(act, _)| act)
                .collect()
        };
        Ok(TokenPlace {
            namespace,
            more: differs(true),
            missing: differs(false),
            outside,
            groups,
        })
    }
}
