//! Whether a public repository has a `Dockerfile`, asked of a fake GitHub on 127.0.0.1 for a
//! person who may deploy to the project, and of no other host.

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::extract::{Request, State as Shared};
    use axum::http::StatusCode;
    use axum::{Json, Router};
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use serde_json::{Value, json};
    use zeabur_api::Settings;
    use zeabur_api::settings::GitHubSettings;
    use zeabur_kube::memory::{MemoryCluster, State};

    use crate::common::send;
    use crate::support::TestApi;

    const PATH: &str = "/api/v1/projects/shop/git/inspect";

    /// GitHub with `acme/site`: a Dockerfile in `apps/web` on `next`, and none at the root.
    async fn answer(
        Shared(asked): Shared<Arc<AtomicUsize>>,
        request: Request,
    ) -> (StatusCode, Json<Value>) {
        asked.fetch_add(1, Ordering::SeqCst);
        let target = request.uri().to_string();
        let body = match target.as_str() {
            "/repos/acme/site/contents" => json!([{"name": "README.md", "type": "file"}]),
            "/repos/acme/site/contents/apps/web?ref=next" => {
                json!([{"name": "Dockerfile", "type": "file"}])
            }
            "/repos/acme/site/contents/apps/web/Dockerfile?ref=next" => {
                json!({"content": format!("{}\n", STANDARD.encode("FROM node\nEXPOSE 3000\n"))})
            }
            _ => return (StatusCode::NOT_FOUND, Json(json!({"message": "Not Found"}))),
        };
        (StatusCode::OK, Json(body))
    }

    async fn setup(cluster: &MemoryCluster) -> (Router, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        let github = Router::new()
            .fallback(answer)
            .with_state(Arc::clone(&asked));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, github).await });
        let settings = Settings {
            github: GitHubSettings {
                web_url: "https://github.com".to_owned(),
                api_url,
            },
            ..Settings::default()
        };
        let app = TestApi::new(cluster).with_settings(settings).router();
        (app, asked)
    }

    #[tokio::test]
    async fn a_public_repository_says_whether_it_has_a_dockerfile_and_its_ports() {
        let (app, _) = setup(&MemoryCluster::new(State::default())).await;
        for (case, request, want) in [
            (
                "a folder with one",
                json!({"url": "https://github.com/acme/site", "branch": "next",
                       "directory": "apps/web"}),
                json!({"dockerfile": true,
                       "exposedPorts": [{"port": 3000, "protocol": "TCP"}]}),
            ),
            (
                "a folder without one",
                json!({"url": "https://github.com/acme/site"}),
                json!({"dockerfile": false, "exposedPorts": []}),
            ),
            (
                "a repository GitHub does not show",
                json!({"url": "https://github.com/acme/private"}),
                json!({"exposedPorts": []}),
            ),
        ] {
            let (status, body) = send(&app, "POST", PATH, Some(&request)).await;
            assert_eq!((status, body), (StatusCode::OK, want), "{case}");
        }
    }

    #[tokio::test]
    async fn a_repository_elsewhere_makes_no_request() {
        let (app, asked) = setup(&MemoryCluster::new(State::default())).await;
        let request = json!({"url": "https://git.example.com/acme/site"});
        let (status, body) = send(&app, "POST", PATH, Some(&request)).await;
        assert_eq!(
            (status, body),
            (StatusCode::OK, json!({"exposedPorts": []}))
        );
        assert_eq!(asked.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_person_who_may_not_deploy_to_the_project_makes_no_request() {
        let cluster = MemoryCluster::new(State::default());
        cluster.update(|s| {
            s.refused_rights.insert("create deployments".to_owned());
        });
        let (app, asked) = setup(&cluster).await;
        let request = json!({"url": "https://github.com/acme/site"});
        let (status, body) = send(&app, "POST", PATH, Some(&request)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(asked.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn the_address_of_a_repository_is_sent_in_the_body_of_the_request() {
        let (app, _) = setup(&MemoryCluster::new(State::default())).await;
        let path = "/api/v1/git/repository";
        let body = json!({"url": "https://github.com/acme/site"});
        let (status, answer) = send(&app, "POST", path, Some(&body)).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(answer["path"], "acme/site");
        let (status, _) = send(&app, "GET", &format!("{path}?url=x"), None).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    }
}
