//! Names Zeabur and Kubernetes must agree on.

use std::borrow::Cow;

use crate::network::TransportProtocol;

/// The domain every Zeabur label and annotation key lives under: Zeabur's own, `zeabur.com`.
pub const DOMAIN: &str = "zeabur.com";

/// The field manager (`fieldManager`) every write Zeabur makes names, so `managedFields`
/// records Zeabur as the one that changed those fields.
pub const FIELD_MANAGER: &str = "zeabur";

/// The field manager of a Zeabur Catalog template's objects: their creation and every upgrade.
///
/// A field that another manager owns, such as [`FIELD_MANAGER`] after an edit in Zeabur or
/// `kubectl`, is the person's, and an upgrade asks before it writes that field.
pub const CATALOG_FIELD_MANAGER: &str = "zeabur-catalog";

/// The field manager of the settings a person gives a cluster component.
pub const SETTINGS_FIELD_MANAGER: &str = "zeabur-settings";

/// Label on a namespace that makes it an Zeabur project. Adopting a namespace adds only this
/// label; removing it (or Zeabur) leaves the namespace as it was.
pub const LABEL_PROJECT: &str = "zeabur.com/project";

/// Label on a workload that names its group within a project.
pub const LABEL_GROUP: &str = "zeabur.com/group";

/// Label on a scheduled task's CronJob that names the service it was made from.
pub const LABEL_TASK_OF: &str = "zeabur.com/task-of";
/// A temporary Job that tests a notification channel.
pub const LABEL_NOTIFICATION_TEST: &str = "zeabur.com/notification-test";

/// Label on every object Zeabur makes for a service, with the service's name.
///
/// Deleting the service selects such an object by default; `app.kubernetes.io/name`, which other
/// tools write too, does not tell that Zeabur made it.
pub const LABEL_SERVICE: &str = "zeabur.com/service";

/// Annotation with the replicas a workload had before it was stopped. The stop writes it, and the
/// next start removes it. A restore notes the same number.
pub const REPLICAS: &str = "zeabur.com/replicas";

/// Which container and path a file belongs to.
pub const KEPT_FILE: &str = "zeabur.com/kept-file";

/// Identifies the mount even if two workloads have the same name.
#[must_use]
pub fn kept_file(workload: &crate::WorkloadRef, container: &str, path: &str) -> String {
    format!(
        "{}/{}/{container}{path}",
        workload.kind.as_str(),
        workload.name
    )
}

/// Whether a replica had a file at the path before it was kept.
pub const ORIGINAL_FILE: &str = "zeabur.com/original-file";

/// Label on every object made for a database, with the database's name.
pub const LABEL_DATABASE: &str = "zeabur.com/database";

/// Label on every object made for an object store, with the store's name. It is not
/// [`LABEL_DATABASE`]: a store and a database of one project may have the same name.
pub const LABEL_OBJECT_STORAGE: &str = "zeabur.com/object-storage";

/// The longest database name: short enough for every name the operators derive from it
/// (`<name>-rs0-0`, `<name>-backups`, `moco-backup-<name>`).
pub const DATABASE_NAME_MAX: usize = 30;

/// Annotation on a project or workload: the name to show instead of its default title.
///
/// OpenShift keeps the same detail as `openshift.io/display-name`. Annotations, not labels: they
/// hold any text, and nothing selects by them.
pub const ANNOTATION_DISPLAY_NAME: &str = "zeabur.com/display-name";

/// Annotation on a project's namespace: a sentence or two on what the project is (OpenShift:
/// `openshift.io/description`).
pub const ANNOTATION_DESCRIPTION: &str = "zeabur.com/description";

/// Annotation on a project's namespace: its icon, by name, one of Zeabur's built-in set.
pub const ANNOTATION_ICON: &str = "zeabur.com/icon";

/// Annotation on a project's namespace: the memory limit of one build, a Kubernetes quantity.
/// Zeabur Builder reads it; without it, the controller's default applies.
pub const ANNOTATION_BUILD_MEMORY: &str = "builder.zeabur.com/build-memory";

/// Annotation on a project's namespace: the CPU limit of one build, a Kubernetes quantity.
pub const ANNOTATION_BUILD_CPU: &str = "builder.zeabur.com/build-cpu";

/// Annotation on a project's namespace: the suggestions a person skipped for it, as
/// `rule/Kind/name`, separated by commas.
pub const ANNOTATION_SKIPPED_SUGGESTIONS: &str = "zeabur.com/skipped-suggestions";

/// The RBAC verb on a namespace that lets a patch change more than the project's details.
///
/// The chart's admission policy asks for it before a patch changes the labels, which adopting
/// writes, or annotations other than the details. No built-in role names it; `*`
/// (`cluster-admin`) covers it.
pub const MANAGE_VERB: &str = "zeabur-manage";

/// The namespace of API tokens, one ServiceAccount per token.
///
/// Only cluster administrators may make or request tokens there. It is never a project: a member
/// who could run a pod there could run it as a token.
pub const API_TOKENS_NAMESPACE: &str = "zeabur-api-tokens";

/// The namespace of the cluster's S3 destinations, with their keys in Secrets.
///
/// It is never a project: a member with a role in it could read the keys of every destination.
pub const S3_DESTINATIONS_NAMESPACE: &str = "zeabur-s3-destinations";

/// What a namespace kept for cluster administrators holds, such as `"API tokens"`; `None` for any
/// other namespace. Such a namespace is never a project.
#[must_use]
pub fn admin_only_namespace(namespace: &str) -> Option<&'static str> {
    match namespace {
        API_TOKENS_NAMESPACE => Some("API tokens"),
        S3_DESTINATIONS_NAMESPACE => Some("the keys of S3 destinations"),
        _ => None,
    }
}

/// The label, with the value `"true"`, on the namespace of each platform component. Such a
/// namespace is never deleted as a project.
pub const LABEL_BASELINE: &str = "zeabur.com/platform";

/// The name of every debug container Zeabur adds starts with this.
pub const DEBUG_PREFIX: &str = "zeabur-debug-";

/// The name of every tools pod starts with this.
pub const TOOLS_PREFIX: &str = "zeabur-tools-";

/// The label every tools pod carries: `"true"` on a project's, `"cluster"` on one for the whole
/// cluster.
pub const TOOLS_LABEL: &str = "zeabur.com/tools";

/// The label naming whose tools pod it is: a key derived from their user name.
pub const TOOLS_PERSON_LABEL: &str = "zeabur.com/tools-person";

/// The annotation on a tools pod with the person's user name, as the cluster gave it.
pub const TOOLS_PERSON_ANNOTATION: &str = "zeabur.com/tools-person";

/// The annotation on a tools pod with the project it was opened for.
pub const TOOLS_PROJECT_ANNOTATION: &str = "zeabur.com/tools-project";

/// The label and annotation keys, name prefixes and the field manager the projection and plans
/// read and write.
///
/// [`Conventions::ZEABUR`], the default, holds Zeabur's own names above. Another tool that uses
/// these crates passes its own, so its projects, groups and writes keep its names.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Conventions {
    /// The label on a namespace that makes it a project ([`LABEL_PROJECT`]).
    pub project_label: Cow<'static, str>,
    /// The label on a workload that names its group ([`LABEL_GROUP`]).
    pub group_label: Cow<'static, str>,
    /// The annotation holding a project's or service's display name ([`ANNOTATION_DISPLAY_NAME`]).
    pub display_name_annotation: Cow<'static, str>,
    /// The annotation holding a project's description ([`ANNOTATION_DESCRIPTION`]).
    pub description_annotation: Cow<'static, str>,
    /// The annotation holding a project's icon ([`ANNOTATION_ICON`]).
    pub icon_annotation: Cow<'static, str>,
    /// The field manager writes are made as ([`FIELD_MANAGER`]), also the
    /// `app.kubernetes.io/managed-by` of the pods a terminal creates.
    pub field_manager: Cow<'static, str>,
    /// The prefix of a debug container's name ([`DEBUG_PREFIX`]).
    pub debug_prefix: Cow<'static, str>,
    /// The prefix of a tools pod's name ([`TOOLS_PREFIX`]); without its last `-`, also the
    /// pod's `app.kubernetes.io/name`.
    pub tools_prefix: Cow<'static, str>,
    /// The label every tools pod carries ([`TOOLS_LABEL`]).
    pub tools_label: Cow<'static, str>,
    /// The label naming whose tools pod it is ([`TOOLS_PERSON_LABEL`]).
    pub tools_person_label: Cow<'static, str>,
    /// The annotation with a tools pod's person ([`TOOLS_PERSON_ANNOTATION`]).
    pub tools_person_annotation: Cow<'static, str>,
    /// The annotation with a tools pod's project ([`TOOLS_PROJECT_ANNOTATION`]).
    pub tools_project_annotation: Cow<'static, str>,
}

impl Conventions {
    /// Zeabur's names, as zeabur.com uses them.
    pub const ZEABUR: Self = Self {
        project_label: Cow::Borrowed(LABEL_PROJECT),
        group_label: Cow::Borrowed(LABEL_GROUP),
        display_name_annotation: Cow::Borrowed(ANNOTATION_DISPLAY_NAME),
        description_annotation: Cow::Borrowed(ANNOTATION_DESCRIPTION),
        icon_annotation: Cow::Borrowed(ANNOTATION_ICON),
        field_manager: Cow::Borrowed(FIELD_MANAGER),
        debug_prefix: Cow::Borrowed(DEBUG_PREFIX),
        tools_prefix: Cow::Borrowed(TOOLS_PREFIX),
        tools_label: Cow::Borrowed(TOOLS_LABEL),
        tools_person_label: Cow::Borrowed(TOOLS_PERSON_LABEL),
        tools_person_annotation: Cow::Borrowed(TOOLS_PERSON_ANNOTATION),
        tools_project_annotation: Cow::Borrowed(TOOLS_PROJECT_ANNOTATION),
    };
}

impl Default for Conventions {
    fn default() -> Self {
        Self::ZEABUR
    }
}

/// Whether `namespace` is one Kubernetes keeps for itself, which is never adopted.
///
/// The `kube-` prefix "is reserved for Kubernetes system namespaces" (`kube-system`,
/// `kube-public`, `kube-node-lease`) [k8s-namespaces]: their objects are the cluster's own
/// components.
///
/// [k8s-namespaces]: https://kubernetes.io/docs/concepts/overview/working-with-objects/namespaces/
#[must_use]
pub fn is_system_namespace(namespace: &str) -> bool {
    namespace.starts_with("kube-")
}

/// Whether `namespace` can never be a project: one of Kubernetes ([`is_system_namespace`]), or one
/// Zeabur keeps for cluster administrators ([`admin_only_namespace`]).
#[must_use]
pub fn never_a_project(namespace: &str) -> bool {
    is_system_namespace(namespace) || admin_only_namespace(namespace).is_some()
}

/// The name of the `LoadBalancer` Service that opens a port of Service `service` to the internet.
///
/// The protocol is in the name unless it is TCP, as one port number can be open on each.
#[must_use]
pub fn public_service_name(service: &str, port: i32, protocol: TransportProtocol) -> String {
    let suffix = match protocol {
        TransportProtocol::Tcp => "",
        TransportProtocol::Udp => "-udp",
        TransportProtocol::Sctp => "-sctp",
    };
    format!("{service}-public-{port}{suffix}")
}

/// The Service and port that a Service named by [`public_service_name`] opens.
///
/// `None` for any other name. The port's protocol is in the Service itself.
#[must_use]
pub fn public_port_of(name: &str) -> Option<(&str, i32)> {
    let (service, port) = name.rsplit_once("-public-")?;
    let digits = port
        .strip_suffix("-udp")
        .or_else(|| port.strip_suffix("-sctp"))
        .unwrap_or(port);
    let port = digits
        .parse::<i32>()
        .ok()
        .filter(|p| (1..=65535).contains(p) && p.to_string() == digits)?;
    (!service.is_empty()).then_some((service, port))
}

/// A Gateway API `Gateway`, by namespace and name: one a new `HTTPRoute` can attach to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct GatewayRef {
    /// Its namespace.
    pub namespace: String,
    /// Its name.
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::{TransportProtocol, is_system_namespace, public_port_of, public_service_name};

    #[test]
    fn a_public_service_name_gives_back_the_service_and_port() {
        for (service, port) in [
            ("web", 8080),
            ("api-public-1", 443),
            ("x-public-53-udp", 53),
        ] {
            for protocol in [
                TransportProtocol::Tcp,
                TransportProtocol::Udp,
                TransportProtocol::Sctp,
            ] {
                assert_eq!(
                    public_port_of(&public_service_name(service, port, protocol)),
                    Some((service, port))
                );
            }
        }
        for name in [
            "web",
            "web-public-",
            "-public-80",
            "web-public-080",
            "web-public-0",
            "web-public-80-http",
            "web-public-080-udp",
        ] {
            assert_eq!(public_port_of(name), None, "{name}");
        }
    }

    #[test]
    fn the_kube_prefix_is_kubernetes_own() {
        for name in ["kube-system", "kube-public", "kube-node-lease"] {
            assert!(is_system_namespace(name), "{name}");
        }
        for name in ["default", "shop", "kubeflow", "my-kube-app"] {
            assert!(!is_system_namespace(name), "{name}");
        }
    }
}
