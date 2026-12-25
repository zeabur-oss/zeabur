//! The access keys of a store: what each may do and what revoking it deletes, by the names the
//! operator resolves.
//!
//! An `S3Identity` and an `S3Policy` have an IAM name, `spec.name` or their own, and a reference
//! that names no such object of the store is an IAM name itself [sw-names]. What the operator made
//! stays pinned to the names in its `status`. The oldest `S3Identity` or `S3Policy` of an IAM name
//! owns it, and the operator refuses the others [sw-names]. A user may do what the policies bound
//! to it say together.
//!
//! Deleting an `S3Credentials` deletes its key, unless its `reclaimPolicy` is `Retain` or another
//! `S3Credentials` has the same key [sw-credentials]. That stops the key, whatever else stays. The
//! binding, policy and identity go too only as Zeabur makes them, with the key's own name, and only
//! while no other object read here uses them.
//!
//! Only the project's objects are read: an object of another namespace may use the store through a
//! `ResourceReferenceGrant`.
//!
//! [sw-names]: https://github.com/seaweedfs/seaweedfs-operator/blob/seaweedfs-operator-0.2.2/internal/controller/iam_name_claim.go
//! [sw-credentials]: https://github.com/seaweedfs/seaweedfs-operator/blob/seaweedfs-operator-0.2.2/internal/controller/s3credentials_controller.go

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use zeabur_model::ObjectReference;

use super::crd::{self, ReclaimPolicy};
use super::{API_VERSION, Located, LocatedIam, name_of};
use crate::filled;

/// An access key of the store, from an `S3Credentials`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeaweedAccessKey)]
pub struct AccessKey {
    /// The `S3Credentials` object's name.
    pub name: String,
    /// The IAM user it belongs to.
    pub user: String,
    /// The access key ID, once the operator made it; it is not secret.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// `Pending`, `Ready`, `Failed` or `Terminating`, as the operator says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    /// The project's Secret that holds the key; absent when it is in another namespace.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    /// The Secret's key holding the access key ID.
    pub id_field: String,
    /// The Secret's key holding the secret access key.
    pub secret_field: String,
    /// The statements of every policy its user has, which the gateway alone decides by once a user
    /// has a policy; empty for a disabled user. Absent when the user has no policy, or when one is
    /// not an `S3Policy` of the project or says more than statements can.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statements: Option<Vec<PolicyStatement>>,
    /// Whether it can be revoked, and what that deletes.
    pub revocation: Revocation,
}

/// Whether deleting an access key's objects revokes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
#[schema(as = SeaweedKeyRevocation)]
pub enum Revocation {
    /// Yes: these go, in this order.
    Deletes {
        /// The `S3Credentials` first, which stops the key, then the binding, policy and identity
        /// of the same name that nothing else uses.
        objects: Vec<ObjectReference>,
    },
    /// No: its `reclaimPolicy` keeps the key in `SeaweedFS`.
    Retained,
    /// No: another `S3Credentials` has the same key.
    Shared {
        /// Its name.
        by: String,
    },
    /// Not known: an IAM object or bucket of the project does not read, and may use the same key.
    Unread,
}

/// One statement of a policy, in the AWS policy shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = SeaweedPolicyStatement)]
pub struct PolicyStatement {
    /// `Allow` or `Deny`.
    pub effect: String,
    /// S3 actions such as `s3:GetObject`, or `*` and `s3:*`.
    pub actions: Vec<String>,
    /// ARNs, or the operator's shorthand `<bucket>` and `<bucket>/*`, or `*`.
    pub resources: Vec<String>,
}

/// A raw policy document of statements that say no more than a [`PolicyStatement`].
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct Document {
    #[serde(default, rename = "Version")]
    _version: Option<String>,
    #[serde(default, rename = "Id")]
    _id: Option<String>,
    statement: OneOrMany<DocumentStatement>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct DocumentStatement {
    #[serde(default, rename = "Sid")]
    _sid: Option<String>,
    effect: crd::PolicyEffect,
    action: OneOrMany<String>,
    resource: OneOrMany<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

impl<T> OneOrMany<T> {
    fn into_vec(self) -> Vec<T> {
        match self {
            Self::One(one) => vec![one],
            Self::Many(many) => many,
        }
    }
}

const fn effect(effect: crd::PolicyEffect) -> &'static str {
    match effect {
        crd::PolicyEffect::Allow => "Allow",
        crd::PolicyEffect::Deny => "Deny",
    }
}

/// The statements of a policy, as the operator gives them to `SeaweedFS`: its raw document when it
/// has one. None for a policy the operator refuses, or a document that says more than statements.
fn statements(spec: &crd::PolicySpec) -> Option<Vec<PolicyStatement>> {
    let statements: Vec<PolicyStatement> = match filled(spec.policy_document.as_ref()) {
        Some(document) => serde_json::from_str::<Document>(&document)
            .ok()?
            .statement
            .into_vec()
            .into_iter()
            .map(|s| PolicyStatement {
                effect: effect(s.effect).to_owned(),
                actions: s.action.into_vec(),
                resources: s.resource.into_vec(),
            })
            .collect(),
        None => spec
            .statements
            .iter()
            .map(|s| PolicyStatement {
                effect: effect(s.effect).to_owned(),
                actions: s.actions.clone(),
                resources: s.resources.clone(),
            })
            .collect(),
    };
    // The operator writes shorthand resources out only in statements.
    let raw = filled(spec.policy_document.as_ref()).is_some();
    let says = |s: &PolicyStatement| {
        !s.actions.is_empty()
            && !s.resources.is_empty()
            && (!raw
                || s.resources
                    .iter()
                    .all(|r| r == "*" || r.starts_with("arn:")))
    };
    (!statements.is_empty() && statements.iter().all(says)).then_some(statements)
}

/// Whether what the object stands for goes with it.
const fn goes(policy: Option<ReclaimPolicy>) -> bool {
    matches!(policy, None | Some(ReclaimPolicy::Delete))
}

/// A binding as the operator resolves it: an IAM policy and the IAM users it is given to.
struct Bound<'a> {
    object: String,
    kind: &'a crd::S3PolicyBinding,
    policy: String,
    users: Vec<String>,
}

impl Bound<'_> {
    /// The IAM users the policy is still attached to; after a change of the subjects, the operator
    /// detaches them later.
    fn attached(&self) -> &[String] {
        self.kind
            .status
            .as_ref()
            .map_or(&[], |s| s.attached_subjects.as_slice())
    }

    fn reaches(&self, user: &str) -> bool {
        self.users.iter().chain(self.attached()).any(|u| u == user)
    }

    /// Whether it gives its policy to `user` and to no other user or bucket.
    fn only(&self, user: &str) -> bool {
        self.users.iter().chain(self.attached()).all(|u| u == user)
            && self
                .kind
                .spec
                .subjects
                .iter()
                .all(|s| s.kind == crd::SubjectKind::S3Identity)
            && self
                .kind
                .status
                .as_ref()
                .is_none_or(|s| s.attached_buckets.is_empty())
    }
}

/// The objects that decide the access to one store.
pub(super) struct Access<'a> {
    /// The project.
    pub namespace: &'a str,
    /// The `Seaweed`'s name.
    pub store: &'a str,
    /// The project's `S3Credentials` that read.
    pub credentials: &'a [Located<'a, crd::S3Credentials>],
    /// The project's other IAM objects that read.
    pub iam: &'a LocatedIam<'a>,
    /// The project's buckets that read.
    pub buckets: &'a [Located<'a, crd::Bucket>],
    /// One of these objects does not read: it may be this store's.
    pub unread: bool,
}

impl Access<'_> {
    /// The objects of `located` that belong to the store.
    fn own<'b, K>(
        &'b self,
        located: &'b [Located<'b, K>],
    ) -> impl Iterator<Item = &'b Located<'b, K>> {
        located
            .iter()
            .filter(|l| l.store.as_deref() == Some(self.store))
    }

    /// The IAM user an `identityRef` or a subject means.
    fn identity(&self, reference: &str) -> String {
        self.own(&self.iam.identities)
            .find(|i| i.object.metadata.name.as_deref() == Some(reference))
            .and_then(|i| filled(i.kind.spec.name.as_ref()))
            .unwrap_or_else(|| reference.to_owned())
    }

    /// The IAM policy a `policyRef` means.
    fn policy(&self, reference: &str) -> String {
        self.own(&self.iam.policies)
            .find(|p| p.object.metadata.name.as_deref() == Some(reference))
            .and_then(|p| filled(p.kind.spec.name.as_ref()))
            .unwrap_or_else(|| reference.to_owned())
    }

    /// The IAM user of an `S3Credentials`: the one its key was made for, once it was.
    fn user(&self, credentials: &crd::S3Credentials) -> String {
        let status = credentials.status.as_ref();
        let reference = &credentials.spec.identity_ref.name;
        filled(status.and_then(|s| s.identity_name.as_ref())).unwrap_or_else(|| {
            if filled(status.and_then(|s| s.access_key.as_ref())).is_some() {
                reference.clone()
            } else {
                self.identity(reference)
            }
        })
    }

    fn bindings(&self) -> Vec<Bound<'_>> {
        self.own(&self.iam.bindings)
            .map(|b| {
                let spec = &b.kind.spec;
                let status = b.kind.status.as_ref();
                let policy =
                    filled(status.and_then(|s| s.policy_name.as_ref())).unwrap_or_else(|| {
                        if status.is_some_and(|s| !s.attached_subjects.is_empty()) {
                            spec.policy_ref.name.clone()
                        } else {
                            self.policy(&spec.policy_ref.name)
                        }
                    });
                Bound {
                    object: name_of(b.object),
                    kind: &b.kind,
                    policy,
                    users: spec
                        .subjects
                        .iter()
                        .filter(|s| s.kind == crd::SubjectKind::S3Identity)
                        .map(|s| self.identity(&s.name))
                        .collect(),
                }
            })
            .collect()
    }

    /// The object that owns the IAM name `name`: the oldest one that is not being deleted.
    fn owner<'b, K>(
        &'b self,
        located: &'b [Located<'b, K>],
        named: impl Fn(&K) -> Option<&String>,
        name: &str,
    ) -> Option<&'b Located<'b, K>> {
        self.own(located)
            .filter(|l| l.object.metadata.deletion_timestamp.is_none())
            .filter(|l| iam_name(named(&l.kind), l) == name)
            .min_by_key(|l| {
                let meta = &l.object.metadata;
                (
                    meta.creation_timestamp.as_ref().map(|t| t.0),
                    meta.name.clone(),
                )
            })
    }

    /// The statements of the IAM policy `name`, from the `S3Policy` that owns it; none when the
    /// project has none, or when it was made under another name and no longer changes.
    fn statements(&self, name: &str) -> Option<Vec<PolicyStatement>> {
        let owner = self.owner(&self.iam.policies, |p| p.spec.name.as_ref(), name)?;
        let made = filled(
            owner
                .kind
                .status
                .as_ref()
                .and_then(|s| s.policy_name.as_ref()),
        );
        if made.is_some_and(|made| made != name) {
            return None;
        }
        statements(&owner.kind.spec)
    }

    /// What `user` may do, as [`AccessKey::statements`] says.
    fn allowed(&self, user: &str, bindings: &[Bound<'_>]) -> Option<Vec<PolicyStatement>> {
        if self.unread {
            return None;
        }
        if let Some(identity) = self.owner(&self.iam.identities, user_of, user) {
            // The operator refuses a rename and then applies nothing else of the object either.
            if iam_name(identity.kind.spec.name.as_ref(), identity) != user {
                return None;
            }
            if identity.kind.spec.disabled == Some(true) {
                return Some(Vec::new());
            }
        }
        let policies: Vec<&str> = bindings
            .iter()
            .filter(|b| b.users.iter().any(|u| u == user))
            .map(|b| b.policy.as_str())
            .collect();
        if policies.is_empty() {
            return None;
        }
        let statements: Vec<Vec<PolicyStatement>> = policies
            .into_iter()
            .map(|p| self.statements(p))
            .collect::<Option<_>>()?;
        Some(statements.concat())
    }

    fn revocation(
        &self,
        credentials: &Located<'_, crd::S3Credentials>,
        user: &str,
        bindings: &[Bound<'_>],
    ) -> Revocation {
        if self.unread {
            return Revocation::Unread;
        }
        if !goes(credentials.kind.spec.reclaim_policy) {
            return Revocation::Retained;
        }
        let name = name_of(credentials.object);
        let same_user: Vec<_> = self
            .own(self.credentials)
            .filter(|c| c.object.metadata.deletion_timestamp.is_none())
            .filter(|c| name_of(c.object) != name && self.user(&c.kind) == user)
            .collect();
        let id = access_key_id(&credentials.kind);
        if let Some(other) = same_user
            .iter()
            .find(|c| id.is_some() && access_key_id(&c.kind) == id)
        {
            return Revocation::Shared {
                by: name_of(other.object),
            };
        }
        let mut objects = vec![self.reference("S3Credentials", &name)];
        if same_user.is_empty() && user == name {
            objects.extend(self.made_with(&name, bindings));
        }
        Revocation::Deletes { objects }
    }

    /// The binding, policy and identity `name` of the key `name`, unless something else uses them
    /// or their `reclaimPolicy` is `Retain`.
    fn made_with(&self, name: &str, bindings: &[Bound<'_>]) -> Vec<ObjectReference> {
        let (own, others): (Vec<_>, Vec<_>) = bindings.iter().partition(|b| b.object == name);
        if !own
            .iter()
            .all(|b| b.policy == name && b.only(name) && goes(b.kind.spec.reclaim_policy))
        {
            return Vec::new();
        }
        let policy = self
            .own(&self.iam.policies)
            .filter(|p| name_of(p.object) == name && goes(p.kind.spec.reclaim_policy))
            .filter(|p| {
                let made = p.kind.status.as_ref().and_then(|s| s.policy_name.as_ref());
                iam_name(filled(made).as_ref().or(p.kind.spec.name.as_ref()), p) == name
            })
            .filter(|_| !others.iter().any(|b| b.policy == name));
        let user_kept = others.iter().any(|b| b.reaches(name))
            || self
                .own(self.buckets)
                .any(|b| b.kind.spec.access.iter().any(|a| a.user == name));
        let identity = self
            .own(&self.iam.identities)
            .filter(|i| name_of(i.object) == name && goes(i.kind.spec.reclaim_policy))
            .filter(|i| iam_name(user_of(&i.kind), i) == name)
            .filter(|_| !user_kept);
        own.iter()
            .map(|b| self.reference("S3PolicyBinding", &b.object))
            .chain(policy.map(|p| self.reference("S3Policy", &name_of(p.object))))
            .chain(identity.map(|i| self.reference("S3Identity", &name_of(i.object))))
            .collect()
    }

    fn reference(&self, kind: &str, name: &str) -> ObjectReference {
        ObjectReference::complete(API_VERSION, kind, Some(self.namespace), name)
    }

    fn key(
        &self,
        credentials: &Located<'_, crd::S3Credentials>,
        bindings: &[Bound<'_>],
    ) -> AccessKey {
        let reference = credentials.kind.spec.secret_ref.clone().unwrap_or_default();
        let name = name_of(credentials.object);
        let user = self.user(&credentials.kind);
        let here = filled(reference.namespace.as_ref()).is_none_or(|n| n == self.namespace);
        AccessKey {
            id: access_key_id(&credentials.kind),
            phase: credentials
                .kind
                .status
                .as_ref()
                .and_then(|s| s.phase.clone()),
            secret: here.then(|| filled(reference.name.as_ref()).unwrap_or_else(|| name.clone())),
            id_field: filled(reference.access_key_field.as_ref())
                .unwrap_or_else(|| "accessKey".to_owned()),
            secret_field: filled(reference.secret_key_field.as_ref())
                .unwrap_or_else(|| "secretKey".to_owned()),
            statements: self.allowed(&user, bindings),
            revocation: self.revocation(credentials, &user, bindings),
            name,
            user,
        }
    }

    /// Every key of the store, by name.
    pub(super) fn keys(&self) -> Vec<AccessKey> {
        let bindings = self.bindings();
        let mut keys: Vec<AccessKey> = self
            .own(self.credentials)
            .map(|c| self.key(c, &bindings))
            .collect();
        keys.sort_by(|a, b| a.name.cmp(&b.name));
        keys
    }

    /// The key services use, whose Secret is in the project: the `S3Credentials` named
    /// `<store>-app`, as Zeabur makes it, else the first by name whose user no binding gives a
    /// policy, which may limit it to some buckets, else the first by name.
    pub(super) fn of_services(&self) -> Option<AccessKey> {
        let own = format!("{}-app", self.store);
        let bindings = self.bindings();
        let bound = |user: &String| bindings.iter().any(|b| b.users.contains(user));
        self.keys()
            .into_iter()
            .filter(|k| k.secret.is_some())
            .min_by_key(|k| (k.name != own, bound(&k.user), k.name.clone()))
    }
}

/// The IAM name of an object: `spec.name`, or its own.
/// The IAM user an `S3Identity` was made with, which a change of `spec.name` does not change.
fn user_of(identity: &crd::S3Identity) -> Option<&String> {
    let made = identity
        .status
        .as_ref()
        .and_then(|s| s.identity_name.as_ref());
    made.filter(|name| !name.is_empty())
        .or(identity.spec.name.as_ref())
}

fn iam_name<K>(spec: Option<&String>, located: &Located<'_, K>) -> String {
    filled(spec).unwrap_or_else(|| name_of(located.object))
}

fn access_key_id(credentials: &crd::S3Credentials) -> Option<String> {
    filled(
        credentials
            .status
            .as_ref()
            .and_then(|s| s.access_key.as_ref()),
    )
}
