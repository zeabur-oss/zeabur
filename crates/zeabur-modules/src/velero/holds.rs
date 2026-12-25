//! Whether a Velero backup holds an object, from what its spec takes and leaves out
//! [velero-filtering].
//!
//! The spec does not say everything. Left to the reader of the backup: an object with the label
//! `velero.io/exclude-from-backup=true` is never in it, and file-system backup copies only volumes
//! that a running pod mounts and does not opt out of [velero-fsb].
//!
//! [velero-filtering]: https://velero.io/docs/v1.18/resource-filtering/
//! [velero-fsb]: https://velero.io/docs/v1.18/file-system-backup/

use zeabur_model::adapters::selector::is_empty;

use super::crd::BackupSpec;

/// Whether a backup holds an object, as far as its spec says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Holds {
    /// It leaves the object out.
    No,
    /// It selects by something Zeabur does not match: labels, a resource policy or a name
    /// pattern.
    Unclear,
    /// It takes the object.
    Yes,
}

/// A kind as `includedResources` may name it: `resource` or `resource.group`, also singular or
/// short, as the API server resolves it.
struct Kind {
    names: &'static [&'static str],
    group: &'static str,
}

impl Kind {
    fn is(&self, item: &str) -> bool {
        let item = item.to_ascii_lowercase();
        let (name, group) = item.split_once('.').unwrap_or((&item, self.group));
        self.names.contains(&name) && group == self.group
    }
}

const PODS: Kind = Kind {
    names: &["pods", "pod", "po"],
    group: "",
};

const CLAIMS: Kind = Kind {
    names: &["persistentvolumeclaims", "persistentvolumeclaim", "pvc"],
    group: "",
};

/// The kinds a project cannot come back without, besides [`CLAIMS`]. Their controllers make the
/// pods again, and a restore leaves the routes out ([`super::cluster::HELD_BACK`]).
const PROJECT: [Kind; 7] = [
    Kind {
        names: &["deployments", "deployment", "deploy"],
        group: "apps",
    },
    Kind {
        names: &["statefulsets", "statefulset", "sts"],
        group: "apps",
    },
    Kind {
        names: &["daemonsets", "daemonset", "ds"],
        group: "apps",
    },
    Kind {
        names: &["cronjobs", "cronjob", "cj"],
        group: "batch",
    },
    Kind {
        names: &["services", "service", "svc"],
        group: "",
    },
    Kind {
        names: &["configmaps", "configmap", "cm"],
        group: "",
    },
    Kind {
        names: &["secrets", "secret"],
        group: "",
    },
];

fn is_pattern(item: &str) -> bool {
    item.contains(['*', '?', '['])
}

/// Whether one of `items` is the object `is` tells. `*` is every object; any other pattern
/// [velero-glob] is not matched.
///
/// [velero-glob]: https://velero.io/docs/v1.18/namespace-glob-patterns/
fn listed(items: &[String], is: impl Fn(&str) -> bool) -> Holds {
    if items.iter().any(|item| item == "*" || is(item)) {
        Holds::Yes
    } else if items.iter().any(|item| is_pattern(item)) {
        Holds::Unclear
    } else {
        Holds::No
    }
}

/// Whether `included`, where nothing or an empty list is everything, takes the object `is` tells
/// and `excluded` does not leave it out.
fn takes(
    included: Option<&Vec<String>>,
    excluded: Option<&Vec<String>>,
    is: impl Fn(&str) -> bool,
) -> Holds {
    let taken = included
        .filter(|items| !items.is_empty())
        .map_or(Holds::Yes, |items| listed(items, &is));
    match excluded.map_or(Holds::No, |items| listed(items, &is)) {
        Holds::Yes => Holds::No,
        Holds::Unclear => taken.min(Holds::Unclear),
        Holds::No => taken,
    }
}

impl BackupSpec {
    /// Whether it takes objects of `namespace`, whichever kinds.
    #[must_use]
    pub fn takes_namespace(&self, namespace: &str) -> Holds {
        takes(
            self.included_namespaces.as_ref(),
            self.excluded_namespaces.as_ref(),
            |item| item == namespace,
        )
    }

    /// The namespaces it takes, when it names each; `None` when it takes every one or names some
    /// by a pattern.
    #[must_use]
    pub fn named_namespaces(&self) -> Option<Vec<String>> {
        let included = (self.included_namespaces.as_ref()).filter(|items| !items.is_empty())?;
        let excluded = self.excluded_namespaces.iter().flatten();
        if included.iter().chain(excluded).any(|item| is_pattern(item)) {
            return None;
        }
        let taken = included
            .iter()
            .filter(|name| self.takes_namespace(name) == Holds::Yes);
        Some(taken.cloned().collect())
    }

    fn takes_kind(&self, kind: &Kind) -> Holds {
        let of = |included: &Option<Vec<String>>, excluded: &Option<Vec<String>>| {
            takes(included.as_ref(), excluded.as_ref(), |item| kind.is(item))
        };
        of(&self.included_resources, &self.excluded_resources).min(of(
            &self.included_namespace_scoped_resources,
            &self.excluded_namespace_scoped_resources,
        ))
    }

    /// Whether it takes every object of the namespaces and kinds it names: labels and a resource
    /// policy leave some out, and only Velero reads those.
    fn takes_every_object(&self) -> Holds {
        let any = self.or_label_selectors.as_deref().unwrap_or_default();
        let by_label = !self.label_selector.as_ref().is_none_or(is_empty)
            || !any.is_empty() && !any.iter().any(is_empty);
        if by_label || self.resource_policy.is_some() {
            Holds::Unclear
        } else {
            Holds::Yes
        }
    }

    /// Whether it holds a project it takes the namespace of: every kind it cannot come back
    /// without.
    #[must_use]
    pub fn holds_whole_projects(&self) -> Holds {
        PROJECT
            .iter()
            .chain([&CLAIMS])
            .map(|kind| self.takes_kind(kind))
            .fold(self.takes_every_object(), Holds::min)
    }

    /// Whether it holds the project `namespace`.
    #[must_use]
    pub fn holds_project(&self, namespace: &str) -> Holds {
        self.takes_namespace(namespace)
            .min(self.holds_whole_projects())
    }

    /// Whether it copies the files on every volume of the namespaces it takes. File-system backup
    /// reads them through the pods that mount them, so it needs the pods and the claims.
    #[must_use]
    pub fn copies_files(&self) -> Holds {
        if self.default_volumes_to_fs_backup != Some(true) {
            return Holds::No;
        }
        self.takes_kind(&PODS)
            .min(self.takes_kind(&CLAIMS))
            .min(self.takes_every_object())
    }

    /// Whether it holds the data of the volumes of `namespace`.
    #[must_use]
    pub fn holds_volumes(&self, namespace: &str) -> Holds {
        self.takes_namespace(namespace).min(self.copies_files())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// What a backup of every volume's files with `filters` holds of `shop`: the project and its
    /// volumes.
    fn held(filters: serde_json::Value) -> (Holds, Holds) {
        let mut spec: BackupSpec = serde_json::from_value(filters).unwrap();
        spec.default_volumes_to_fs_backup = Some(true);
        (spec.holds_project("shop"), spec.holds_volumes("shop"))
    }

    #[test]
    fn a_backup_holds_only_the_kinds_it_takes() {
        for (filters, expected) in [
            (json!({}), (Holds::Yes, Holds::Yes)),
            (
                json!({"includedResources": ["*"]}),
                (Holds::Yes, Holds::Yes),
            ),
            (
                json!({"includedResources": ["configmaps", "secrets"]}),
                (Holds::No, Holds::No),
            ),
            (
                json!({"includedResources": ["pods", "pvc"]}),
                (Holds::No, Holds::Yes),
            ),
            (
                json!({"includedResources": ["persistentvolumeclaims"]}),
                (Holds::No, Holds::No),
            ),
            (
                json!({"excludedResources": ["events", "pods.metrics.k8s.io"]}),
                (Holds::Yes, Holds::Yes),
            ),
            (
                json!({"excludedResources": ["Pod"]}),
                (Holds::Yes, Holds::No),
            ),
            (
                json!({"excludedResources": ["deployments.apps"]}),
                (Holds::No, Holds::Yes),
            ),
            (
                json!({"excludedNamespaceScopedResources": ["secrets"]}),
                (Holds::No, Holds::Yes),
            ),
            (
                json!({"includedNamespaceScopedResources": ["configmaps"]}),
                (Holds::No, Holds::No),
            ),
        ] {
            assert_eq!(held(filters.clone()), expected, "{filters}");
        }
    }

    #[test]
    fn what_only_velero_can_match_is_unclear_unless_something_else_leaves_it_out() {
        let policy = json!({"kind": "configmap", "name": "skip-nfs"});
        for (filters, expected) in [
            (
                json!({"labelSelector": {"matchLabels": {"app": "web"}}}),
                Holds::Unclear,
            ),
            (json!({"labelSelector": {}}), Holds::Yes),
            (json!({"labelSelector": {"matchLabels": {}}}), Holds::Yes),
            (
                json!({"orLabelSelectors": [{"matchExpressions": []}]}),
                Holds::Yes,
            ),
            (
                json!({"orLabelSelectors": [{"matchLabels": {"app": "web"}}]}),
                Holds::Unclear,
            ),
            (json!({"resourcePolicy": policy}), Holds::Unclear),
            (json!({"includedNamespaces": ["sh*"]}), Holds::Unclear),
            (json!({"excludedNamespaces": ["sh?p"]}), Holds::Unclear),
            (json!({"includedNamespaces": ["sh*", "shop"]}), Holds::Yes),
            (
                json!({"includedNamespaces": ["blog"], "resourcePolicy": policy}),
                Holds::No,
            ),
            (
                json!({"excludedNamespaces": ["shop"], "resourcePolicy": policy}),
                Holds::No,
            ),
        ] {
            assert_eq!(held(filters.clone()), (expected, expected), "{filters}");
        }
    }
}
