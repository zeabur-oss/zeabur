//! `zeaburctl explain`: the routes `zeaburctl api` reads, the changes `zeaburctl plan` takes, and
//! the shape of each, from the API's own OpenAPI document of this version.

use std::collections::BTreeMap;

use serde::Deserialize;
#[expect(
    clippy::disallowed_types,
    reason = "an OpenAPI schema is any JSON Schema, printed back as it is"
)]
use serde_json::Value;

use crate::failure::Failure;
use crate::output;

/// The API's OpenAPI document, written from the handlers by zeabur-api's tests.
const OPENAPI: &str = include_str!("../../zeabur-api/openapi.yaml");

/// The parts of the OpenAPI document `explain` reads.
#[derive(Debug, Deserialize)]
struct OpenApi {
    /// Each route's operations by method (`get`, `post`, …).
    paths: BTreeMap<String, BTreeMap<String, Value>>,
    components: Components,
}

#[derive(Debug, Deserialize)]
struct Components {
    schemas: BTreeMap<String, Value>,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ExplainArgs {
    /// Nothing for the routes; `change` for the kinds of change; `change <op>` for one kind; or
    /// the name of a route's operation or of a schema, such as `getServiceRollout` or
    /// `RolloutProgress`.
    what: Vec<String>,
}

pub(crate) fn run(args: &ExplainArgs) -> Result<(), Failure> {
    let api: OpenApi = serde_saphyr::from_str(OPENAPI)
        .map_err(|e| Failure::failed(format!("The OpenAPI document does not read: {e}")))?;
    let text = match args.what.as_slice() {
        [] => routes(&api),
        [change] if change == "change" => changes(&api)?,
        [change, op] if change == "change" => one_change(&api, op)?,
        [name] => named(&api, name)?,
        _ => {
            return Err(Failure::invalid_command_line(
                "Give nothing, `change`, `change <op>`, or one name.",
            ));
        }
    };
    output::report(&text);
    Ok(())
}

/// The routes `zeaburctl api` reads, one per line.
fn routes(api: &OpenApi) -> String {
    let mut lines = vec![
        "Read with: zeaburctl api <route>. Change with: zeaburctl plan, after zeaburctl explain change.".to_owned(),
        String::new(),
    ];
    for (path, item) in &api.paths {
        if let Some(get) = item.get("get") {
            let id = get["operationId"].as_str().unwrap_or("");
            let summary = get["summary"]
                .as_str()
                .and_then(|s| s.lines().next())
                .unwrap_or("");
            let path = path.strip_prefix(crate::api::PREFIX).unwrap_or(path);
            lines.push(format!("{path}\n    {id}: {summary}"));
        }
    }
    lines.push(String::new());
    lines.join("\n")
}

/// The variants of `Change`, as `(op, description, schema)`.
fn variants(api: &OpenApi) -> Result<Vec<(String, String, &Value)>, Failure> {
    let items = api
        .components
        .schemas
        .get("Change")
        .and_then(|c| c["oneOf"].as_array())
        .ok_or_else(|| Failure::failed("The OpenAPI document has no Change."))?;
    Ok(items
        .iter()
        .filter_map(|item| {
            let op = item.pointer("/properties/op/enum/0")?.as_str()?.to_owned();
            let description = item["description"].as_str().unwrap_or("").to_owned();
            Some((op, description, item))
        })
        .collect())
}

fn changes(api: &OpenApi) -> Result<String, Failure> {
    let mut lines = vec![
        "Write a list of these in a YAML file, each with its `op`, and run zeaburctl plan."
            .to_owned(),
        "One kind's fields: zeaburctl explain change <op>.".to_owned(),
        String::new(),
    ];
    for (op, description, _) in variants(api)? {
        let first = description.lines().next().unwrap_or("");
        lines.push(format!("{op}\n    {first}"));
    }
    lines.push(String::new());
    Ok(lines.join("\n"))
}

fn one_change(api: &OpenApi, op: &str) -> Result<String, Failure> {
    let found = variants(api)?
        .into_iter()
        .find(|(name, ..)| name == op)
        .ok_or_else(|| {
            Failure::invalid_command_line(format!("No change has the op {op}."))
                .with_next("zeaburctl explain change")
        })?;
    yaml(found.2)
}

/// A route's operation by its id, or a schema by its name.
fn named(api: &OpenApi, name: &str) -> Result<String, Failure> {
    for (path, item) in &api.paths {
        for (method, operation) in item {
            if operation["operationId"].as_str() == Some(name) {
                return Ok(format!(
                    "{} {path}\n{}",
                    method.to_uppercase(),
                    yaml(operation)?
                ));
            }
        }
    }
    if let Some(schema) = api.components.schemas.get(name) {
        return yaml(schema);
    }
    Err(
        Failure::invalid_command_line(format!("No route or schema is called {name}."))
            .with_next("zeaburctl explain"),
    )
}

fn yaml<T: serde::Serialize>(value: &T) -> Result<String, Failure> {
    serde_saphyr::to_string(value).map_err(|e| Failure::failed(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api() -> OpenApi {
        serde_saphyr::from_str(OPENAPI).unwrap()
    }

    #[test]
    fn the_document_lists_the_routes_api_reads() {
        let text = routes(&api());
        assert!(
            text.contains("/projects/{project}/services/{kind}/{name}/rollout"),
            "{text}"
        );
    }

    #[test]
    fn each_change_names_its_op_and_explains_its_fields() {
        let api = api();
        let text = changes(&api).unwrap();
        assert!(text.lines().any(|l| l == "env"), "{text}");
        let env = one_change(&api, "env").unwrap();
        assert!(env.contains("workload"), "{env}");
        assert!(one_change(&api, "no-such-op").is_err());
    }
}
