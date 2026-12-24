//! What differs between two pod templates of a workload, setting by setting, and the sentences that
//! name a release by it.
//!
//! The settings themselves are compared, never their text. A short text shows a value, and the
//! whole value shows where two short texts read the same.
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
            Self::Other => "release.changed.other",
            Self::Reloaded => "release.changed.reloaded",
            Self::Restarted => "release.changed.restarted",
        }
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
        .filter(|c| !matches!(c.topic, Topic::Reloaded | Topic::Restarted))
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
    let names: BTreeSet<&str> = old.keys().chain(new.keys()).copied().collect();
    for name in names {
        out.container = several.then(|| name.to_owned());
        match (old.get(name), new.get(name)) {
            (Some(a), Some(b)) => out.containers(a, b),
            (a, b) => {
                out.container = None;
                let image = |c: Option<&&Container>| c.and_then(|c| c.image.clone());
                out.add(
                    Topic::Containers,
                    Message::new("release.setting.container").with("name", name),
                    image(a),
                    image(b),
                );
            }
        }
    }
    out.container = None;
    out.pod(before, after);
    out.found
}

/// The containers and init containers by name.
fn containers(template: &PodTemplateSpec) -> BTreeMap<&str, &Container> {
    template
        .spec
        .iter()
        .flat_map(|s| s.init_containers.iter().flatten().chain(&s.containers))
        .map(|c| (c.name.as_str(), c))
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

    /// Adds a change of the order of what both releases have.
    fn order(&mut self, topic: Topic, path: &str, before: String, after: String) {
        if before != after {
            self.add(topic, field(path), Some(before), Some(after));
        }
    }

    /// Compares two maps key by key; `setting` names a key.
    fn each<T: PartialEq + Serialize>(
        &mut self,
        topic: Topic,
        before: &BTreeMap<String, T>,
        after: &BTreeMap<String, T>,
        setting: impl Fn(&str) -> Message,
        short: impl Fn(&T) -> String,
    ) {
        let keys: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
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
            let topic = match key.as_str() {
                RESTARTED_AT => Topic::Restarted,
                RELOADED_FROM => Topic::Reloaded,
                k if k.starts_with(CHECKSUM) => Topic::Reloaded,
                _ => Topic::Other,
            };
            self.push(
                topic,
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
    }

    fn containers(&mut self, before: &Container, after: &Container) {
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
            if a != b {
                self.add(
                    Topic::HealthCheck,
                    Message::new(key),
                    a.as_ref().map(|p| probe_text(p, b.as_ref())),
                    b.as_ref().map(|p| probe_text(p, a.as_ref())),
                );
            }
        }
        self.each(
            Topic::Resources,
            &resources(before),
            &resources(after),
            |key| match key {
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
        self.each(
            Topic::Storage,
            &mounts(before),
            &mounts(after),
            |path| Message::new("release.setting.mount").with("path", path),
            text,
        );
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

    fn variables(&mut self, before: &Container, after: &Container) {
        let (mut old, mut new) = (variables(before), variables(after));
        let reloader = |vars: &mut BTreeMap<String, EnvVar>| {
            vars.extract_if(.., |name, _| is_reloader_variable(name))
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
            |name| Message::new("release.setting.variable").with("name", name),
            variable_text,
        );
        // A variable reads only those before it, so the same ones in another order can differ.
        let in_both = |name: &str| old.contains_key(name) && new.contains_key(name);
        self.order(
            Topic::Variables,
            "env",
            names(before.env.iter().flatten().map(|v| &v.name), in_both),
            names(after.env.iter().flatten().map(|v| &v.name), in_both),
        );
        self.push(
            Topic::Variables,
            Message::new("release.setting.variablesFrom"),
            filled(before.env_from.as_ref()),
            filled(after.env_from.as_ref()),
            |list| list.iter().map(source).collect::<Vec<_>>().join(", "),
        );
    }

    fn pod(&mut self, before: &PodTemplateSpec, after: &PodTemplateSpec) {
        // Init containers run one after the other.
        let (old, new) = (containers(before), containers(after));
        let in_both = |name: &str| old.contains_key(name) && new.contains_key(name);
        let init = |t: &PodTemplateSpec| {
            let list = t
                .spec
                .iter()
                .flat_map(|s| s.init_containers.iter().flatten());
            names(list.map(|c| &c.name), in_both)
        };
        self.order(
            Topic::Other,
            "spec.initContainers",
            init(before),
            init(after),
        );
        let volumes = |t: &PodTemplateSpec| -> BTreeMap<String, Volume> {
            t.spec
                .iter()
                .flat_map(|s| s.volumes.iter().flatten())
                .map(|v| {
                    let mut source = v.clone();
                    source.name = String::new();
                    (v.name.clone(), source)
                })
                .collect()
        };
        self.each(
            Topic::Storage,
            &volumes(before),
            &volumes(after),
            |name| Message::new("release.setting.volume").with("name", name),
            text,
        );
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
        .filter(|(_, value)| match value {
            Value::Null => false,
            Value::String(s) => !s.is_empty(),
            Value::Array(a) => !a.is_empty(),
            Value::Object(o) => !o.is_empty(),
            Value::Bool(_) | Value::Number(_) => true,
        })
        .map(|(name, value)| {
            let text = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            (name, text)
        })
        .collect()
}

/// The names that `keep` accepts, in their order.
fn names<'a>(all: impl Iterator<Item = &'a String>, keep: impl Fn(&str) -> bool) -> String {
    all.filter(|name| keep(name))
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The whole value as JSON.
fn whole<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

/// A list, when it has entries: an empty one is the same as none.
fn filled<T>(list: Option<&Vec<T>>) -> Option<&Vec<T>> {
    list.filter(|list| !list.is_empty())
}

fn variables(container: &Container) -> BTreeMap<String, EnvVar> {
    container
        .env
        .iter()
        .flatten()
        .map(|v| (v.name.clone(), v.clone()))
        .collect()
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

fn mounts(container: &Container) -> BTreeMap<String, VolumeMount> {
    container
        .volume_mounts
        .iter()
        .flatten()
        .map(|m| {
            let mut rest = m.clone();
            rest.mount_path = String::new();
            (m.mount_path.clone(), rest)
        })
        .collect()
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

    #[test]
    fn a_health_check_shows_each_field_that_differs() {
        let probe = |handler: Value| template(&json!({"readinessProbe": handler}));
        for (before, after, shown) in [
            (
                json!({"httpGet": {"port": 80, "httpHeaders": [{"name": "Host", "value": "a"}]}}),
                json!({"httpGet": {"port": 80, "httpHeaders": [{"name": "Host", "value": "b"}]}}),
                "httpHeaders",
            ),
            (
                json!({"tcpSocket": {"port": 80, "host": "a"}}),
                json!({"tcpSocket": {"port": 80, "host": "b"}}),
                "host: a",
            ),
            (
                json!({"grpc": {"port": 80, "service": "a"}}),
                json!({"grpc": {"port": 80, "service": "b"}}),
                "service: a",
            ),
        ] {
            let changed = only(&probe(before), &probe(after));
            assert_ne!(changed.this, changed.current);
            assert!(changed.this.unwrap().contains(shown));
        }
    }

    #[test]
    fn variables_in_another_order_are_a_change() {
        let a = json!({"name": "A", "value": "1"});
        let b = json!({"name": "B", "value": "$(A)"});
        let changed = only(
            &template(&json!({"env": [a, b]})),
            &template(&json!({"env": [b, a]})),
        );
        assert_eq!(changed.this.as_deref(), Some("A, B"));
        assert_eq!(changed.current.as_deref(), Some("B, A"));
    }

    #[test]
    fn a_change_that_the_short_text_leaves_out_shows_the_whole_value() {
        let secret = |optional: bool| {
            json!({"env": [{"name": "A", "valueFrom":
                {"secretKeyRef": {"name": "db", "key": "a", "optional": optional}}}]})
        };
        let from = |optional: bool| json!({"envFrom": [{"configMapRef": {"name": "app", "optional": optional}}]});
        let port =
            |ip: &str| json!({"ports": [{"containerPort": 80, "hostPort": 80, "hostIP": ip}]});
        for (before, after, shown) in [
            (secret(false), secret(true), "\"optional\":false"),
            (from(false), from(true), "\"optional\":false"),
            (port("127.0.0.1"), port("0.0.0.0"), "127.0.0.1"),
        ] {
            let changed = only(&template(&before), &template(&after));
            assert_ne!(changed.this, changed.current);
            assert!(changed.this.unwrap().contains(shown));
        }
    }

    #[test]
    fn init_containers_in_another_order_are_a_change() {
        let with = |names: [&str; 2]| -> PodTemplateSpec {
            let init = names.map(|name| json!({"name": name, "image": "i"}));
            from_value(json!({"spec": {"initContainers": init, "containers": []}})).unwrap()
        };
        let changed = only(&with(["migrate", "seed"]), &with(["seed", "migrate"]));
        assert_eq!(changed.setting.params["path"], "spec.initContainers");
        assert_eq!(changed.this.as_deref(), Some("migrate, seed"));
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
