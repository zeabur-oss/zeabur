//! The access keys of a store: what each may do and what revoking it deletes.
//!
//! Zeabur makes a key as an `S3Identity`, `S3Policy`, `S3PolicyBinding` and `S3Credentials` of one
//! name. What a key may do is read only from objects of that shape, whoever made them, once the
//! operator applied them as they are now. The operator resolves names, pins and refuses changes by
//! rules of its own [sw-names], so the access of any other key is not worked out here: a guess can
//! show less than the key may do.
//!
//! Deleting an `S3Credentials` deletes its key, unless its `reclaimPolicy` is `Retain` or another
//! `S3Credentials` has the same key [sw-credentials]. That stops the key, whatever else stays. The
//! binding, policy and identity go too only as Zeabur makes them, with the key's own name, and only
//! while no other object read here uses them: one left behind is better than one in use deleted.
//!
//! Only the project's objects are read: an object of another namespace may use the store through a
//! `ResourceReferenceGrant`.
//!
//! [sw-names]: https://github.com/seaweedfs/seaweedfs-operator/blob/seaweedfs-operator-0.2.2/internal/controller/iam_name_claim.go
//! [sw-credentials]: https://github.com/seaweedfs/seaweedfs-operator/blob/seaweedfs-operator-0.2.2/internal/controller/s3credentials_controller.go

use serde::Serialize;
use utoipa::ToSchema;
use zeabur_model::ObjectReference;

use super::crd::{self, ReclaimPolicy};
use super::{API_VERSION, Located, LocatedIam, name_of, secret_of};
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
    /// The project's Secret that holds the key; absent when it is in another namespace, or
    /// when the operator could not make the key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    /// The project of the Secret, when it is another one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret_namespace: Option<String>,
    /// The Secret's key holding the access key ID.
    pub id_field: String,
    /// The Secret's key holding the secret access key.
    pub secret_field: String,
    /// What it may do; absent when an IAM object or bucket of the project does not read, which may
    /// decide it too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access: Option<KeyAccess>,
    /// Whether it can be revoked, and what that deletes.
    pub revocation: Revocation,
}

/// What an access key may do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
#[schema(as = SeaweedKeyAccess)]
pub enum KeyAccess {
    /// What the policy of the key's name says, which nothing else adds to.
    Policy {
        /// Its statements; the gateway refuses everything else.
        statements: Vec<PolicyStatement>,
    },
    /// A policy of the key's name sets it, and the operator has not applied it as it is now.
    Applying,
    /// Not worked out: it is not set the way Zeabur sets the access of a key it makes.
    Outside,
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

const fn effect(effect: crd::PolicyEffect) -> &'static str {
    match effect {
        crd::PolicyEffect::Allow => "Allow",
        crd::PolicyEffect::Deny => "Deny",
    }
}

/// Whether what the object stands for goes with it.
const fn goes(policy: Option<ReclaimPolicy>) -> bool {
    matches!(policy, None | Some(ReclaimPolicy::Delete))
}

/// An IAM object, by what decides whether it is as Zeabur makes it.
trait IamObject {
    /// The IAM name of its user or policy, for a binding of the policy it gives: in its `spec`, and
    /// in its `status`, which it was made with.
    fn iam_names(&self) -> [Option<&String>; 2];

    /// The generation the operator last reconciled, and the phase it wrote.
    fn progress(&self) -> Option<(i64, &str)>;
}

/// Whether the operator applied the object as it is now.
fn applied<K: IamObject>(located: &Located<'_, K>) -> bool {
    let generation = located.object.metadata.generation;
    located
        .kind
        .progress()
        .is_some_and(|(observed, phase)| generation == Some(observed) && phase == "Ready")
}

impl IamObject for crd::S3Identity {
    fn iam_names(&self) -> [Option<&String>; 2] {
        let made = self.status.as_ref().and_then(|s| s.identity_name.as_ref());
        [self.spec.name.as_ref(), made]
    }

    fn progress(&self) -> Option<(i64, &str)> {
        let status = self.status.as_ref()?;
        Some((status.observed_generation?, status.phase.as_deref()?))
    }
}

impl IamObject for crd::S3Policy {
    fn iam_names(&self) -> [Option<&String>; 2] {
        let made = self.status.as_ref().and_then(|s| s.policy_name.as_ref());
        [self.spec.name.as_ref(), made]
    }

    fn progress(&self) -> Option<(i64, &str)> {
        let status = self.status.as_ref()?;
        Some((status.observed_generation?, status.phase.as_deref()?))
    }
}

impl IamObject for crd::S3PolicyBinding {
    fn iam_names(&self) -> [Option<&String>; 2] {
        let made = self.status.as_ref().and_then(|s| s.policy_name.as_ref());
        [Some(&self.spec.policy_ref.name), made]
    }

    fn progress(&self) -> Option<(i64, &str)> {
        let status = self.status.as_ref()?;
        Some((status.observed_generation?, status.phase.as_deref()?))
    }
}

/// Whether `names` say nothing but `name`.
fn only(names: [Option<&String>; 2], name: &str) -> bool {
    names
        .into_iter()
        .flatten()
        .all(|n| n.is_empty() || n == name)
}

/// The IAM user of an `S3Credentials`: the one its key was made for, once it was.
fn user_of(credentials: &crd::S3Credentials) -> String {
    let made = credentials.status.as_ref();
    filled(made.and_then(|s| s.identity_name.as_ref()))
        .unwrap_or_else(|| credentials.spec.identity_ref.name.clone())
}

/// Whether the binding names `user` or is still attached to it; after a change of the subjects,
/// the operator detaches them later.
fn reaches(binding: &crd::S3PolicyBinding, user: &str) -> bool {
    let attached = binding.status.iter().flat_map(|s| &s.attached_subjects);
    let named = binding.spec.subjects.iter().map(|s| &s.name);
    named.chain(attached).any(|u| u == user)
}

/// Whether the binding gives the policy `name` to the user `name`, and to no other user or bucket.
fn binds_only(binding: &crd::S3PolicyBinding, name: &str) -> bool {
    only(binding.iam_names(), name)
        && binding
            .spec
            .subjects
            .iter()
            .all(|s| s.kind == crd::SubjectKind::S3Identity && s.name == name)
        && binding.status.as_ref().is_none_or(|s| {
            s.attached_buckets.is_empty() && s.attached_subjects.iter().all(|u| u == name)
        })
}

/// The objects that decide the access to one store.
pub(super) struct Keys<'a> {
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

impl Keys<'_> {
    /// The objects of `located` that belong to the store.
    fn own<'b, K>(
        &'b self,
        located: &'b [Located<'b, K>],
    ) -> impl Iterator<Item = &'b Located<'b, K>> {
        located
            .iter()
            .filter(|l| l.store.as_deref() == Some(self.store))
    }

    /// The object `name` of `located` that belongs to the store.
    fn named<'b, K>(
        &'b self,
        located: &'b [Located<'b, K>],
        name: &str,
    ) -> Option<&'b Located<'b, K>> {
        self.own(located).find(|l| name_of(l.object) == name)
    }

    /// The bindings of the store but the one `name`.
    fn other_bindings(&self, name: &str) -> impl Iterator<Item = &crd::S3PolicyBinding> {
        self.own(&self.iam.bindings)
            .filter(move |b| name_of(b.object) != name)
            .map(|b| &b.kind)
    }

    fn in_bucket(&self, name: &str) -> bool {
        self.own(self.buckets)
            .any(|b| b.kind.spec.access.iter().any(|a| a.user == name))
    }

    /// Whether an `S3Identity` or `S3Policy` of another name has the IAM name `name`: a reference
    /// to it means `name` too.
    fn claimed(&self, name: &str) -> bool {
        fn claims<K: IamObject>(l: &Located<'_, K>, name: &str) -> bool {
            name_of(l.object) != name && l.kind.iam_names().into_iter().flatten().any(|n| n == name)
        }
        self.own(&self.iam.identities).any(|i| claims(i, name))
            || self.own(&self.iam.policies).any(|p| claims(p, name))
    }

    fn access(&self, credentials: &Located<'_, crd::S3Credentials>) -> Option<KeyAccess> {
        if self.unread {
            return None;
        }
        Some(self.own_policy(credentials).unwrap_or(KeyAccess::Outside))
    }

    /// The access from the objects of the key's own name; `None` when they are not as Zeabur makes
    /// them, or something else may give the user more.
    fn own_policy(&self, credentials: &Located<'_, crd::S3Credentials>) -> Option<KeyAccess> {
        let name = &name_of(credentials.object);
        let identity = self.named(&self.iam.identities, name)?;
        let policy = self.named(&self.iam.policies, name)?;
        let binding = self.named(&self.iam.bindings, name)?;
        let as_made = credentials.kind.spec.identity_ref.name == *name
            && user_of(&credentials.kind) == *name
            && only(identity.kind.iam_names(), name)
            && identity.kind.spec.disabled != Some(true)
            && only(policy.kind.iam_names(), name)
            && filled(policy.kind.spec.policy_document.as_ref()).is_none()
            && !policy.kind.spec.statements.is_empty()
            && !binding.kind.spec.subjects.is_empty()
            && binds_only(&binding.kind, name)
            && !self.claimed(name)
            && !self.in_bucket(name)
            && !self.other_bindings(name).any(|b| reaches(b, name));
        if !as_made {
            return None;
        }
        if !(applied(identity) && applied(policy) && applied(binding)) {
            return Some(KeyAccess::Applying);
        }
        let statements = policy.kind.spec.statements.iter().map(|s| PolicyStatement {
            effect: effect(s.effect).to_owned(),
            actions: s.actions.clone(),
            resources: s.resources.clone(),
        });
        Some(KeyAccess::Policy {
            statements: statements.collect(),
        })
    }

    fn revocation(&self, credentials: &Located<'_, crd::S3Credentials>) -> Revocation {
        if self.unread {
            return Revocation::Unread;
        }
        if !goes(credentials.kind.spec.reclaim_policy) {
            return Revocation::Retained;
        }
        let name = name_of(credentials.object);
        let others: Vec<_> = self
            .own(self.credentials)
            .filter(|c| c.object.metadata.deletion_timestamp.is_none())
            .filter(|c| name_of(c.object) != name)
            .collect();
        let id = access_key_id(&credentials.kind);
        if let Some(other) = others
            .iter()
            .find(|c| id.is_some() && access_key_id(&c.kind) == id)
        {
            return Revocation::Shared {
                by: name_of(other.object),
            };
        }
        let mut objects = vec![self.reference("S3Credentials", &name)];
        let alone = user_of(&credentials.kind) == name
            && !self.claimed(&name)
            && !others.iter().any(|c| user_of(&c.kind) == name);
        if alone {
            objects.extend(self.made_with(&name));
        }
        Revocation::Deletes { objects }
    }

    /// The binding, policy and identity `name` of the key `name`, unless something else uses them
    /// or their `reclaimPolicy` is `Retain`.
    fn made_with(&self, name: &str) -> Vec<ObjectReference> {
        let binding = self.named(&self.iam.bindings, name);
        if binding.is_some_and(|b| !binds_only(&b.kind, name) || !goes(b.kind.spec.reclaim_policy))
        {
            return Vec::new();
        }
        let gives =
            |b: &crd::S3PolicyBinding| b.iam_names().into_iter().flatten().any(|p| p == name);
        let policy = self
            .named(&self.iam.policies, name)
            .filter(|p| only(p.kind.iam_names(), name) && goes(p.kind.spec.reclaim_policy))
            .filter(|_| !self.other_bindings(name).any(gives));
        let identity = self
            .named(&self.iam.identities, name)
            .filter(|i| only(i.kind.iam_names(), name) && goes(i.kind.spec.reclaim_policy))
            .filter(|_| !self.other_bindings(name).any(|b| reaches(b, name)))
            .filter(|_| !self.in_bucket(name));
        [
            binding.map(|_| "S3PolicyBinding"),
            policy.map(|_| "S3Policy"),
            identity.map(|_| "S3Identity"),
        ]
        .into_iter()
        .flatten()
        .map(|kind| self.reference(kind, name))
        .collect()
    }

    fn reference(&self, kind: &str, name: &str) -> ObjectReference {
        ObjectReference::complete(API_VERSION, kind, Some(self.namespace), name)
    }

    fn key(&self, credentials: &Located<'_, crd::S3Credentials>) -> AccessKey {
        let reference = credentials.kind.spec.secret_ref.clone().unwrap_or_default();
        let name = name_of(credentials.object);
        let status = credentials.kind.status.as_ref();
        let failed = status.is_some_and(|s| s.phase.as_deref() == Some("Failed"));
        let id = access_key_id(&credentials.kind);
        AccessKey {
            // The operator wrote no Secret for a key it could not make. One of that name is not
            // its.
            secret: secret_of(&name, self.namespace, &credentials.kind.spec)
                .filter(|_| !failed || id.is_some()),
            secret_namespace: filled(reference.namespace.as_ref()).filter(|n| n != self.namespace),
            id,
            phase: status.and_then(|s| s.phase.clone()),
            id_field: filled(reference.access_key_field.as_ref())
                .unwrap_or_else(|| "accessKey".to_owned()),
            secret_field: filled(reference.secret_key_field.as_ref())
                .unwrap_or_else(|| "secretKey".to_owned()),
            access: self.access(credentials),
            revocation: self.revocation(credentials),
            user: user_of(&credentials.kind),
            name,
        }
    }

    /// Every key of the store, by name.
    pub(super) fn all(&self) -> Vec<AccessKey> {
        let mut keys: Vec<AccessKey> = self.own(self.credentials).map(|c| self.key(c)).collect();
        keys.sort_by(|a, b| a.name.cmp(&b.name));
        keys
    }

    /// The key services use, whose Secret is in the project: the `S3Credentials` named
    /// `<store>-app`, as Zeabur makes it, else the first by name whose user no binding gives a
    /// policy, which may limit it to some buckets, else the first by name.
    pub(super) fn of_services(&self) -> Option<AccessKey> {
        let own = format!("{}-app", self.store);
        let bound = |user: &str| self.own(&self.iam.bindings).any(|b| reaches(&b.kind, user));
        self.all()
            .into_iter()
            .filter(|k| k.secret.is_some())
            .min_by_key(|k| (k.name != own, bound(&k.user), k.name.clone()))
    }
}

fn access_key_id(credentials: &crd::S3Credentials) -> Option<String> {
    let status = credentials.status.as_ref();
    filled(status.and_then(|s| s.access_key.as_ref()))
}
