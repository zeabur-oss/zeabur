//! Which level of the Pod Security Standards [k8s-pss] a pod spec meets, by the rules that
//! kube-apiserver v1.38 applies [k8s-psa].
//!
//! For a pod with `hostUsers: false` the answer is stricter than the server's. The rules for
//! Windows, for `cgroupOptions` (not in the types that Zeabur reads pods with) and for the
//! annotations of old versions are left out.
//!
//! [k8s-pss]: https://kubernetes.io/docs/concepts/security/pod-security-standards/
//! [k8s-psa]: https://github.com/kubernetes/kubernetes/tree/v1.38.0/staging/src/k8s.io/pod-security-admission/policy

use k8s_openapi::api::core::v1::{
    AppArmorProfile, Container, LifecycleHandler, PodSpec, Probe, SELinuxOptions, SeccompProfile,
    SecurityContext, Volume,
};
use zeabur_model::PodSecurityLevel::{self, Baseline, Privileged, Restricted};
use zeabur_model::PodSecuritySetting;

/// The capabilities that `baseline` lets a container add.
const BASELINE_CAPABILITIES: [&str; 13] = [
    "AUDIT_WRITE",
    "CHOWN",
    "DAC_OVERRIDE",
    "FOWNER",
    "FSETID",
    "KILL",
    "MKNOD",
    RESTRICTED_CAPABILITY,
    "SETFCAP",
    "SETGID",
    "SETPCAP",
    "SETUID",
    "SYS_CHROOT",
];

/// The only capability that `restricted` lets a container add.
pub const RESTRICTED_CAPABILITY: &str = "NET_BIND_SERVICE";

const BASELINE_SYSCTLS: [&str; 14] = [
    "kernel.shm_rmid_forced",
    "net.ipv4.ip_local_port_range",
    "net.ipv4.ip_local_reserved_ports",
    "net.ipv4.ip_unprivileged_port_start",
    "net.ipv4.ping_group_range",
    "net.ipv4.tcp_fin_timeout",
    "net.ipv4.tcp_keepalive_intvl",
    "net.ipv4.tcp_keepalive_probes",
    "net.ipv4.tcp_keepalive_time",
    "net.ipv4.tcp_notsent_lowat",
    "net.ipv4.tcp_rmem",
    "net.ipv4.tcp_slow_start_after_idle",
    "net.ipv4.tcp_syncookies",
    "net.ipv4.tcp_wmem",
];

const SELINUX_TYPES: [&str; 5] = [
    "",
    "container_t",
    "container_init_t",
    "container_kvm_t",
    "container_engine_t",
];

/// A setting that breaks a level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// The least strict level that refuses it. A stricter level refuses it too.
    pub level: PodSecurityLevel,
    /// The setting.
    pub setting: PodSecuritySetting,
}

impl Violation {
    fn set(level: PodSecurityLevel, container: Option<&str>, field: &str, value: &str) -> Self {
        let mut violation = Self::unset(level, container, field);
        violation.setting.value = Some(value.to_owned());
        violation
    }

    fn unset(level: PodSecurityLevel, container: Option<&str>, field: &str) -> Self {
        Self {
            level,
            setting: PodSecuritySetting {
                container: container.map(str::to_owned),
                field: field.to_owned(),
                value: None,
            },
        }
    }

    /// Whether the setting lets the pod reach its node: a namespace or a path of the host, a
    /// privileged container, or a capability that `baseline` refuses.
    #[must_use]
    pub fn reaches_host(&self) -> bool {
        self.level == Baseline
            && matches!(
                self.setting.field.as_str(),
                "hostNetwork"
                    | "hostPID"
                    | "hostIPC"
                    | "privileged"
                    | "capabilities.add"
                    | "volumes.hostPath"
            )
    }
}

/// Every setting of `spec` that breaks `baseline` or `restricted`, the pod's own first.
#[must_use]
pub fn violations(spec: &PodSpec) -> Vec<Violation> {
    let mut found = Vec::new();
    pod_rules(spec, &mut found);
    for container in containers(spec) {
        context_rules(
            &container.name,
            container.security_context.as_ref(),
            &mut found,
        );
        container_rules(container, &mut found);
    }
    unset_rules(spec, &mut found);
    found
}

/// The strictest level whose rules `violations` do not break.
#[must_use]
pub fn level(violations: &[Violation]) -> PodSecurityLevel {
    match violations.iter().map(|v| v.level).min() {
        None => Restricted,
        Some(Restricted) => Baseline,
        Some(Baseline | Privileged) => Privileged,
    }
}

/// The init containers and the containers. A pod template has no ephemeral containers.
fn containers(spec: &PodSpec) -> impl Iterator<Item = &Container> {
    spec.init_containers
        .iter()
        .flatten()
        .chain(&spec.containers)
}

fn pod_rules(spec: &PodSpec, found: &mut Vec<Violation>) {
    let host_namespaces = [
        ("hostNetwork", spec.host_network),
        ("hostPID", spec.host_pid),
        ("hostIPC", spec.host_ipc),
    ];
    for (field, shared) in host_namespaces {
        if shared == Some(true) {
            found.push(Violation::set(Baseline, None, field, "true"));
        }
    }
    for volume in spec.volumes.iter().flatten() {
        if let Some((level, field)) = refused_volume(volume) {
            found.push(Violation::set(level, None, field, &volume.name));
        }
    }
    let Some(own) = &spec.security_context else {
        return;
    };
    for sysctl in own.sysctls.iter().flatten() {
        if !BASELINE_SYSCTLS.contains(&sysctl.name.as_str()) {
            found.push(Violation::set(Baseline, None, "sysctls.name", &sysctl.name));
        }
    }
    shared_rules(
        None,
        own.app_armor_profile.as_ref(),
        own.se_linux_options.as_ref(),
        own.seccomp_profile.as_ref(),
        found,
    );
    user_rules(None, own.run_as_non_root, own.run_as_user, found);
}

/// The rules for a container's `securityContext`.
fn context_rules(name: &str, context: Option<&SecurityContext>, found: &mut Vec<Violation>) {
    let mut refuse = |level, field: &str, value: &str| {
        found.push(Violation::set(level, Some(name), field, value));
    };
    let own = context.cloned().unwrap_or_default();
    if own.privileged == Some(true) {
        refuse(Baseline, "privileged", "true");
    }
    let capabilities = own.capabilities.unwrap_or_default();
    for added in capabilities.add.iter().flatten() {
        if !BASELINE_CAPABILITIES.contains(&added.as_str()) {
            refuse(Baseline, "capabilities.add", added);
        } else if added != RESTRICTED_CAPABILITY {
            refuse(Restricted, "capabilities.add", added);
        }
    }
    if let Some(mount) = own.proc_mount.filter(|mount| mount != "Default") {
        refuse(Baseline, "procMount", &mount);
    }
    if own.allow_privilege_escalation == Some(true) {
        refuse(Restricted, "allowPrivilegeEscalation", "true");
    }
    let required = [
        (
            "capabilities.drop",
            capabilities.drop.iter().flatten().any(|name| name == "ALL"),
        ),
        (
            "allowPrivilegeEscalation",
            own.allow_privilege_escalation.is_some(),
        ),
    ];
    for (field, set) in required {
        if !set {
            found.push(Violation::unset(Restricted, Some(name), field));
        }
    }
    shared_rules(
        Some(name),
        own.app_armor_profile.as_ref(),
        own.se_linux_options.as_ref(),
        own.seccomp_profile.as_ref(),
        found,
    );
    user_rules(Some(name), own.run_as_non_root, own.run_as_user, found);
}

/// The rules for the profiles that the pod and each container can set.
fn shared_rules(
    container: Option<&str>,
    app_armor: Option<&AppArmorProfile>,
    se_linux: Option<&SELinuxOptions>,
    seccomp: Option<&SeccompProfile>,
    found: &mut Vec<Violation>,
) {
    let profiles = [
        ("appArmorProfile.type", app_armor.map(|p| p.type_.as_str())),
        ("seccompProfile.type", seccomp.map(|p| p.type_.as_str())),
    ];
    for (field, type_) in profiles {
        if let Some(type_) = type_.filter(|type_| !confines(type_)) {
            found.push(Violation::set(Baseline, container, field, type_));
        }
    }
    let Some(options) = se_linux else { return };
    let type_ = options.type_.as_deref().unwrap_or_default();
    if !SELINUX_TYPES.contains(&type_) {
        found.push(Violation::set(
            Baseline,
            container,
            "seLinuxOptions.type",
            type_,
        ));
    }
    let custom = [
        ("seLinuxOptions.user", &options.user),
        ("seLinuxOptions.role", &options.role),
    ];
    for (field, value) in custom {
        if let Some(value) = value.as_ref().filter(|value| !value.is_empty()) {
            found.push(Violation::set(Baseline, container, field, value));
        }
    }
}

fn user_rules(
    container: Option<&str>,
    non_root: Option<bool>,
    user: Option<i64>,
    found: &mut Vec<Violation>,
) {
    if non_root == Some(false) {
        found.push(Violation::set(
            Restricted,
            container,
            "runAsNonRoot",
            "false",
        ));
    }
    if user == Some(0) {
        found.push(Violation::set(Restricted, container, "runAsUser", "0"));
    }
}

/// The rules for a container's ports, probes and lifecycle handlers.
fn container_rules(container: &Container, found: &mut Vec<Violation>) {
    let mut refuse = |field: &str, value: &str| {
        found.push(Violation::set(
            Baseline,
            Some(&container.name),
            field,
            value,
        ));
    };
    for port in container.ports.iter().flatten() {
        if let Some(port) = port.host_port.filter(|port| *port != 0) {
            refuse("ports.hostPort", &port.to_string());
        }
    }
    let probes = [
        ("livenessProbe", &container.liveness_probe),
        ("readinessProbe", &container.readiness_probe),
        ("startupProbe", &container.startup_probe),
    ];
    let handlers = container
        .lifecycle
        .iter()
        .flat_map(|l| {
            [
                ("lifecycle.postStart", &l.post_start),
                ("lifecycle.preStop", &l.pre_stop),
            ]
        })
        .flat_map(|(at, handler)| handler.iter().map(move |h| (at, handler_hosts(h))));
    let hosts = probes
        .into_iter()
        .flat_map(|(at, probe)| probe.iter().map(move |p| (at, probe_hosts(p))))
        .chain(handlers);
    for (at, [http, tcp]) in hosts {
        for (action, host) in [("httpGet", http), ("tcpSocket", tcp)] {
            if let Some(host) = host.filter(|host| !host.is_empty()) {
                refuse(&format!("{at}.{action}.host"), host);
            }
        }
    }
}

fn probe_hosts(probe: &Probe) -> [Option<&str>; 2] {
    [
        probe.http_get.as_ref().and_then(|a| a.host.as_deref()),
        probe.tcp_socket.as_ref().and_then(|a| a.host.as_deref()),
    ]
}

fn handler_hosts(handler: &LifecycleHandler) -> [Option<&str>; 2] {
    [
        handler.http_get.as_ref().and_then(|a| a.host.as_deref()),
        handler.tcp_socket.as_ref().and_then(|a| a.host.as_deref()),
    ]
}

/// What `restricted` requires on the pod, or else on every container.
fn unset_rules(spec: &PodSpec, found: &mut Vec<Violation>) {
    let pod = spec.security_context.as_ref();
    let some_container_leaves = |set: fn(&SecurityContext) -> bool| {
        containers(spec).any(|c| !c.security_context.as_ref().is_some_and(set))
    };
    if pod.and_then(|p| p.run_as_non_root).is_none()
        && some_container_leaves(|own| own.run_as_non_root.is_some())
    {
        found.push(Violation::unset(Restricted, None, "runAsNonRoot"));
    }
    if pod.and_then(|p| p.seccomp_profile.as_ref()).is_none()
        && some_container_leaves(|own| own.seccomp_profile.is_some())
    {
        found.push(Violation::unset(Restricted, None, "seccompProfile.type"));
    }
}

fn confines(profile: &str) -> bool {
    matches!(profile, "RuntimeDefault" | "Localhost")
}

/// The level that refuses the source of `volume`, and the source's field.
fn refused_volume(volume: &Volume) -> Option<(PodSecurityLevel, &'static str)> {
    if volume.host_path.is_some() {
        return Some((Baseline, "volumes.hostPath"));
    }
    let allowed = volume.config_map.is_some()
        || volume.csi.is_some()
        || volume.downward_api.is_some()
        || volume.empty_dir.is_some()
        || volume.ephemeral.is_some()
        || volume.image.is_some()
        || volume.persistent_volume_claim.is_some()
        || volume.projected.is_some()
        || volume.secret.is_some();
    if allowed {
        return None;
    }
    let refused = [
        (
            "volumes.gcePersistentDisk",
            volume.gce_persistent_disk.is_some(),
        ),
        (
            "volumes.awsElasticBlockStore",
            volume.aws_elastic_block_store.is_some(),
        ),
        ("volumes.gitRepo", volume.git_repo.is_some()),
        ("volumes.nfs", volume.nfs.is_some()),
        ("volumes.iscsi", volume.iscsi.is_some()),
        ("volumes.glusterfs", volume.glusterfs.is_some()),
        ("volumes.rbd", volume.rbd.is_some()),
        ("volumes.flexVolume", volume.flex_volume.is_some()),
        ("volumes.cinder", volume.cinder.is_some()),
        ("volumes.cephfs", volume.cephfs.is_some()),
        ("volumes.flocker", volume.flocker.is_some()),
        ("volumes.fc", volume.fc.is_some()),
        ("volumes.azureFile", volume.azure_file.is_some()),
        ("volumes.vsphereVolume", volume.vsphere_volume.is_some()),
        ("volumes.quobyte", volume.quobyte.is_some()),
        ("volumes.azureDisk", volume.azure_disk.is_some()),
        (
            "volumes.photonPersistentDisk",
            volume.photon_persistent_disk.is_some(),
        ),
        ("volumes.portworxVolume", volume.portworx_volume.is_some()),
        ("volumes.scaleIO", volume.scale_io.is_some()),
        ("volumes.storageos", volume.storageos.is_some()),
    ];
    let field = refused
        .into_iter()
        .find_map(|(field, set)| set.then_some(field));
    Some((Restricted, field.unwrap_or("volumes")))
}

#[cfg(test)]
mod tests {
    use k8s_openapi::api::core::v1::PodSpec;
    use serde_json::{Value, json};
    use zeabur_model::PodSecurityLevel::{self, Baseline, Privileged, Restricted};

    use super::{level, violations};

    /// The level that refuses a setting, its name, a change that makes it, and the twin that does
    /// not.
    const RULES: &[(PodSecurityLevel, &str, &str, &str)] = &[
        (
            Baseline,
            "hostNetwork: true",
            r#"{"hostNetwork": true}"#,
            r#"{"hostNetwork": false}"#,
        ),
        (
            Baseline,
            "hostPID: true",
            r#"{"hostPID": true}"#,
            r#"{"hostPID": false}"#,
        ),
        (
            Baseline,
            "hostIPC: true",
            r#"{"hostIPC": true}"#,
            r#"{"hostIPC": false}"#,
        ),
        (
            Baseline,
            "volumes.hostPath: data",
            r#"{"volumes": [{"name": "data", "hostPath": {"path": "/var/log"}}]}"#,
            r#"{"volumes": [{"name": "data", "emptyDir": {}}]}"#,
        ),
        (
            Baseline,
            "app privileged: true",
            r#"{"own": {"securityContext": {"privileged": true}}}"#,
            r#"{"own": {"securityContext": {"privileged": false}}}"#,
        ),
        (
            Baseline,
            "app capabilities.add: SYS_ADMIN",
            r#"{"own": {"securityContext": {"capabilities": {"add": ["SYS_ADMIN"]}}}}"#,
            r#"{"own": {"securityContext": {"capabilities": {"add": []}}}}"#,
        ),
        (
            Baseline,
            "app ports.hostPort: 80",
            r#"{"own": {"ports": [{"containerPort": 80, "hostPort": 80}]}}"#,
            r#"{"own": {"ports": [{"containerPort": 80, "hostPort": 0}]}}"#,
        ),
        (
            Baseline,
            "app livenessProbe.httpGet.host: 10.0.0.1",
            r#"{"own": {"livenessProbe": {"httpGet": {"port": 80, "host": "10.0.0.1"}}}}"#,
            r#"{"own": {"livenessProbe": {"httpGet": {"port": 80, "host": ""}}}}"#,
        ),
        (
            Baseline,
            "app readinessProbe.tcpSocket.host: 10.0.0.1",
            r#"{"own": {"readinessProbe": {"tcpSocket": {"port": 80, "host": "10.0.0.1"}}}}"#,
            r#"{"own": {"readinessProbe": {"tcpSocket": {"port": 80, "host": ""}}}}"#,
        ),
        (
            Baseline,
            "app startupProbe.httpGet.host: 10.0.0.1",
            r#"{"own": {"startupProbe": {"httpGet": {"port": 80, "host": "10.0.0.1"}}}}"#,
            r#"{"own": {"startupProbe": {"httpGet": {"port": 80, "host": ""}}}}"#,
        ),
        (
            Baseline,
            "app lifecycle.postStart.httpGet.host: 10.0.0.1",
            r#"{"own": {"lifecycle": {"postStart": {"httpGet": {"port": 80, "host": "10.0.0.1"}}}}}"#,
            r#"{"own": {"lifecycle": {"postStart": {"httpGet": {"port": 80, "host": ""}}}}}"#,
        ),
        (
            Baseline,
            "app lifecycle.preStop.tcpSocket.host: 10.0.0.1",
            r#"{"own": {"lifecycle": {"preStop": {"tcpSocket": {"port": 80, "host": "10.0.0.1"}}}}}"#,
            r#"{"own": {"lifecycle": {"preStop": {"tcpSocket": {"port": 80, "host": ""}}}}}"#,
        ),
        (
            Baseline,
            "app procMount: Unmasked",
            r#"{"own": {"securityContext": {"procMount": "Unmasked"}}}"#,
            r#"{"own": {"securityContext": {"procMount": "Default"}}}"#,
        ),
        (
            Baseline,
            "appArmorProfile.type: Unconfined",
            r#"{"securityContext": {"appArmorProfile": {"type": "Unconfined"}}}"#,
            r#"{"securityContext": {"appArmorProfile": {"type": "Localhost", "localhostProfile": "p"}}}"#,
        ),
        (
            Baseline,
            "app appArmorProfile.type: Unconfined",
            r#"{"own": {"securityContext": {"appArmorProfile": {"type": "Unconfined"}}}}"#,
            r#"{"own": {"securityContext": {"appArmorProfile": {"type": "RuntimeDefault"}}}}"#,
        ),
        (
            Baseline,
            "seccompProfile.type: Unconfined",
            r#"{"securityContext": {"seccompProfile": {"type": "Unconfined"}}}"#,
            r#"{"securityContext": {"seccompProfile": {"type": "Localhost", "localhostProfile": "p"}}}"#,
        ),
        (
            Baseline,
            "app seccompProfile.type: Unconfined",
            r#"{"own": {"securityContext": {"seccompProfile": {"type": "Unconfined"}}}}"#,
            r#"{"own": {"securityContext": {"seccompProfile": {"type": "RuntimeDefault"}}}}"#,
        ),
        (
            Baseline,
            "seLinuxOptions.type: spc_t",
            r#"{"securityContext": {"seLinuxOptions": {"type": "spc_t"}}}"#,
            r#"{"securityContext": {"seLinuxOptions": {"type": "container_engine_t", "level": "s0"}}}"#,
        ),
        (
            Baseline,
            "app seLinuxOptions.user: root",
            r#"{"own": {"securityContext": {"seLinuxOptions": {"user": "root"}}}}"#,
            r#"{"own": {"securityContext": {"seLinuxOptions": {"user": ""}}}}"#,
        ),
        (
            Baseline,
            "app seLinuxOptions.role: admin",
            r#"{"own": {"securityContext": {"seLinuxOptions": {"role": "admin"}}}}"#,
            r#"{"own": {"securityContext": {"seLinuxOptions": {"role": ""}}}}"#,
        ),
        (
            Baseline,
            "sysctls.name: kernel.msgmax",
            r#"{"securityContext": {"sysctls": [{"name": "kernel.msgmax", "value": "1"}]}}"#,
            r#"{"securityContext": {"sysctls": [{"name": "net.ipv4.tcp_rmem", "value": "1"}]}}"#,
        ),
        (
            Restricted,
            "volumes.nfs: data",
            r#"{"volumes": [{"name": "data", "nfs": {"server": "nas", "path": "/"}}]}"#,
            r#"{"volumes": [{"name": "data", "persistentVolumeClaim": {"claimName": "data"}}]}"#,
        ),
        (
            Restricted,
            "app capabilities.add: CHOWN",
            r#"{"own": {"securityContext": {"capabilities": {"add": ["CHOWN"]}}}}"#,
            r#"{"own": {"securityContext": {"capabilities": {"add": ["NET_BIND_SERVICE"]}}}}"#,
        ),
        (
            Restricted,
            "app capabilities.drop",
            r#"{"own": {"securityContext": {"capabilities": {"drop": ["NET_RAW"]}}}}"#,
            r#"{"own": {"securityContext": {"capabilities": {"drop": ["NET_RAW", "ALL"]}}}}"#,
        ),
        (
            Restricted,
            "app allowPrivilegeEscalation",
            r#"{"own": {"securityContext": {"allowPrivilegeEscalation": null}}}"#,
            r#"{"own": {"securityContext": {"allowPrivilegeEscalation": false}}}"#,
        ),
        (
            Restricted,
            "app allowPrivilegeEscalation: true",
            r#"{"own": {"securityContext": {"allowPrivilegeEscalation": true}}}"#,
            r#"{"own": {"securityContext": {"allowPrivilegeEscalation": false}}}"#,
        ),
        (
            Restricted,
            "runAsNonRoot",
            r#"{"securityContext": {"runAsNonRoot": null}}"#,
            r#"{"securityContext": {"runAsNonRoot": null}, "own": {"securityContext": {"runAsNonRoot": true}}}"#,
        ),
        (
            Restricted,
            "runAsNonRoot: false",
            r#"{"securityContext": {"runAsNonRoot": false}, "own": {"securityContext": {"runAsNonRoot": true}}}"#,
            r#"{"securityContext": {"runAsNonRoot": true}, "own": {"securityContext": {"runAsNonRoot": true}}}"#,
        ),
        (
            Restricted,
            "app runAsNonRoot: false",
            r#"{"own": {"securityContext": {"runAsNonRoot": false}}}"#,
            r#"{"own": {"securityContext": {"runAsNonRoot": true}}}"#,
        ),
        (
            Restricted,
            "runAsUser: 0",
            r#"{"securityContext": {"runAsUser": 0}}"#,
            r#"{"securityContext": {"runAsUser": 1000}}"#,
        ),
        (
            Restricted,
            "app runAsUser: 0",
            r#"{"own": {"securityContext": {"runAsUser": 0}}}"#,
            r#"{"own": {"securityContext": {"runAsUser": 1000}}}"#,
        ),
        (
            Restricted,
            "seccompProfile.type",
            r#"{"securityContext": {"seccompProfile": null}}"#,
            r#"{"securityContext": {"seccompProfile": null}, "own": {"securityContext": {"seccompProfile": {"type": "RuntimeDefault"}}}}"#,
        ),
    ];

    /// A pod spec that meets `restricted`, with `change` merged into it and the change's `own`
    /// into its container.
    fn judged(change: &str) -> (PodSecurityLevel, Vec<String>) {
        let mut spec = json!({
            "securityContext": {"runAsNonRoot": true, "seccompProfile": {"type": "RuntimeDefault"}},
            "containers": [{"name": "app", "image": "app", "securityContext": {
                "allowPrivilegeEscalation": false, "capabilities": {"drop": ["ALL"]}}}]
        });
        let change: Value = serde_json::from_str(change).unwrap();
        if let Some(own) = change.get("own") {
            merge(&mut spec["containers"][0], own);
        }
        merge(&mut spec, &change);
        let spec: PodSpec = serde_json::from_value(spec).unwrap();
        let found = violations(&spec);
        let settings = found
            .iter()
            .map(|v| {
                let container = v.setting.container.iter().cloned();
                let words: Vec<_> = container.chain([v.setting.to_string()]).collect();
                words.join(" ")
            })
            .collect();
        (level(&found), settings)
    }

    fn merge(into: &mut Value, change: &Value) {
        match change {
            Value::Object(fields) if into.is_object() => {
                for (name, value) in fields {
                    merge(&mut into[name], value);
                }
            }
            Value::Object(_)
            | Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_) => *into = change.clone(),
        }
    }

    #[test]
    fn a_setting_that_a_rule_refuses_is_named_and_its_twin_meets_restricted() {
        for (refused_from, said, change, twin) in RULES {
            let left = match refused_from {
                Restricted => Baseline,
                Baseline | Privileged => Privileged,
            };
            assert_eq!(judged(change), (left, vec![(*said).to_owned()]), "{change}");
            assert_eq!(judged(twin), (Restricted, vec![]), "{twin}");
        }
    }

    #[test]
    fn an_init_container_is_judged_too() {
        let (level, found) = judged(r#"{"initContainers": [{"name": "migrate", "image": "app"}]}"#);
        assert_eq!(level, Baseline);
        assert_eq!(
            found,
            [
                "migrate capabilities.drop",
                "migrate allowPrivilegeEscalation"
            ]
        );
    }
}
