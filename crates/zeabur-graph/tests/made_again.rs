//! An object that was deleted and made again under its name: what the earlier one owned is not tied
//! to the new one. The garbage collector deletes it later.

#![allow(clippy::disallowed_methods, reason = "tests build JSON fixtures")]

#[cfg(test)]
mod tests {
    use serde_json::json;
    use zeabur_graph::{Snapshot, project, relations};

    #[test]
    fn a_new_ingress_does_not_show_the_maintenance_page_of_the_earlier_one() {
        let shown = |owner: &str| {
            let mut snapshot = Snapshot::default();
            for object in [
                json!({"apiVersion": "apps/v1", "kind": "Deployment",
                    "metadata": {"name": "web", "uid": "web"},
                    "spec": {"selector": {}, "template": {"metadata": {"labels": {"app": "web"}},
                        "spec": {"containers": [{"name": "app"}]}}}}),
                json!({"apiVersion": "v1", "kind": "Service", "metadata": {"name": "web"},
                    "spec": {"selector": {"app": "web"}, "ports": [{"port": 80}]}}),
                json!({"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
                    "metadata": {"name": "site", "uid": "new"},
                    "spec": {"rules": [{"host": "site.example.test", "http": {"paths": [
                        {"path": "/", "pathType": "Prefix", "backend": {"service":
                            {"name": "web", "port": {"number": 80}}}}]}}]}}),
                json!({"apiVersion": "networking.k8s.io/v1", "kind": "Ingress",
                    "metadata": {"name": "site-maintenance", "ownerReferences": [
                        {"apiVersion": "networking.k8s.io/v1", "kind": "Ingress", "name": "site",
                         "uid": owner, "controller": true}]},
                    "spec": {"rules": [{"host": "site.example.test", "http": {"paths": [
                        {"path": "/", "pathType": "Prefix", "backend": {"service":
                            {"name": "error-pages", "port": {"name": "maintenance"}}}}]}}]}}),
            ] {
                assert!(snapshot.insert(object).unwrap());
            }
            let is_tied = relations(&snapshot)
                .iter()
                .any(|r| r.object.name == "site-maintenance");
            let site = project(&snapshot)
                .route("site")
                .unwrap()
                .maintenance
                .clone();
            (site, is_tied)
        };
        assert_eq!(shown("new"), (vec!["site.example.test".to_owned()], true));
        assert_eq!(shown("earlier"), (Vec::new(), false));
    }

    #[test]
    fn a_new_config_map_is_not_the_owner_of_what_the_earlier_one_owned() {
        let owns = |owner: &str| {
            let mut snapshot = Snapshot::default();
            for object in [
                json!({"apiVersion": "apps/v1", "kind": "Deployment",
                    "metadata": {"name": "web", "uid": "web"},
                    "spec": {"selector": {}, "template": {"spec": {"containers": [
                        {"name": "app", "envFrom": [{"secretRef": {"name": "keys"}}]}]}}}}),
                json!({"apiVersion": "v1", "kind": "ConfigMap",
                    "metadata": {"name": "source", "uid": "new"}}),
                json!({"apiVersion": "v1", "kind": "Secret",
                    "metadata": {"name": "keys", "uid": "keys", "ownerReferences": [
                        {"apiVersion": "v1", "kind": "ConfigMap", "name": "source",
                         "uid": owner, "controller": true}]}}),
            ] {
                assert!(snapshot.insert(object).unwrap());
            }
            relations(&snapshot)
                .iter()
                .any(|r| r.object.name == "source")
        };
        assert!(owns("new"));
        assert!(!owns("earlier"));
    }
}
