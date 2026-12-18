//! `zeaburctl api`: one read of Zeabur's API, run in this process with the kubeconfig, its answer
//! printed as the API sent it. The web interface reads the same routes. Writes go through
//! `zeaburctl plan` and `zeaburctl apply`, so `api` only reads.

use zeabur_core::problem::Problem;

use crate::failure::Failure;
use crate::in_process::{self, InProcess};
use crate::{answer, output};

/// Where every route of the API starts.
pub(crate) const PREFIX: &str = "/api/v1";

#[derive(Debug, clap::Args)]
pub(crate) struct ApiArgs {
    /// The route and its query, such as `/projects/shop/services/deployment/api/rollout`.
    /// `zeaburctl explain` lists the routes. The `/api/v1` prefix may be left out.
    path: String,
    /// The kubeconfig context to use (default: the current one).
    #[arg(long)]
    context: Option<String>,
}

pub(crate) async fn run(args: &ApiArgs) -> Result<(), Failure> {
    let path = route(&args.path)?;
    let settings = in_process::settings(None, None).map_err(Failure::invalid_command_line)?;
    let api = InProcess::from_kubeconfig(args.context.as_deref(), settings)
        .await
        .map_err(Failure::cannot_check)?;
    let (status, body) = api
        .get_raw(&path)
        .await
        .map_err(|problem| Failure::from_problem(&problem))?;
    if !status.is_success() {
        let problem: Problem = serde_json::from_slice(&body).map_err(|_e| {
            Failure::from_problem(&answer::internal(&format!(
                "The API answered {status} without a problem."
            )))
        })?;
        return Err(Failure::from_problem(&problem));
    }
    output::report(&String::from_utf8_lossy(&body));
    output::report("\n");
    Ok(())
}

/// `path` with the API's prefix; a path that does not start with `/` is refused.
fn route(path: &str) -> Result<String, Failure> {
    if !path.starts_with('/') {
        return Err(Failure::invalid_command_line(format!(
            "{path} is not a route: it starts with /, such as /projects."
        )));
    }
    if path == PREFIX || path.starts_with(&format!("{PREFIX}/")) {
        Ok(path.to_owned())
    } else {
        Ok(format!("{PREFIX}{path}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_gets_the_prefix_once() {
        assert_eq!(route("/projects").unwrap(), "/api/v1/projects");
        assert_eq!(route("/api/v1/projects").unwrap(), "/api/v1/projects");
        assert!(route("projects").is_err());
    }
}
