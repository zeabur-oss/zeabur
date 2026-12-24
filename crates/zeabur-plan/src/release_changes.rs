//! What differs between two pod templates of a workload, setting by setting, and the sentences that
//! name a release by it.
//!
//! The settings themselves are compared, never their text. A short text shows a value, and the
//! whole value shows where two short texts read the same. A field that has no name here is given by
//! its path.
//!
//! Every field is compared, whatever else changed: a named setting takes its fields out of the
//! object, and the rest is compared by path. The entries of a list are compared by name, and then
//! by their order.
//!
//! A value from a Secret or a ConfigMap shows as the reference the template holds, never as the
//! value itself.

use std::collections::{BTreeMap, BTreeSet};

use k8s_openapi::api::core::v1::{
    Container, ContainerPort, EnvFromSource, EnvVar, PodTemplateSpec, Probe, ResourceRequirements,
    Volume, VolumeMount,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use serde::{Deserialize, Serialize};
use zeabur_model::Message;

/// `kubectl rollout restart` and Zeabur's own restart set this annotation of the pod template.
const RESTARTED_AT: &str = "kubectl.kubernetes.io/restartedAt";
/// The annotation Reloader sets when a ConfigMap or Secret changed
/// (`--reload-strategy=annotations`).
const RELOADED_FROM: &str = "reloader.stakater.com/last-reloaded-from";
/// The prefix of the variables Reloader sets instead, by default.
const RELOADER_VARIABLE: &str = "STAKATER_";
/// Charts put a hash of the configuration in such an annotation.
const CHECKSUM: &str = "checksum/";

/// A setting that two releases of a workload have differently.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = ReleaseDifference))]
#[serde(rename_all = "camelCase")]
pub struct Difference {
    /// The setting: `release.setting.<image|variable|…>`, with the `container` when the template
    /// has several. `release.setting.field` names the `path` of a field without a name here.
    pub setting: Message,
    /// Its value in this release; absent when the setting is not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub this: Option<String>,
    /// Its value in the release that runs now; absent when the setting is not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
}

/// What a change is about, in the order the sentences name them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Topic {
    Image,
    Variables,
    Command,
    HealthCheck,
    Resources,
    Ports,
    Storage,
    Containers,
    /// The same entries of a list, in another order.
    Order,
    Other,
    /// A ConfigMap or Secret changed, and the pods were replaced to read it.
    Reloaded,
    /// The pods were replaced and nothing else changed.
    Restarted,
}

impl Topic {
    const fn key(self) -> &'static str {
        match self {
            Self::Image => "release.changed.image",
            Self::Variables => "release.changed.variables",
            Self::Command => "release.changed.command",
            Self::HealthCheck => "release.changed.healthCheck",
            Self::Resources => "release.changed.resources",
            Self::Ports => "release.changed.ports",
            Self::Storage => "release.changed.storage",
            Self::Containers => "release.changed.containers",
            Self::Order => "release.changed.order",
            Self::Other => "release.changed.other",
            Self::Reloaded => "release.changed.reloaded",
            Self::Restarted => "release.changed.restarted",
        }
    }

    /// Whether it only replaces the pods, with the settings as they were.
    const fn only_replaces(self) -> bool {
        matches!(self, Self::Reloaded | Self::Restarted)
    }
}

struct Changed {
    topic: Topic,
    setting: Message,
    before: Option<String>,
    after: Option<String>,
}

/// The name of a workload's first release.
pub(crate) fn first() -> Vec<Message> {
    vec![Message::new("release.changed.first")]
}

/// What changed from `before` to `after`, one sentence for each topic, the most telling first.
pub(crate) fn sentences(before: &PodTemplateSpec, after: &PodTemplateSpec) -> Vec<Message> {
    let mut counts = BTreeMap::<Topic, usize>::new();
    for change in changes(before, after) {
        *counts.entry(change.topic).or_default() += 1;
    }
    if counts.len() > 1 {
        counts.remove(&Topic::Restarted);
    }
    counts
        .into_iter()
        .map(|(topic, count)| {
            let said = Message::new(topic.key());
            if matches!(topic, Topic::Variables | Topic::Other) {
                said.with("count", count.to_string())
            } else {
                said
            }
        })
        .collect()
}

/// The settings `this` has differently from `current`. Marks that only replace the pods are left
/// out.
pub(crate) fn differences(this: &PodTemplateSpec, current: &PodTemplateSpec) -> Vec<Difference> {
    changes(this, current)
        .into_iter()
        .filter(|c| !c.topic.only_replaces())
        .map(|c| Difference {
            setting: c.setting,
            this: c.before,
            current: c.after,
        })
        .collect()
}

fn changes(before: &PodTemplateSpec, after: &PodTemplateSpec) -> Vec<Changed> {
    let mut out = Changes::default();
    out.metadata(before, after);
    let (old, new) = (containers(before), containers(after));
    let several = old.len() > 1 || new.len() > 1;
    let entries: BTreeSet<&Entry> = old.keys().chain(new.keys()).collect();
    for entry in entries {
        let name = &entry.name;
        let container = || Message::new("release.setting.container").with("name", name.clone());
        match (old.get(entry), new.get(entry)) {
            (Some((was, a)), Some((is, b))) => {
                if was != is {
                    out.add(
                        Topic::Containers,
                        container(),
                        Some((*was).to_owned()),
                        Some((*is).to_owned()),
                    );
                }
                out.container = several.then(|| name.clone());
                out.containers(a, b);
                out.container = None;
            }
            (a, b) => {
                let image = |c: Option<&(&str, &Container)>| c.and_then(|(_, c)| c.image.clone());
                out.add(Topic::Containers, container(), image(a), image(b));
            }
        }
    }
    out.pod(before, after);
    out.found
}

/// Whether a field says nothing: absent, or an empty value of its type.
#[expect(
    clippy::disallowed_types,
    reason = "fields without a name here are compared as they are written"
)]
fn is_unset(value: Option<&serde_json::Value>) -> bool {
    use serde_json::Value;
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        Some(Value::Object(o)) => o.is_empty(),
        Some(Value::Bool(_) | Value::Number(_)) => false,
    }
}

fn annotation_topic(name: &str) -> Topic {
    match name {
        RESTARTED_AT => Topic::Restarted,
        RELOADED_FROM => Topic::Reloaded,
        name if name.starts_with(CHECKSUM) => Topic::Reloaded,
        _ => Topic::Other,
    }
}

/// An entry of a list by its name. Of entries with the same name, the last one counts, so `nth`
/// counts from the end.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Entry {
    name: String,
    nth: usize,
}

fn entries<'a>(names: impl DoubleEndedIterator<Item = &'a str>) -> Vec<Entry> {
    let mut seen = BTreeMap::<&str, usize>::new();
    let mut entries: Vec<Entry> = names
        .rev()
        .map(|name| {
            let count = seen.entry(name).or_default();
            *count += 1;
            Entry {
                name: name.to_owned(),
                nth: *count,
            }
        })
        .collect();
    entries.reverse();
    entries
}

fn by_entry<T: Clone>(list: Option<&Vec<T>>, name: fn(&T) -> &str) -> BTreeMap<Entry, T> {
    let list = list.map_or(&[][..], Vec::as_slice);
    entries(list.iter().map(name))
        .into_iter()
        .zip(list.iter().cloned())
        .collect()
}

/// The containers and init containers, each with the list it is in.
fn containers(template: &PodTemplateSpec) -> BTreeMap<Entry, (&'static str, &Container)> {
    let all: Vec<(&str, &Container)> = template
        .spec
        .iter()
        .flat_map(|s| {
            let init = s.init_containers.iter().flatten();
            init.map(|c| ("initContainers", c))
                .chain(s.containers.iter().map(|c| ("containers", c)))
        })
        .collect();
    entries(all.iter().map(|(_, c)| c.name.as_str()))
        .into_iter()
        .zip(all)
        .collect()
}

#[derive(Default)]
struct Changes {
    found: Vec<Changed>,
    /// The container that is compared, when there are several.
    container: Option<String>,
}

impl Changes {
    /// Adds the change of one setting, when there is one. `short` says a value in a few words.
    fn push<T: PartialEq + Serialize>(
        &mut self,
        topic: Topic,
        setting: Message,
        before: Option<&T>,
        after: Option<&T>,
        short: impl Fn(&T) -> String,
    ) {
        if before == after {
            return;
        }
        let (mut old, mut new) = (before.map(&short), after.map(&short));
        if old == new {
            (old, new) = (before.map(whole), after.map(whole));
        }
        self.add(topic, setting, old, new);
    }

    fn add(
        &mut self,
        topic: Topic,
        setting: Message,
        before: Option<String>,
        after: Option<String>,
    ) {
        let setting = match &self.container {
            Some(name) => setting.with("container", name.clone()),
            None => setting,
        };
        self.found.push(Changed {
            topic,
            setting,
            before,
            after,
        });
    }

    /// Adds a change of the order of the entries that both lists have.
    fn order<'a>(
        &mut self,
        setting: Message,
        before: impl DoubleEndedIterator<Item = &'a str>,
        after: impl DoubleEndedIterator<Item = &'a str>,
    ) {
        let (before, after) = (entries(before), entries(after));
        let shared = |list: &[Entry], other: &[Entry]| {
            list.iter()
                .filter(|entry| other.contains(entry))
                .map(|entry| entry.name.clone())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (old, new) = (shared(&before, &after), shared(&after, &before));
        if old != new {
            self.add(Topic::Order, setting, Some(old), Some(new));
        }
    }

    /// Compares two maps key by key; `setting` names a key.
    fn each<K: Ord, T: PartialEq + Serialize>(
        &mut self,
        topic: Topic,
        before: &BTreeMap<K, T>,
        after: &BTreeMap<K, T>,
        setting: impl Fn(&K) -> Message,
        short: impl Fn(&T) -> String,
    ) {
        let keys: BTreeSet<&K> = before.keys().chain(after.keys()).collect();
        for key in keys {
            self.push(topic, setting(key), before.get(key), after.get(key), &short);
        }
    }

    fn metadata(&mut self, before: &PodTemplateSpec, after: &PodTemplateSpec) {
        let annotations = |t: &PodTemplateSpec| {
            t.metadata
                .as_ref()
                .and_then(|m| m.annotations.clone())
                .unwrap_or_default()
        };
        let (old, new) = (annotations(before), annotations(after));
        let keys: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
        for key in keys {
            self.push(
                annotation_topic(key),
                field(&format!("metadata.annotations.{key}")),
                old.get(key),
                new.get(key),
                String::clone,
            );
        }
        let labels = |t: &PodTemplateSpec| {
            t.metadata
                .as_ref()
                .and_then(|m| m.labels.clone())
                .unwrap_or_default()
        };
        self.each(
            Topic::Other,
            &labels(before),
            &labels(after),
            |key| field(&format!("metadata.labels.{key}")),
            String::clone,
        );
        let rest = |t: &PodTemplateSpec| {
            let mut metadata = t.metadata.clone().unwrap_or_default();
            metadata.annotations = None;
            metadata.labels = None;
            metadata
        };
        self.fields("metadata.", &rest(before), &rest(after));
    }

    fn containers<'a>(&mut self, before: &'a Container, after: &'a Container) {
        self.push(
            Topic::Image,
            Message::new("release.setting.image"),
            before.image.as_ref(),
            after.image.as_ref(),
            String::clone,
        );
        self.variables(before, after);
        for (key, a, b) in [
            ("release.setting.command", &before.command, &after.command),
            ("release.setting.args", &before.args, &after.args),
        ] {
            self.push(
                Topic::Command,
                Message::new(key),
                a.as_ref(),
                b.as_ref(),
                |words| command_text(words),
            );
        }
        for (key, a, b) in [
            (
                "release.setting.readiness",
                &before.readiness_probe,
                &after.readiness_probe,
            ),
            (
                "release.setting.liveness",
                &before.liveness_probe,
                &after.liveness_probe,
            ),
            (
                "release.setting.startup",
                &before.startup_probe,
                &after.startup_probe,
            ),
        ] {
            self.push(
                Topic::HealthCheck,
                Message::new(key),
                a.as_ref(),
                b.as_ref(),
                |probe| {
                    let other = if a.as_ref() == Some(probe) { b } else { a };
                    probe_text(probe, other.as_ref())
                },
            );
        }
        self.each(
            Topic::Resources,
            &resources(before),
            &resources(after),
            |key| match key.as_str() {
                "requests.cpu" => Message::new("release.setting.cpuRequest"),
                "limits.cpu" => Message::new("release.setting.cpuLimit"),
                "requests.memory" => Message::new("release.setting.memoryRequest"),
                "limits.memory" => Message::new("release.setting.memoryLimit"),
                _ => field(&format!("resources.{key}")),
            },
            |quantity| quantity.0.clone(),
        );
        self.push(
            Topic::Ports,
            Message::new("release.setting.ports"),
            filled(before.ports.as_ref()),
            filled(after.ports.as_ref()),
            |ports| ports.iter().map(port).collect::<Vec<_>>().join(", "),
        );
        self.mounts(before, after);
        let rest = |c: &Container| Container {
            name: String::new(),
            image: None,
            env: None,
            env_from: None,
            command: None,
            args: None,
            readiness_probe: None,
            liveness_probe: None,
            startup_probe: None,
            resources: c.resources.clone().map(|r| ResourceRequirements {
                requests: None,
                limits: None,
                ..r
            }),
            ports: None,
            volume_mounts: None,
            ..c.clone()
        };
        self.fields("", &rest(before), &rest(after));
    }

    fn mounts<'a>(&mut self, before: &'a Container, after: &'a Container) {
        self.each(
            Topic::Storage,
            &mounts(before),
            &mounts(after),
            |path| Message::new("release.setting.mount").with("path", path.name.clone()),
            text,
        );
        let paths = |c: &'a Container| {
            c.volume_mounts
                .iter()
                .flatten()
                .map(|m| m.mount_path.as_str())
        };
        self.order(field("volumeMounts"), paths(before), paths(after));
    }

    fn variables<'a>(&mut self, before: &'a Container, after: &'a Container) {
        let (mut old, mut new) = (variables(before), variables(after));
        let reloader = |vars: &mut BTreeMap<Entry, EnvVar>| {
            vars.extract_if(.., |entry, _| is_reloader_variable(&entry.name))
                .collect::<Vec<_>>()
        };
        let (marked, marks) = (reloader(&mut old), reloader(&mut new));
        if marked != marks {
            self.add(Topic::Reloaded, field("env"), None, None);
        }
        self.each(
            Topic::Variables,
            &old,
            &new,
            |entry| Message::new("release.setting.variable").with("name", entry.name.clone()),
            variable_text,
        );
        // A variable reads only those before it, so the same ones in another order can differ.
        let in_order = |c: &'a Container| {
            let names = c.env.iter().flatten().map(|v| v.name.as_str());
            names.filter(|name| !is_reloader_variable(name))
        };
        self.order(
            Message::new("release.setting.variableOrder"),
            in_order(before),
            in_order(after),
        );
        self.push(
            Topic::Variables,
            Message::new("release.setting.variablesFrom"),
            filled(before.env_from.as_ref()),
            filled(after.env_from.as_ref()),
            |list| list.iter().map(source).collect::<Vec<_>>().join(", "),
        );
    }

    fn pod<'a>(&mut self, before: &'a PodTemplateSpec, after: &'a PodTemplateSpec) {
        let init = |t: &'a PodTemplateSpec| {
            let list = t
                .spec
                .iter()
                .flat_map(|s| s.init_containers.iter().flatten());
            list.map(|c| c.name.as_str())
        };
        // Init containers run one after the other.
        self.order(
            Message::new("release.setting.initContainerOrder"),
            init(before),
            init(after),
        );
        let main = |t: &'a PodTemplateSpec| {
            let list = t.spec.iter().flat_map(|s| &s.containers);
            list.map(|c| c.name.as_str())
        };
        self.order(
            Message::new("release.setting.containerOrder"),
            main(before),
            main(after),
        );
        let volumes = |t: &PodTemplateSpec| {
            let list = t.spec.as_ref().and_then(|s| s.volumes.as_ref());
            let mut volumes = by_entry(list, |v: &Volume| &v.name);
            for volume in volumes.values_mut() {
                volume.name = String::new();
            }
            volumes
        };
        self.each(
            Topic::Storage,
            &volumes(before),
            &volumes(after),
            |entry| Message::new("release.setting.volume").with("name", entry.name.clone()),
            text,
        );
        let names = |t: &'a PodTemplateSpec| {
            let list = t.spec.iter().flat_map(|s| s.volumes.iter().flatten());
            list.map(|v| v.name.as_str())
        };
        self.order(field("spec.volumes"), names(before), names(after));
        let rest = |t: &PodTemplateSpec| {
            let mut spec = t.spec.clone().unwrap_or_default();
            spec.containers = Vec::new();
            spec.init_containers = None;
            spec.volumes = None;
            spec
        };
        self.fields("spec.", &rest(before), &rest(after));
    }

    /// The fields without a name of their own, by path.
    fn fields<T: Serialize>(&mut self, at: &str, before: &T, after: &T) {
        self.each(
            Topic::Other,
            &top(before),
            &top(after),
            |name| field(&format!("{at}{name}")),
            String::clone,
        );
    }
}

fn field(path: &str) -> Message {
    Message::new("release.setting.field").with("path", path)
}

fn is_reloader_variable(name: &str) -> bool {
    name.starts_with(RELOADER_VARIABLE)
        && (name.ends_with("_CONFIGMAP") || name.ends_with("_SECRET"))
}

fn text<T: Serialize>(value: &T) -> String {
    top(value)
        .into_iter()
        .map(|(name, value)| format!("{name}: {value}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The set fields of an object, each as compact JSON, a plain string without its quotes.
#[expect(
    clippy::disallowed_types,
    reason = "fields without a name here are compared as they are written"
)]
fn top<T: Serialize>(value: &T) -> BTreeMap<String, String> {
    use serde_json::Value;
    let Ok(Value::Object(fields)) = serde_json::to_value(value) else {
        return BTreeMap::new();
    };
    fields
        .into_iter()
        .filter(|(_, value)| !is_unset(Some(value)))
        .map(|(name, value)| {
            let text = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            (name, text)
        })
        .collect()
}

/// The whole value as JSON.
fn whole<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

/// A list, when it has entries: an empty one is the same as none.
fn filled<T>(list: Option<&Vec<T>>) -> Option<&Vec<T>> {
    list.filter(|list| !list.is_empty())
}

fn variables(container: &Container) -> BTreeMap<Entry, EnvVar> {
    by_entry(container.env.as_ref(), |v| &v.name)
}

/// A variable's value as the template has it: a reference stays a reference.
fn variable_text(variable: &EnvVar) -> String {
    let Some(from) = &variable.value_from else {
        return variable.value.clone().unwrap_or_default();
    };
    match (
        &from.secret_key_ref,
        &from.config_map_key_ref,
        &from.field_ref,
    ) {
        (Some(key), ..) => format!("Secret {}/{}", key.name, key.key),
        (_, Some(key), _) => format!("ConfigMap {}/{}", key.name, key.key),
        (_, _, Some(field)) => field.field_path.clone(),
        (None, None, None) => text(from),
    }
}

fn source(from: &EnvFromSource) -> String {
    let prefix = from.prefix.as_deref().unwrap_or_default();
    match (&from.secret_ref, &from.config_map_ref) {
        (Some(secret), _) => format!("{prefix}Secret {}", secret.name),
        (_, Some(map)) => format!("{prefix}ConfigMap {}", map.name),
        (None, None) => text(from),
    }
}

fn resources(container: &Container) -> BTreeMap<String, Quantity> {
    let Some(resources) = &container.resources else {
        return BTreeMap::new();
    };
    [
        ("requests", &resources.requests),
        ("limits", &resources.limits),
    ]
    .into_iter()
    .flat_map(|(of, list)| {
        list.iter()
            .flatten()
            .map(move |(name, quantity)| (format!("{of}.{name}"), quantity.clone()))
    })
    .collect()
}

fn port(port: &ContainerPort) -> String {
    let mut said = port.container_port.to_string();
    if let Some(host) = port.host_port {
        said = format!("{host}:{said}");
    }
    if let Some(protocol) = port.protocol.as_deref().filter(|p| *p != "TCP") {
        said = format!("{said}/{protocol}");
    }
    match &port.name {
        Some(name) => format!("{said} ({name})"),
        None => said,
    }
}

fn mounts(container: &Container) -> BTreeMap<Entry, VolumeMount> {
    let mut mounts = by_entry(container.volume_mounts.as_ref(), |m| &m.mount_path);
    for mount in mounts.values_mut() {
        mount.mount_path = String::new();
    }
    mounts
}

fn port_text(port: &IntOrString) -> String {
    match port {
        IntOrString::Int(n) => n.to_string(),
        IntOrString::String(name) => name.clone(),
    }
}

/// The words of a command. A word that a space would split is in quotes, so two different
/// commands never read the same.
fn command_text(words: &[String]) -> String {
    let quoted = |word: &String| {
        let plain = !word.is_empty() && !word.contains(|c: char| c.is_whitespace() || c == '"');
        if plain {
            word.clone()
        } else {
            format!("{word:?}")
        }
    };
    words.iter().map(quoted).collect::<Vec<_>>().join(" ")
}

/// What a probe asks, and the other settings it has differently from `other`.
fn probe_text(probe: &Probe, other: Option<&Probe>) -> String {
    let asks = match (&probe.http_get, &probe.tcp_socket, &probe.grpc, &probe.exec) {
        (Some(http), ..) => format!(
            "{} :{}{}",
            http.scheme.as_deref().unwrap_or("HTTP"),
            port_text(&http.port),
            http.path.as_deref().unwrap_or("/")
        ),
        (_, Some(tcp), ..) => format!("TCP :{}", port_text(&tcp.port)),
        (_, _, Some(grpc), _) => format!("gRPC :{}", grpc.port),
        (.., Some(exec)) => exec
            .command
            .as_deref()
            .map_or_else(String::new, command_text),
        (None, None, None, None) => String::new(),
    };
    let rest = |p: &Probe| {
        let mut fields = top(p);
        for handler in ["httpGet", "tcpSocket", "grpc", "exec"] {
            fields.remove(handler);
        }
        let mut handler = p.http_get.as_ref().map_or_default(top);
        handler.extend(p.tcp_socket.as_ref().map_or_default(top));
        handler.extend(p.grpc.as_ref().map_or_default(top));
        for said in ["scheme", "port", "path"] {
            handler.remove(said);
        }
        fields.extend(handler);
        fields
    };
    let theirs = other.map_or_else(BTreeMap::new, rest);
    let mut said = vec![asks];
    if other.is_some() {
        said.extend(
            rest(probe)
                .into_iter()
                .filter(|(name, value)| theirs.get(name) != Some(value))
                .map(|(name, value)| format!("{name}: {value}")),
        );
    }
    said.join(", ")
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, from_value, json};

    use super::*;

    fn template(container: &Value) -> PodTemplateSpec {
        let mut whole = json!({"name": "web", "image": "shop/web:1"});
        for (key, value) in container.as_object().unwrap() {
            whole[key] = value.clone();
        }
        from_value(json!({"spec": {"containers": [whole]}})).unwrap()
    }

    fn keys(before: &PodTemplateSpec, after: &PodTemplateSpec) -> Vec<String> {
        sentences(before, after)
            .into_iter()
            .map(|m| m.key.trim_start_matches("release.changed.").to_owned())
            .collect()
    }

    fn only(before: &PodTemplateSpec, after: &PodTemplateSpec) -> Difference {
        let mut all = differences(before, after);
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    #[test]
    fn the_words_of_a_command_stay_apart() {
        let args = |words: &Value| template(&json!({"args": words}));
        let changed = only(
            &args(&json!(["--message", "hello world"])),
            &args(&json!(["--message", "hello", "world"])),
        );
        assert_eq!(changed.this.as_deref(), Some("--message \"hello world\""));
        assert_eq!(changed.current.as_deref(), Some("--message hello world"));
    }

    /// Every template that differs from `whole` in one place: a value changed, a field left out, a
    /// list in another order, or its last entry written twice.
    fn each_change(at: &Value) -> Vec<Value> {
        match at {
            Value::Object(fields) => fields
                .iter()
                .flat_map(|(name, value)| {
                    let mut without = fields.clone();
                    without.remove(name);
                    let within = each_change(value).into_iter().map(|changed| {
                        let mut fields = fields.clone();
                        fields.insert(name.clone(), changed);
                        fields
                    });
                    // `containers` and an entry's name are required.
                    let required = matches!(name.as_str(), "containers" | "name");
                    (!required)
                        .then_some(without)
                        .into_iter()
                        .chain(within)
                        .map(Value::Object)
                        .collect::<Vec<_>>()
                })
                .collect(),
            Value::Array(entries) => {
                let mut out = Vec::new();
                for (i, entry) in entries.iter().enumerate() {
                    out.extend(each_change(entry).into_iter().map(|changed| {
                        let mut entries = entries.clone();
                        entries[i] = changed;
                        Value::Array(entries)
                    }));
                }
                if entries.len() > 1 {
                    out.push(entries.iter().rev().cloned().collect());
                }
                let twice = entries.iter().chain(entries.last()).cloned();
                out.push(twice.collect());
                out
            }
            Value::String(text) => vec![json!(format!("{text}x"))],
            Value::Number(n) => vec![json!(n.as_i64().unwrap() + 1)],
            Value::Bool(on) => vec![json!(!on)],
            Value::Null => Vec::new(),
        }
    }

    #[test]
    fn two_different_templates_never_read_as_the_same() {
        let whole = json!({
            "metadata": {"annotations": {"team": "a"}, "labels": {"app": "web"}},
            "spec": {
                "serviceAccountName": "web",
                "nodeSelector": {"disk": "ssd"},
                "tolerations": [{"key": "gpu", "operator": "Exists"}, {"key": "spot"}],
                "initContainers": [{"name": "migrate", "image": "m"}, {"name": "seed", "image": "s"}],
                "containers": [{
                    "name": "web", "image": "shop/web:1", "command": ["run", "me"], "args": ["a b"],
                    "env": [
                        {"name": "A", "value": "1"},
                        {"name": "B", "valueFrom": {"secretKeyRef": {"name": "db", "key": "b", "optional": true}}},
                        {"name": "C", "valueFrom": {"configMapKeyRef": {"name": "db", "key": "c", "optional": true}}},
                        {"name": "D", "valueFrom": {"fieldRef": {"fieldPath": "f", "apiVersion": "v1"}}}],
                    "envFrom": [{"prefix": "P_", "secretRef": {"name": "s", "optional": true}},
                        {"configMapRef": {"name": "c", "optional": true}}],
                    "ports": [{"containerPort": 80, "hostPort": 80, "hostIP": "a", "name": "http", "protocol": "TCP"},
                        {"containerPort": 81}],
                    "resources": {"limits": {"cpu": "1", "memory": "1Gi", "gpu": "1"}, "requests": {"cpu": "1"},
                        "claims": [{"name": "c"}]},
                    "readinessProbe": {"httpGet": {"path": "/", "port": 80, "scheme": "HTTP", "host": "h",
                        "httpHeaders": [{"name": "Host", "value": "a"}]}, "periodSeconds": 1},
                    "livenessProbe": {"tcpSocket": {"port": 80, "host": "a"}, "timeoutSeconds": 1},
                    "startupProbe": {"grpc": {"port": 80, "service": "a"}},
                    "volumeMounts": [{"name": "data", "mountPath": "/d", "subPath": "s", "readOnly": true},
                        {"name": "data", "mountPath": "/e"}],
                    "securityContext": {"runAsUser": 1}
                }, {"name": "proxy", "image": "p", "livenessProbe": {"exec": {"command": ["true"]}}}],
                "volumes": [{"name": "data", "emptyDir": {"medium": "Memory"}},
                    {"name": "files", "configMap": {"name": "c", "defaultMode": 1}}]
            }
        });
        let before: PodTemplateSpec = from_value(whole.clone()).unwrap();
        for json in each_change(&whole) {
            let after: PodTemplateSpec = from_value(json.clone()).unwrap();
            if after == before {
                continue;
            }
            assert_ne!(sentences(&before, &after), [], "{json}");
            let found = differences(&before, &after);
            assert_ne!(found, [], "{json}");
            for d in &found {
                assert_ne!(d.this, d.current, "{d:?} in {json}");
            }
            // Another change hides none of them.
            let mut beside = after;
            beside.spec.get_or_insert_default().priority_class_name = Some("high".to_owned());
            for d in &found {
                assert!(differences(&before, &beside).contains(d), "{d:?} in {json}");
            }
        }
    }

    #[test]
    fn a_container_that_no_longer_runs_first_is_a_change_beside_any_other() {
        let with = |init: Value, main: Value| -> PodTemplateSpec {
            from_value(json!({"spec": {"initContainers": init, "containers": main}})).unwrap()
        };
        let job = json!({"name": "job", "image": "j"});
        let web = |image: &str| json!({"name": "web", "image": image});
        let before = with(json!([job]), json!([web("a")]));
        let after = with(json!([]), json!([web("b"), job]));
        assert_eq!(keys(&before, &after), ["image", "containers"]);
        let found = differences(&before, &after);
        let moved = found
            .iter()
            .find(|d| d.setting.params.get("name").is_some_and(|n| n == "job"));
        let moved = moved.unwrap();
        assert_eq!(moved.this.as_deref(), Some("initContainers"));
        assert_eq!(moved.current.as_deref(), Some("containers"));
        assert_eq!(found.len(), 2, "{found:?}");
    }

    #[test]
    fn a_variable_set_twice_shows_the_value_that_changed() {
        let env = |first: &str| {
            template(&json!({"image": first, "env": [
                {"name": "A", "value": first}, {"name": "B", "value": "$(A)"},
                {"name": "A", "value": "last"}]}))
        };
        assert_eq!(keys(&env("1"), &env("2")), ["image", "variables"]);
        let found = differences(&env("1"), &env("2"));
        assert_eq!(found[1].setting.params["name"], "A");
        assert_eq!(found[1].current.as_deref(), Some("2"));
    }

    #[test]
    fn the_same_entries_in_another_order_are_a_change_of_order() {
        let env = |names: [&str; 2]| {
            template(&json!({"env": names.map(|name| json!({"name": name, "value": "1"}))}))
        };
        let init = |names: [&str; 2]| -> PodTemplateSpec {
            let init = names.map(|name| json!({"name": name, "image": "i"}));
            from_value(json!({"spec": {"initContainers": init, "containers": []}})).unwrap()
        };
        for (before, after, setting) in [
            (env(["a", "b"]), env(["b", "a"]), "variableOrder"),
            (init(["a", "b"]), init(["b", "a"]), "initContainerOrder"),
        ] {
            assert_eq!(keys(&before, &after), ["order"]);
            let changed = only(&before, &after);
            assert_eq!(changed.setting.key, format!("release.setting.{setting}"));
            assert_eq!(changed.this.as_deref(), Some("a, b"));
            assert_eq!(changed.current.as_deref(), Some("b, a"));
        }
    }

    #[test]
    fn a_release_is_named_by_each_topic_that_changed() {
        let before =
            template(&json!({"env": [{"name": "A", "value": "1"}, {"name": "B", "value": "1"}]}));
        let after = template(&json!({"image": "shop/web:2",
            "env": [{"name": "A", "value": "2"}, {"name": "C", "value": "1"}]}));
        let said = sentences(&before, &after);
        assert_eq!(keys(&before, &after), ["image", "variables"]);
        assert_eq!(said[1].params["count"], "3");
    }

    #[test]
    fn a_secret_shows_as_its_reference() {
        let from = |key: &str| {
            template(&json!({"env": [{"name": "PASSWORD",
                "valueFrom": {"secretKeyRef": {"name": "db", "key": key}}}]}))
        };
        let found = only(&from("old"), &from("new"));
        assert_eq!(found.setting.params["name"], "PASSWORD");
        assert_eq!(found.this.as_deref(), Some("Secret db/old"));
        assert_eq!(found.current.as_deref(), Some("Secret db/new"));
    }

    #[test]
    fn a_restart_is_named_only_when_nothing_else_changed() {
        let at = |time: &str, image: &str| {
            let mut t = template(&json!({"image": image}));
            t.metadata = from_value(json!({"annotations": {RESTARTED_AT: time}})).unwrap();
            t
        };
        assert_eq!(keys(&at("1", "a"), &at("2", "a")), ["restarted"]);
        assert_eq!(keys(&at("1", "a"), &at("2", "b")), ["image"]);
        assert_eq!(differences(&at("1", "a"), &at("2", "a")), []);
    }

    #[test]
    fn reloader_replacing_the_pods_is_not_a_changed_variable() {
        let mark = |hash: &str| {
            template(&json!({"env": [{"name": "STAKATER_WEB_FILES_CONFIGMAP", "value": hash}]}))
        };
        assert_eq!(keys(&mark("1"), &mark("2")), ["reloaded"]);
        assert_eq!(differences(&mark("1"), &mark("2")), []);
    }

    #[test]
    fn a_probe_shows_what_it_asks_and_the_timings_that_differ() {
        let probe = |path: &str, period: i32| {
            template(
                &json!({"readinessProbe": {"httpGet": {"path": path, "port": 8080},
                "periodSeconds": period, "timeoutSeconds": 1}}),
            )
        };
        let found = only(&probe("/", 10), &probe("/", 5));
        assert_eq!(
            found.this.as_deref(),
            Some("HTTP :8080/, periodSeconds: 10")
        );
        assert_eq!(
            found.current.as_deref(),
            Some("HTTP :8080/, periodSeconds: 5")
        );
        let added = only(&template(&json!({})), &probe("/healthz", 5));
        assert_eq!(
            (added.this.as_deref(), added.current.as_deref()),
            (None, Some("HTTP :8080/healthz"))
        );
    }

    #[test]
    fn a_field_without_a_name_is_given_by_its_path() {
        let with = |name: &str| -> PodTemplateSpec {
            from_value(json!({"spec": {"containers": [], "serviceAccountName": name}})).unwrap()
        };
        assert_eq!(keys(&with("a"), &with("b")), ["other"]);
        let found = only(&with("a"), &with("b"));
        assert_eq!(found.setting.params["path"], "spec.serviceAccountName");
    }

    #[test]
    fn a_setting_names_its_container_when_there_are_several() {
        let two = |image: &str| -> PodTemplateSpec {
            from_value(json!({"spec": {"containers": [
                {"name": "web", "image": image}, {"name": "proxy", "image": "p"}]}}))
            .unwrap()
        };
        assert_eq!(
            only(&two("a"), &two("b")).setting.params["container"],
            "web"
        );
        let found = only(&template(&json!({"image": "a"})), &two("a"));
        assert_eq!(found.setting.key, "release.setting.container");
        assert_eq!(found.setting.params["name"], "proxy");
    }
}
