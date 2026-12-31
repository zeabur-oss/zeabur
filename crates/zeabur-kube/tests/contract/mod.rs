//! What Zeabur's writes rely on kube-apiserver for, as one suite of behaviours run against both
//! the in-memory cluster (`tests/memory.rs`, always) and k3s (`tests/kubernetes.rs`, with a
//! cluster). The API tests trust the in-memory cluster to answer as kube-apiserver does; this
//! suite is what makes that trust checked rather than assumed [swe-doubles].
//!
//! Each behaviour takes a [`Cluster`] acting as a person who may get, create and patch
//! ConfigMaps and Deployments, and list, watch and delete ConfigMaps, in `namespace`, which starts
//! empty. The Secret behaviour also needs `get`, `list` and `create` on Secrets.
//!
//! [swe-doubles]: https://abseil.io/resources/swe-book/html/ch13.html

use std::time::Duration;

use base64::Engine as _;
use futures_util::StreamExt as _;
use serde_json::{Value, from_value, json};
use zeabur_core::problem::Status;
use zeabur_kube::kind_schema::{Additional, GroupVersionKind, KindSchema, Schema};
use zeabur_kube::{
    Cluster, ClusterError, ClusterExt as _, ObjectTarget, Preconditions, ResourceRef, WriteBody,
    WriteRequest,
};

/// `document` with the JSON Patch `operations` applied.
fn applied(document: &Value, operations: &Value) -> Value {
    let patch: json_patch::Patch = from_value(operations.clone()).unwrap();
    let mut out = document.clone();
    json_patch::patch(&mut out, &patch).unwrap();
    out
}

fn target(
    namespace: &str,
    api_version: &str,
    kind: &str,
    plural: &str,
    name: &str,
) -> ObjectTarget {
    ObjectTarget {
        api_version: api_version.to_owned(),
        kind: kind.to_owned(),
        plural: plural.to_owned(),
        namespace: namespace.to_owned(),
        name: name.to_owned(),
    }
}

fn config_map(namespace: &str, name: &str) -> ObjectTarget {
    target(namespace, "v1", "ConfigMap", "configmaps", name)
}

fn deployment(namespace: &str, name: &str) -> ObjectTarget {
    target(namespace, "apps/v1", "Deployment", "deployments", name)
}

fn write(target: &ObjectTarget, body: WriteBody, dry_run: bool) -> WriteRequest {
    WriteRequest {
        target: target.clone(),
        body,
        dry_run,
    }
}

fn patch(target: &ObjectTarget, operations: Value) -> WriteRequest {
    write(
        target,
        WriteBody::JsonPatch(from_value(operations).unwrap()),
        false,
    )
}

/// Creates a ConfigMap holding `data`, and returns it as stored.
async fn new_config_map(cluster: &impl Cluster, target: &ObjectTarget, data: Value) -> Value {
    let body = json!({"apiVersion": "v1", "kind": "ConfigMap",
        "metadata": {"name": target.name}, "data": data});
    cluster
        .write(&write(target, WriteBody::Create(body), false))
        .await
        .expect("create the ConfigMap");
    stored(cluster, target).await
}

/// Creates a Deployment of no replicas with one container and one variable, and returns it as
/// stored.
async fn new_deployment(cluster: &impl Cluster, target: &ObjectTarget) -> Value {
    let body = json!({"apiVersion": "apps/v1", "kind": "Deployment",
        "metadata": {"name": target.name, "labels": {"app": target.name}},
        "spec": {"replicas": 0, "selector": {"matchLabels": {"app": target.name}},
            "template": {"metadata": {"labels": {"app": target.name}},
                "spec": {"containers": [{"name": "web", "image": "busybox:1.37",
                    "env": [{"name": "MODE", "value": "fast"}]}]}}}});
    cluster
        .write(&write(target, WriteBody::Create(body), false))
        .await
        .expect("create the Deployment");
    stored(cluster, target).await
}

/// The object `target` names as stored, or `None`.
async fn read(
    cluster: &impl Cluster,
    target: &ObjectTarget,
) -> Result<Option<Value>, ClusterError> {
    let found = cluster
        .find_object(&target.resource(), target.namespace(), &target.name)
        .await?;
    Ok(found.map(|object| serde_json::to_value(object).expect("JSON")))
}

async fn stored(cluster: &impl Cluster, target: &ObjectTarget) -> Value {
    read(cluster, target)
        .await
        .expect("read")
        .unwrap_or_else(|| panic!("{} {} is stored", target.kind, target.name))
}

fn text(object: &Value, pointer: &str) -> String {
    object
        .pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn generation(object: &Value) -> i64 {
    object
        .pointer("/metadata/generation")
        .and_then(Value::as_i64)
        .unwrap_or_default()
}

/// `object` without what only the server and controllers write: `status`, the metadata the
/// server sets, and the revision the Deployment controller notes in an annotation.
fn content(object: &Value) -> Value {
    let mut out = object.clone();
    if let Some(map) = out.as_object_mut() {
        map.remove("status");
    }
    if let Some(metadata) = out.get_mut("metadata").and_then(Value::as_object_mut) {
        for field in [
            "resourceVersion",
            "generation",
            "managedFields",
            "uid",
            "creationTimestamp",
        ] {
            metadata.remove(field);
        }
        if let Some(annotations) = metadata
            .get_mut("annotations")
            .and_then(Value::as_object_mut)
        {
            annotations.remove("deployment.kubernetes.io/revision");
            if annotations.is_empty() {
                metadata.remove("annotations");
            }
        }
    }
    out
}

/// kube-apiserver's answer, or a panic naming what came instead.
fn answer(result: Result<zeabur_kube::Written, ClusterError>) -> Status {
    match result {
        Err(ClusterError::Status(status)) => status,
        other => panic!("a status answer: {other:?}"),
    }
}

/// kube-apiserver's code and reason, or a panic naming what came instead.
fn status(result: Result<zeabur_kube::Written, ClusterError>) -> (u16, String) {
    let status = answer(result);
    (status.code, status.reason)
}

/// Given a ConfigMap and a Deployment, when a JSON Patch whose `test` operations hold is
/// written, then it is applied, and the object stored is the object the patch makes of the one
/// read (RFC 6902, as the plan computes it), with a new `resourceVersion`. A Deployment's
/// generation moves when its spec changes, and only then.
pub(crate) async fn a_patch_whose_tests_hold_is_stored_as_computed(
    cluster: &impl Cluster,
    namespace: &str,
) {
    let settings = config_map(namespace, "settings");
    let before = new_config_map(cluster, &settings, json!({"a": "1", "b": "2"})).await;
    let operations = json!([
        {"op": "test", "path": "/metadata/resourceVersion", "value": before["metadata"]["resourceVersion"]},
        {"op": "test", "path": "/data/a", "value": "1"},
        {"op": "replace", "path": "/data/a", "value": "10"},
        {"op": "remove", "path": "/data/b"},
        {"op": "add", "path": "/data/c", "value": "3"}
    ]);
    let written = cluster
        .write(&patch(&settings, operations.clone()))
        .await
        .expect("patch");
    let after = stored(cluster, &settings).await;
    let computed = applied(&before, &operations);
    assert_eq!(content(&after), content(&computed));
    let version = text(&after, "/metadata/resourceVersion");
    assert_eq!(written.resource_version.as_deref(), Some(version.as_str()));
    assert_ne!(version, text(&before, "/metadata/resourceVersion"));

    // A keyed list gains an entry in front of the one it had, and the image changes: what a
    // plan's env and YAML edits send.
    let web = deployment(namespace, "web");
    let before = new_deployment(cluster, &web).await;
    let container = "/spec/template/spec/containers/0";
    let operations = json!([
        {"op": "test", "path": "/metadata/generation", "value": generation(&before)},
        {"op": "test", "path": format!("{container}/env/0/name"), "value": "MODE"},
        {"op": "add", "path": format!("{container}/env/0"), "value": {"name": "FIRST", "value": "1"}},
        {"op": "test", "path": format!("{container}/image"), "value": "busybox:1.37"},
        {"op": "replace", "path": format!("{container}/image"), "value": "busybox:1.36"}
    ]);
    cluster
        .write(&patch(&web, operations.clone()))
        .await
        .expect("patch");
    let after = stored(cluster, &web).await;
    let computed = applied(&before, &operations);
    assert_eq!(content(&after), content(&computed));
    assert_eq!(generation(&after), generation(&before) + 1);

    // A label is metadata, not spec: the generation stays.
    let label = json!([{"op": "add", "path": "/metadata/labels/tier", "value": "front"}]);
    cluster.write(&patch(&web, label)).await.expect("label");
    let labelled = stored(cluster, &web).await;
    assert_eq!(text(&labelled, "/metadata/labels/tier"), "front");
    assert_eq!(generation(&labelled), generation(&after));
}

/// Given an object read for a plan, when the patch's `test` of its `resourceVersion`, its
/// `generation` or a value it replaces no longer holds, then the write is refused with `422
/// Invalid` naming no invalid field (how the API tells it from an invalid result and answers
/// `409`), and nothing is stored.
pub(crate) async fn a_test_that_fails_refuses_the_write_and_stores_nothing(
    cluster: &impl Cluster,
    namespace: &str,
) {
    let settings = config_map(namespace, "settings");
    let before = new_config_map(cluster, &settings, json!({"a": "1"})).await;
    let version = text(&before, "/metadata/resourceVersion");
    let stale = [
        json!([
            {"op": "test", "path": "/metadata/resourceVersion", "value": format!("{version}0")},
            {"op": "replace", "path": "/data/a", "value": "2"}
        ]),
        json!([
            {"op": "test", "path": "/metadata/resourceVersion", "value": version},
            {"op": "test", "path": "/data/a", "value": "changed meanwhile"},
            {"op": "replace", "path": "/data/a", "value": "2"}
        ]),
    ];
    for operations in stale {
        let answer = answer(cluster.write(&patch(&settings, operations)).await);
        assert_eq!((answer.code, answer.reason.as_str()), (422, "Invalid"));
        assert!(!answer.names_invalid_field(), "{answer:?}");
    }
    assert_eq!(stored(cluster, &settings).await, before);

    let web = deployment(namespace, "web");
    let before = new_deployment(cluster, &web).await;
    let operations = json!([
        {"op": "test", "path": "/metadata/generation", "value": generation(&before) + 1},
        {"op": "replace", "path": "/spec/replicas", "value": 1}
    ]);
    let answer = answer(cluster.write(&patch(&web, operations)).await);
    assert_eq!((answer.code, answer.reason.as_str()), (422, "Invalid"));
    assert!(!answer.names_invalid_field(), "{answer:?}");
    let after = stored(cluster, &web).await;
    assert_eq!(after.pointer("/spec/replicas"), Some(&json!(0)));
    assert_eq!(generation(&after), generation(&before));
}

/// Given a name that is taken, when an object of that name is created, then it is refused with
/// `409 AlreadyExists`; a patch of an object that does not exist is refused with `404`.
pub(crate) async fn a_taken_name_is_refused_and_a_missing_object_is_not_found(
    cluster: &impl Cluster,
    namespace: &str,
) {
    let settings = config_map(namespace, "settings");
    let before = new_config_map(cluster, &settings, json!({"a": "1"})).await;
    let again = json!({"apiVersion": "v1", "kind": "ConfigMap",
        "metadata": {"name": "settings"}, "data": {"a": "other"}});
    let answer = status(
        cluster
            .write(&write(&settings, WriteBody::Create(again), false))
            .await,
    );
    assert_eq!(answer, (409, "AlreadyExists".to_owned()));
    assert_eq!(stored(cluster, &settings).await, before);

    let missing = config_map(namespace, "missing");
    let add = json!([{"op": "add", "path": "/data/a", "value": "1"}]);
    let answer = status(cluster.write(&patch(&missing, add)).await);
    assert_eq!(answer.0, 404, "{answer:?}");
    assert_eq!(read(cluster, &missing).await, Ok(None));
}

/// Given a creation as another field manager, when it is sent, then the object is recorded as
/// applied by that manager, so a later apply by it changes a value without force;
/// when an object of that name exists, whoever made it, then `409 Conflict` and it stays as it is.
pub(crate) async fn a_creation_as_a_manager_is_an_apply_that_never_changes_an_object(
    cluster: &impl Cluster,
    namespace: &str,
) {
    const MANAGER: &str = "contract-other";
    let target = config_map(namespace, "created");
    let body = |mode: &str| {
        json!({"apiVersion": "v1", "kind": "ConfigMap",
            "metadata": {"name": "created", "namespace": namespace}, "data": {"mode": mode}})
    };
    let create = |mode: &str| WriteBody::CreateAs {
        field_manager: MANAGER,
        object: body(mode),
    };
    for dry_run in [true, false] {
        cluster
            .write(&write(&target, create("fast"), dry_run))
            .await
            .expect("the creation");
    }
    let before = stored(cluster, &target).await;
    assert_eq!(text(&before, "/data/mode"), "fast");
    for dry_run in [true, false] {
        for mode in ["fast", "slow"] {
            let request = write(&target, create(mode), dry_run);
            let refused = status(cluster.write(&request).await);
            assert_eq!(refused, (409, "Conflict".to_owned()));
        }
    }
    assert_eq!(stored(cluster, &target).await, before);

    let later = WriteBody::ApplyAs {
        field_manager: MANAGER,
        object: body("slow"),
        force: false,
    };
    cluster
        .write(&write(&target, later, false))
        .await
        .expect("the manager owns what it created");
    assert_eq!(text(&stored(cluster, &target).await, "/data/mode"), "slow");
}

/// Given `fieldValidation=Strict`, which every Zeabur write asks for, when a write names a
/// field the kind's schema does not know, then it is refused, dry run or not: `400 BadRequest`
/// for a creation, `422 Invalid` naming the field for a patch. A dry run that passes stores
/// nothing.
pub(crate) async fn a_dry_run_validates_strictly_and_stores_nothing(
    cluster: &impl Cluster,
    namespace: &str,
) {
    let draft = config_map(namespace, "draft");
    let body = json!({"apiVersion": "v1", "kind": "ConfigMap",
        "metadata": {"name": "draft"}, "data": {"k": "v"}});
    cluster
        .write(&write(&draft, WriteBody::Create(body.clone()), true))
        .await
        .expect("dry-run create");
    assert_eq!(read(cluster, &draft).await, Ok(None));
    let mut unknown = body;
    unknown["bogus"] = json!(1);
    for dry_run in [true, false] {
        let created = cluster
            .write(&write(&draft, WriteBody::Create(unknown.clone()), dry_run))
            .await;
        assert_eq!(status(created), (400, "BadRequest".to_owned()));
    }
    assert_eq!(read(cluster, &draft).await, Ok(None));

    let settings = config_map(namespace, "settings");
    let before = new_config_map(cluster, &settings, json!({"a": "1"})).await;
    let change = json!([{"op": "replace", "path": "/data/a", "value": "2"}]);
    cluster
        .write(&write(
            &settings,
            WriteBody::JsonPatch(from_value(change).unwrap()),
            true,
        ))
        .await
        .expect("dry-run patch");
    assert_eq!(stored(cluster, &settings).await, before);
    let bogus = json!([{"op": "add", "path": "/bogus", "value": 1}]);
    for dry_run in [true, false] {
        let patched = cluster
            .write(&write(
                &settings,
                WriteBody::JsonPatch(from_value(bogus.clone()).unwrap()),
                dry_run,
            ))
            .await;
        let answer = answer(patched);
        assert_eq!((answer.code, answer.reason.as_str()), (422, "Invalid"));
        assert!(answer.names_invalid_field(), "{answer:?}");
    }

    assert_eq!(stored(cluster, &settings).await, before);

    let web = deployment(namespace, "web");
    new_deployment(cluster, &web).await;
    let nested =
        json!([{"op": "add", "path": "/spec/template/spec/containers/0/bogus", "value": 1}]);
    let patched = cluster
        .write(&write(
            &web,
            WriteBody::JsonPatch(from_value(nested).unwrap()),
            false,
        ))
        .await;
    assert_eq!(status(patched), (422, "Invalid".to_owned()));
    let after = stored(cluster, &web).await;
    assert_eq!(
        after.pointer("/spec/template/spec/containers/0/bogus"),
        None
    );
}

/// Given N plans of one ConfigMap made against the same `resourceVersion`, when all are written
/// at once, then exactly one is stored; every other is refused (`422`, or `409` when
/// kube-apiserver's own retries on the conflict run out, or `429` when API Priority and
/// Fairness turns it away).
pub(crate) async fn of_concurrent_patches_of_one_version_exactly_one_is_stored(
    cluster: &impl Cluster,
    namespace: &str,
) {
    const N: usize = 16;
    let settings = config_map(namespace, "settings");
    let before = new_config_map(cluster, &settings, json!({"a": "start"})).await;
    let version = &before["metadata"]["resourceVersion"];
    let writes: Vec<WriteRequest> = (0..N)
        .map(|i| {
            patch(
                &settings,
                json!([
                    {"op": "test", "path": "/metadata/resourceVersion", "value": version},
                    {"op": "replace", "path": "/data/a", "value": format!("plan {i}")}
                ]),
            )
        })
        .collect();
    let results = futures_util::future::join_all(writes.iter().map(|w| cluster.write(w))).await;
    let winners: Vec<usize> = (0..N).filter(|i| results[*i].is_ok()).collect();
    assert_eq!(winners.len(), 1, "{results:?}");
    assert!(
        results
            .iter()
            .filter_map(|r| r.as_ref().err())
            .all(|e| matches!(e.code(), Some(409 | 422 | 429))),
        "{results:?}"
    );
    let after = stored(cluster, &settings).await;
    assert_eq!(text(&after, "/data/a"), format!("plan {}", winners[0]));
}

/// Given a ConfigMap and a watch of it, when it is patched and then deleted, then the watch
/// shows it as it was, then as patched, then gone.
pub(crate) async fn a_watch_follows_an_object_until_it_is_deleted(
    cluster: &impl Cluster,
    namespace: &str,
) {
    let settings = config_map(namespace, "settings");
    new_config_map(cluster, &settings, json!({"a": "1"})).await;
    let resource = settings.resource();
    let mut states = cluster.watch_object(
        &resource,
        settings.namespace(),
        &settings.name,
        Duration::from_secs(60),
    );
    let mut next = async || {
        tokio::time::timeout(Duration::from_secs(30), states.next())
            .await
            .expect("a state within 30 s")
            .expect("the watch goes on")
            .expect("a state")
            .map(|object| serde_json::to_value(object).expect("JSON"))
    };
    let first = next().await.expect("the ConfigMap");
    assert_eq!(text(&first, "/data/a"), "1");
    cluster
        .write(&patch(
            &settings,
            json!([{"op": "replace", "path": "/data/a", "value": "2"}]),
        ))
        .await
        .expect("patch the ConfigMap");
    let patched = next().await.expect("the patched ConfigMap");
    assert_eq!(text(&patched, "/data/a"), "2");
    cluster
        .write(&write(
            &settings,
            WriteBody::Delete(Preconditions::default()),
            false,
        ))
        .await
        .expect("delete the ConfigMap");
    assert_eq!(next().await, None);
}

/// Given a ConfigMap, when it is deleted with a `uid` or `resourceVersion` precondition it no
/// longer meets, then the deletion is refused with `409 Conflict` and it stays; a dry run that
/// meets them keeps it too; a deletion that meets them takes it away, and deleting it again is
/// `404`.
pub(crate) async fn a_deletion_keeps_to_its_preconditions(cluster: &impl Cluster, namespace: &str) {
    let settings = config_map(namespace, "settings");
    let before = new_config_map(cluster, &settings, json!({"a": "1"})).await;
    let uid = text(&before, "/metadata/uid");
    let version = text(&before, "/metadata/resourceVersion");
    assert!(!uid.is_empty() && !version.is_empty(), "{before}");
    let delete = |uid: &str, version: &str, dry_run: bool| {
        write(
            &settings,
            WriteBody::Delete(Preconditions {
                uid: Some(uid.to_owned()),
                resource_version: Some(version.to_owned()),
                ..Preconditions::default()
            }),
            dry_run,
        )
    };
    let older = format!("{version}0");
    for stale in [
        delete("another-uid", &version, false),
        delete(&uid, &older, false),
    ] {
        let answer = status(cluster.write(&stale).await);
        assert_eq!(answer, (409, "Conflict".to_owned()));
    }
    cluster
        .write(&delete(&uid, &version, true))
        .await
        .expect("dry-run delete");
    assert_eq!(stored(cluster, &settings).await, before);
    cluster
        .write(&delete(&uid, &version, false))
        .await
        .expect("delete");
    assert_eq!(read(cluster, &settings).await, Ok(None));
    let again = status(cluster.write(&delete(&uid, &version, false)).await);
    assert_eq!(again.0, 404, "{again:?}");
}

/// Given a Secret with a type and two keys, when it is read as any other object (a list, a get
/// and a typed list), then its type and keys are there and no value is, in plain text or in the
/// base64 kube-apiserver stores; the person's explicit request for its values returns them.
pub(crate) async fn a_secret_read_generically_keeps_its_keys_but_not_its_values(
    cluster: &impl Cluster,
    namespace: &str,
) {
    let secret = target(namespace, "v1", "Secret", "secrets", "db");
    let body = json!({"apiVersion": "v1", "kind": "Secret", "type": "Opaque",
        "metadata": {"name": "db"},
        "stringData": {"password": "hunter2-value", "user": "admin-value"}});
    cluster
        .write(&write(&secret, WriteBody::Create(body), false))
        .await
        .expect("create the Secret");

    let resource = ResourceRef::new("", "v1", "secrets", "Secret");
    let listed = cluster
        .list_objects(&resource, Some(namespace))
        .await
        .expect("list the Secrets")
        .expect("Secrets are served");
    let got = cluster
        .get_object(&resource, Some(namespace), "db")
        .await
        .expect("get the Secret")
        .expect("Secrets are served");
    let typed = cluster
        .list::<k8s_openapi::api::core::v1::Secret>(Some(namespace))
        .await
        .expect("list the Secrets as Secrets");

    let texts = [
        serde_json::to_string(&listed).unwrap(),
        serde_json::to_string(&got).unwrap(),
        serde_json::to_string(&typed).unwrap(),
    ];
    for value in ["hunter2-value", "admin-value"] {
        let encoded = base64::engine::general_purpose::STANDARD.encode(value);
        for text in &texts {
            assert!(!text.contains(value) && !text.contains(&encoded), "{text}");
        }
    }
    let [only] = listed.as_slice() else {
        panic!("{listed:?}")
    };
    assert_eq!(only.data["type"], "Opaque");
    let keys = |object: &zeabur_kube::DynamicObject| -> Vec<String> {
        object.data["data"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect()
    };
    assert_eq!(keys(only), ["password", "user"]);
    assert_eq!(keys(&got), ["password", "user"]);
    assert_eq!(typed.len(), 1);
    assert_eq!(typed[0].type_.as_deref(), Some("Opaque"));
    assert_eq!(
        typed[0].data.as_ref().map(std::collections::BTreeMap::len),
        Some(2)
    );

    let revealed = cluster
        .reveal_secret(namespace, "db")
        .await
        .expect("reveal the Secret");
    assert_eq!(revealed["password"], b"hunter2-value");
    assert_eq!(revealed["user"], b"admin-value");
}

pub(crate) async fn apply_prunes_only_omitted_fields_owned_exclusively(
    cluster: &impl Cluster,
    namespace: &str,
) {
    let target = config_map(namespace, "prune");
    let body = |data| {
        json!({"apiVersion":"v1","kind":"ConfigMap",
        "metadata":{"name":"prune","namespace":namespace},"data":data})
    };
    let other = |data| WriteBody::ApplyAs {
        field_manager: "contract-other",
        object: body(data),
        force: false,
    };
    let first = WriteBody::Apply(body(json!({"old":"yes","shared":"yes","keep":"first"})));
    cluster.write(&write(&target, first, false)).await.unwrap();
    let shared = other(json!({"shared":"yes","theirs":"yes"}));
    cluster.write(&write(&target, shared, false)).await.unwrap();
    let patch = WriteBody::MergePatch(json!({"data":{"extra":"patched"}}));
    cluster.write(&write(&target, patch, false)).await.unwrap();
    assert_eq!(text(&stored(cluster, &target).await, "/data/old"), "yes");
    let next = WriteBody::Apply(body(json!({"keep":"next"})));
    let expected = json!({"shared":"yes","theirs":"yes","keep":"next","extra":"patched"});
    let preview = cluster
        .write(&write(&target, next.clone(), true))
        .await
        .unwrap();
    assert_eq!(preview.object.unwrap().get("data"), Some(&expected));
    assert_eq!(text(&stored(cluster, &target).await, "/data/old"), "yes");
    cluster.write(&write(&target, next, false)).await.unwrap();
    assert_eq!(stored(cluster, &target).await.get("data"), Some(&expected));
    cluster
        .write(&write(&target, other(json!({"theirs":"yes"})), false))
        .await
        .unwrap();
    assert_eq!(
        stored(cluster, &target).await.get("data"),
        Some(&json!({"keep":"next","theirs":"yes","extra":"patched"}))
    );
}

/// Given a ConfigMap whose field another manager applied, when Zeabur applies another value
/// without `force`, then kube-apiserver refuses it with `409 Conflict` and a
/// `FieldManagerConflict` cause that names the field and the manager [k8s-ssa-conflicts]; a dry
/// run is refused too. A forced apply writes the value and takes the field over, so a later apply
/// without `force` passes.
///
/// [k8s-ssa-conflicts]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#conflicts
pub(crate) async fn an_apply_conflicts_on_a_field_another_manager_owns_until_it_is_forced(
    cluster: &impl Cluster,
    namespace: &str,
) {
    let target = config_map(namespace, "owned");
    let body = |mode: &str| {
        json!({"apiVersion": "v1", "kind": "ConfigMap",
            "metadata": {"name": "owned", "namespace": namespace}, "data": {"mode": mode}})
    };
    let as_other = WriteBody::ApplyAs {
        field_manager: "contract-other",
        object: body("fast"),
        force: false,
    };
    cluster
        .write(&write(&target, as_other, false))
        .await
        .expect("the other manager applies");

    for dry_run in [true, false] {
        let refused = answer(
            cluster
                .write(&write(&target, WriteBody::Apply(body("slow")), dry_run))
                .await,
        );
        assert_eq!((refused.code, refused.reason.as_str()), (409, "Conflict"));
        let cause = refused
            .causes()
            .iter()
            .find(|c| c.reason == "FieldManagerConflict")
            .expect("a FieldManagerConflict cause");
        assert_eq!(cause.field, ".data.mode");
        assert!(
            cause
                .message
                .starts_with("conflict with \"contract-other\""),
            "{cause:?}"
        );
    }
    assert_eq!(text(&stored(cluster, &target).await, "/data/mode"), "fast");

    let forced = WriteBody::ApplyAs {
        field_manager: zeabur_kube::FIELD_MANAGER,
        object: body("slow"),
        force: true,
    };
    cluster
        .write(&write(&target, forced, false))
        .await
        .expect("the forced apply");
    assert_eq!(text(&stored(cluster, &target).await, "/data/mode"), "slow");
    cluster
        .write(&write(&target, WriteBody::Apply(body("slower")), false))
        .await
        .expect("Zeabur owns the field now");
}

/// The names of the schemas that `schema` refers to, itself and inside it.
fn references(schema: &Schema) -> Vec<&str> {
    let additional = match &schema.additional_properties {
        Some(Additional::Schema(schema)) => Some(schema.as_ref()),
        Some(Additional::Allowed(_)) | None => None,
    };
    schema
        .properties
        .values()
        .chain(additional)
        .chain(schema.items.as_deref())
        .chain(&schema.all_of)
        .chain(&schema.any_of)
        .chain(&schema.one_of)
        .flat_map(references)
        .chain(schema.reference.as_deref())
        .collect()
}

/// The cluster describes a kind with every schema it refers to, by the names of Kubernetes'
/// published OpenAPI document, and says so when it does not know a kind.
pub(crate) async fn a_kind_is_described_with_every_schema_it_refers_to(cluster: &impl Cluster) {
    let kind = |kind: &str| GroupVersionKind {
        group: "apps".to_owned(),
        version: "v1".to_owned(),
        kind: kind.to_owned(),
    };
    let KindSchema { root, defs } = cluster
        .kind_schema(&kind("Deployment"))
        .await
        .expect("read the schema")
        .expect("Deployment is described");

    assert!(root.properties.contains_key("spec"), "{root:?}");
    let container = &defs["io.k8s.api.core.v1.Container"];
    assert_eq!(container.required, ["name"]);
    assert_eq!(
        container.properties["image"].type_.as_deref(),
        Some("string")
    );
    assert!(container.properties["image"].description.is_some());
    for reference in defs.values().chain([&root]).flat_map(references) {
        let name = reference.strip_prefix("#/$defs/").expect(reference);
        assert!(defs.contains_key(name), "{name} is not in $defs");
    }
    let unknown = cluster.kind_schema(&kind("Deploiement")).await;
    assert_eq!(unknown.expect("read the schema"), None);
}
