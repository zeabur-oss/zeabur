//! The labels of a real node: two people change different ones from plans of the same moment, a
//! node with another uid is left alone, and kube-apiserver's dry run refuses a value that is not a
//! label.
use std::time::Duration;

use axum::http::StatusCode;
use kube::ResourceExt as _;
use kube::api::{Api, ListParams};
use serde_json::json;
use zeabur_kube::k8s_openapi::api::core::v1::Node;
use zeabur_test_support::wait::until;

use crate::common::{app, send};
use crate::components::administrator;

#[tokio::test]
#[ignore = "needs a disposable cluster"]
async fn labels_of_a_node_change_one_by_one() {
    let person = administrator("zeabur-node-labels").await;
    let app = app(person.user());
    let nodes = Api::<Node>::all(person.admin().clone());
    let node = nodes.list(&ListParams::default()).await.unwrap().items[0].name_any();
    let planned = format!("/api/v1/cluster/nodes/{node}/labels/plan");
    let applied = "/api/v1/cluster/settings/apply";
    let setting = json!({"type": "nodeLabels", "node": node});
    let [one, other] = ["one", "other"].map(|name| format!("{name}.zeabur.test/label"));

    // The ClusterRoleBinding takes a moment to take effect.
    let first = until("a plan", Duration::from_secs(60), async || {
        let set = json!({"set": {&one: "1"}});
        match send(&app, "POST", &planned, Some(&set)).await {
            (StatusCode::OK, plan) => Ok(plan),
            (status, refused) => Err(format!("{status}: {refused}")),
        }
    })
    .await;
    let set = json!({"set": {&other: ""}});
    let (status, second) = send(&app, "POST", &planned, Some(&set)).await;
    assert_eq!(status, StatusCode::OK, "{second}");
    for plan in [&first, &second] {
        let writes = json!({"setting": setting, "writes": plan["writes"]});
        let (status, body) = send(&app, "POST", applied, Some(&writes)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let labels = nodes.get(&node).await.unwrap().labels().clone();
    assert_eq!(labels[&one], "1");
    assert_eq!(labels[&other], "");

    let mut replaced = json!({"setting": setting, "writes": first["writes"]});
    replaced["writes"][0]["write"]["uid"] = json!("0b9a2f4e-0000-4000-8000-000000000000");
    let (status, problem) = send(&app, "POST", applied, Some(&replaced)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{problem}");

    let set = json!({"set": {&one: "a b"}});
    let (status, problem) = send(&app, "POST", &planned, Some(&set)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
    let words = problem["kubernetes"]["message"].as_str().unwrap();
    assert!(words.contains("a valid label must be"), "{words}");

    let remove = json!({"remove": [&one, &other]});
    let (_, plan) = send(&app, "POST", &planned, Some(&remove)).await;
    let writes = json!({"setting": setting, "writes": plan["writes"]});
    let (status, body) = send(&app, "POST", applied, Some(&writes)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let left = nodes.get(&node).await.unwrap().labels().clone();
    assert!(
        !left.contains_key(&one) && !left.contains_key(&other),
        "{left:?}"
    );
}
