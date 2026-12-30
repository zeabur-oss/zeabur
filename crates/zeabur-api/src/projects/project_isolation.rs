//! `GET /projects/{p}/network-policy/reach`: the changes after which only the projects a person
//! chose can connect to theirs, as the network settings plan them. The answer is a draft; nothing
//! is written, and the plan checks the rights.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::RawQuery;
use zeabur_kube::k8s_openapi::api::networking::v1::NetworkPolicy;
use zeabur_model::kernel::dns::is_dns_label;
use zeabur_model::kernel::isolation::{allow_from, allow_name, project_policy};
use zeabur_modules::network_policy::{NETWORK_POLICIES, lets_in};
use zeabur_plan::{Change, Draft, ResourceRef};

use crate::error::{ApiError, Problems, invalid};
use crate::extract::{Json, Path};
use crate::handlers::Person;

/// The query of [`reach`] (for the description; parsed by hand like the other queries).
#[expect(
    dead_code,
    reason = "describes the parameters in the OpenAPI document; parsed by hand"
)]
#[derive(Debug, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct ReachQuery {
    /// `true`: only the projects of `from` can connect.
    closed: Option<bool>,
    /// A namespace that can connect. Repeat it for several.
    from: Option<Vec<String>>,
}

/// The changes that make the project's policies say who can connect: `closed` with the namespaces
/// of `from`, or every project. Empty when they say so already. Nothing is written.
#[utoipa::path(get, path = "/api/v1/projects/{project}/network-policy/reach", tag = "projects",
    operation_id = "getReachChanges",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ReachQuery),
    responses((status = 200, body = Draft), Problems<403>, Problems<422>))]
pub(crate) async fn reach(
    Person(cluster): Person,
    Path(project): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Json<Draft>, ApiError> {
    let mut closed = false;
    let mut from = BTreeSet::new();
    for (name, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        match name.as_ref() {
            "closed" => closed = value == "true",
            "from" => {
                from.insert(value.into_owned());
            }
            _ => {}
        }
    }
    if let Some(wrong) = from.iter().find(|f| !is_dns_label(f) || **f == project) {
        return Err(invalid(format!(
            "{wrong:?} is not the name of another namespace."
        )));
    }
    let policies: Vec<NetworkPolicy> = cluster
        .list_objects(&NETWORK_POLICIES.resource(), Some(&project))
        .await
        .map_err(|e| ApiError::from(e.into_problem("network policies")))?
        .unwrap_or_default()
        .into_iter()
        .filter_map(|object| object.try_parse().ok())
        .collect();
    Ok(Json(Draft::of(changes(
        &project,
        &policies,
        closed.then_some(from),
    ))))
}

/// What makes `policies` let in only `from`, or everyone. A policy that lets several namespaces in
/// is replaced when one of them goes; one that is made again under its name is edited, as one plan
/// cannot delete and create the same object.
fn changes(
    project: &str,
    policies: &[NetworkPolicy],
    from: Option<BTreeSet<String>>,
) -> Vec<Change> {
    let resource = || ResourceRef {
        group: NETWORK_POLICIES.group.to_owned(),
        version: NETWORK_POLICIES.version.to_owned(),
        resource: NETWORK_POLICIES.resource.to_owned(),
    };
    let own = project_policy(project);
    let mut missing: BTreeMap<String, NetworkPolicy> = from
        .iter()
        .flatten()
        .map(|from| (allow_name(from), allow_from(project, from)))
        .chain(from.iter().map(|_| {
            let name = own.metadata.name.clone().unwrap_or_default();
            (name, own.clone())
        }))
        .collect();
    let mut removed = Vec::new();
    for policy in policies {
        let name = policy.metadata.name.clone().unwrap_or_default();
        let Some(lets_in) = lets_in(policy, project) else {
            continue;
        };
        if from.as_ref().is_some_and(|from| lets_in.is_subset(from)) {
            for from in &lets_in {
                missing.remove(&allow_name(from));
            }
            if policy.metadata.name == own.metadata.name {
                missing.remove(&name);
            }
        } else {
            removed.push(name);
        }
    }
    let mut changes: Vec<Change> = removed
        .into_iter()
        .map(|name| match missing.remove(&name) {
            Some(policy) => Change::Edit {
                resource: resource(),
                name,
                yaml: serde_json::to_string(&policy).unwrap_or_default(),
                base: None,
                spec_only: false,
            },
            None => Change::delete(resource(), name),
        })
        .collect();
    changes.extend(
        missing
            .into_values()
            .map(|policy| Change::create(serde_json::to_value(policy).unwrap_or_default())),
    );
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One policy that lets each of `from` in.
    fn letting(name: &str, from: &[&str]) -> NetworkPolicy {
        let mut policy = allow_from("shop", "");
        policy.metadata.name = Some(name.to_owned());
        let rules = policy.spec.as_mut().unwrap().ingress.as_mut().unwrap();
        rules[0].from = from
            .iter()
            .flat_map(|from| allow_from("shop", from).spec.unwrap().ingress.unwrap())
            .map(|rule| rule.from)
            .collect::<Option<Vec<_>>>()
            .map(|peers| peers.concat());
        policy
    }

    fn said(policies: &[NetworkPolicy], from: Option<&[&str]>) -> Vec<String> {
        let from = from.map(|from| from.iter().map(|&f| f.to_owned()).collect());
        changes("shop", policies, from)
            .iter()
            .map(|change| match change {
                Change::Create { object, .. } => format!("create {}", object["metadata"]["name"]),
                Change::Edit { name, .. } => format!("edit {name:?}"),
                Change::Delete { name, .. } => format!("delete {name:?}"),
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn closing_a_project_isolates_it_and_lets_in_what_is_chosen() {
        assert_eq!(
            said(&[], Some(&["blog", "ci"])),
            [
                r#"create "zeabur-allow-from-blog""#,
                r#"create "zeabur-allow-from-ci""#,
                r#"create "zeabur-project""#
            ]
        );
    }

    #[test]
    fn only_the_rules_that_decide_who_connects_change() {
        let mut other = letting("only-web", &["blog"]);
        other.spec.as_mut().unwrap().policy_types = Some(vec!["Egress".to_owned()]);
        let now = [
            project_policy("shop"),
            letting("zeabur-allow-from-blog", &["blog"]),
            letting("tools", &["ci", "ops"]),
            other,
        ];
        assert_eq!(said(&now, Some(&["blog", "ci", "ops"])), [""; 0]);
        assert_eq!(
            said(&now, None),
            [
                r#"delete "zeabur-project""#,
                r#"delete "zeabur-allow-from-blog""#,
                r#"delete "tools""#
            ]
        );
        // A rule for several projects keeps letting the others in when one goes.
        assert_eq!(
            said(&now, Some(&["blog", "ci"])),
            [r#"delete "tools""#, r#"create "zeabur-allow-from-ci""#]
        );
    }

    #[test]
    fn a_policy_made_again_under_its_name_is_edited() {
        let now = [
            project_policy("shop"),
            letting("zeabur-allow-from-blog", &["blog", "ci"]),
        ];
        assert_eq!(
            said(&now, Some(&["blog"])),
            [r#"edit "zeabur-allow-from-blog""#]
        );
    }
}
