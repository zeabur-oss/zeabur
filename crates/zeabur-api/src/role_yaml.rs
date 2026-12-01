//! The RBAC to ask an administrator for, as YAML ready to apply: a `Role` and `RoleBinding` in
//! one namespace, or a `ClusterRole` and `ClusterRoleBinding`, bound to the person who asks.
//!
//! The person is bound by name, as a service account for `system:serviceaccount:<ns>:<name>`.
//! Groups are not offered: a group's binding grants the role to everyone in it.

/// One rule of a role.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rule<'a> {
    pub group: &'a str,
    pub resources: &'a [&'a str],
    pub resource_names: &'a [&'a str],
    pub verbs: &'a [&'a str],
}

/// A role and the person it is bound to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Role<'a> {
    pub name: &'a str,
    /// A `Role` in this namespace; none for a `ClusterRole`.
    pub namespace: Option<&'a str>,
    pub rules: &'a [Rule<'a>],
    pub username: &'a str,
    /// Opens the YAML as comments, so it reaches the administrator who applies it.
    pub warning: Option<&'a str>,
}

/// A JSON string is a YAML string.
fn quote(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn list(values: &[&str]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|v| quote(v))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// The username as the characters of an object name, so two people who ask for the same role get
/// two bindings.
fn name_suffix(username: &str) -> String {
    let mut out = String::new();
    let mut skipping = false;
    for c in username.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-' {
            out.push(c);
            skipping = false;
        } else if !skipping {
            out.push('-');
            skipping = true;
        }
    }
    out.trim_matches(['-', '.']).chars().take(200).collect()
}

/// The subject of a binding: a service account for `system:serviceaccount:<ns>:<name>`, else a
/// user. Groups are not offered: a group's binding grants the role to everyone in it.
fn subject(username: &str) -> Vec<String> {
    let parts: Vec<&str> = username.split(':').collect();
    if let ["system", "serviceaccount", namespace, name] = parts[..]
        && !namespace.is_empty()
        && !name.is_empty()
    {
        return vec![
            "  - kind: ServiceAccount".to_owned(),
            format!("    name: {}", quote(name)),
            format!("    namespace: {}", quote(namespace)),
        ];
    }
    vec![
        "  - kind: User".to_owned(),
        "    apiGroup: rbac.authorization.k8s.io".to_owned(),
        format!("    name: {}", quote(username)),
    ]
}

/// The role and its binding to the person, as two YAML documents.
pub(crate) fn role_yaml(role: &Role<'_>) -> String {
    let kind = role.namespace.map_or("ClusterRole", |_| "Role");
    let namespace = role.namespace;
    let binding = {
        let suffix = name_suffix(role.username);
        format!(
            "{}-{}",
            role.name,
            if suffix.is_empty() { "user" } else { &suffix }
        )
    };
    let metadata = |name: &str| {
        let mut lines = vec!["metadata:".to_owned(), format!("  name: {name}")];
        lines.extend(namespace.map(|namespace| format!("  namespace: {namespace}")));
        lines
    };
    let mut lines: Vec<String> = role
        .warning
        .into_iter()
        .flat_map(|warning| {
            warning
                .lines()
                .map(|line| format!("# {line}"))
                .chain(["#".to_owned()])
                .collect::<Vec<_>>()
        })
        .collect();
    lines.extend([
        "apiVersion: rbac.authorization.k8s.io/v1".to_owned(),
        format!("kind: {kind}"),
    ]);
    lines.extend(metadata(role.name));
    lines.push("rules:".to_owned());
    for rule in role.rules {
        lines.push(format!("  - apiGroups: {}", list(&[rule.group])));
        lines.push(format!("    resources: {}", list(rule.resources)));
        if !rule.resource_names.is_empty() {
            lines.push(format!("    resourceNames: {}", list(rule.resource_names)));
        }
        lines.push(format!("    verbs: {}", list(rule.verbs)));
    }
    lines.extend([
        "---".to_owned(),
        "apiVersion: rbac.authorization.k8s.io/v1".to_owned(),
        format!("kind: {kind}Binding"),
    ]);
    lines.extend(metadata(&binding));
    lines.extend([
        "roleRef:".to_owned(),
        "  apiGroup: rbac.authorization.k8s.io".to_owned(),
        format!("  kind: {kind}"),
        format!("  name: {}", role.name),
        "subjects:".to_owned(),
    ]);
    lines.extend(subject(role.username));
    lines.push(String::new());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_role_in_a_namespace_is_a_role_and_a_role_binding() {
        let yaml = role_yaml(&Role {
            name: "zeabur-terminal",
            namespace: Some("shop"),
            rules: &[Rule {
                group: "",
                resources: &["pods/exec"],
                resource_names: &[],
                verbs: &["get", "create"],
            }],
            username: "alice",
            warning: Some("Reads every Secret.\nAsk first."),
        });
        assert!(yaml.starts_with("# Reads every Secret.\n# Ask first.\n#\napiVersion:"));
        assert!(
            yaml.contains("kind: Role\nmetadata:\n  name: zeabur-terminal\n  namespace: shop\n")
        );
        assert!(yaml.contains(
            "kind: RoleBinding\nmetadata:\n  name: zeabur-terminal-alice\n  namespace: shop\n"
        ));
        assert!(yaml.contains("    verbs: [\"get\", \"create\"]\n"));
        assert!(!yaml.contains("resourceNames"));
    }
}
