use std::collections::BTreeMap;

use serde_json::{Value, json};
use zeabur_catalog::Catalog;
use zeabur_kube::memory::{MemoryCluster, State};
use zeabur_plan::PlanRequest;
use zeabur_plan::compose::{ComposeChange, ManagedService};

use super::managed::Maker;
use super::{open, read};
use crate::error::ApiError;

fn catalog() -> Catalog {
    Catalog::new(&zeabur_catalog::api::fixture().unwrap()).0
}

/// The changes the choices `managed` and `published` for `yaml` open into, as JSON.
async fn opened(yaml: &str, managed: &[&str], published: &Value) -> Result<Vec<Value>, ApiError> {
    let request: PlanRequest = serde_json::from_value(json!({"changes": [
        {"op": "compose", "yaml": yaml, "managed": managed, "published": published},
    ]}))
    .unwrap();
    let cluster = MemoryCluster::new(State::default());
    let (request, _) = open(&cluster, &catalog(), "shop", "busybox:1", request).await?;
    Ok(request
        .changes
        .iter()
        .map(|change| serde_json::to_value(change).unwrap())
        .collect())
}

/// What an operator would make for the service `name` of `yaml`, on a cluster of `nodes`.
fn managed(yaml: &str, name: &str, nodes: usize) -> ManagedService {
    let compose = ComposeChange {
        yaml: yaml.to_owned(),
        env_files: BTreeMap::new(),
        managed: [].into(),
        published: BTreeMap::new(),
    };
    let conversion = read(&compose.file(), "busybox:1").unwrap();
    let service = conversion.services.iter().find(|s| s.name == name).unwrap();
    let catalog = catalog();
    let maker = Maker {
        catalog: &catalog,
        project: "shop",
        nodes,
    };
    maker.make(&conversion, service).unwrap().unwrap().summary
}

fn image<'a>(changes: &'a [Value], name: &str) -> &'a Value {
    changes
        .iter()
        .find(|c| c["op"] == "createImageService" && c["name"] == name)
        .unwrap()
}

fn from_secret(name: &str, secret: &str, key: &str) -> Value {
    json!({"name": name, "valueFrom": {"secretKeyRef": {"name": secret, "key": key}}})
}

const SHOP: &str = r#"
services:
  web:
    image: ghcr.io/acme/web:1.4
    command: ["node", "server.js"]
    ports: ["3000:3000"]
    environment:
      LOG: info
      DATABASE_URL: postgres://acme:s3cret@db:5432/acme
      DB_HOST: db:5432
      DB_PASSWORD: s3cret
      REDIS_URL: redis://cache:6379
    depends_on: [cache, db]
    deploy: {replicas: 3}
  db:
    image: postgres:16
    environment: {POSTGRES_USER: acme, POSTGRES_PASSWORD: s3cret, POSTGRES_DB: acme}
    volumes: ["db-data:/var/lib/postgresql/data"]
  cache:
    image: valkey/valkey:8
volumes: {db-data: {}}
"#;

#[tokio::test]
async fn services_reach_the_databases_an_operator_makes() {
    let changes = opened(SHOP, &["cache", "db"], &json!({"web": "web.example.com"}))
        .await
        .unwrap();
    let templates: Vec<_> = changes
        .iter()
        .filter(|c| c["op"] == "template")
        .map(|c| (&c["template"], &c["inputs"]))
        .collect();
    assert_eq!(templates[0].0, "dragonfly");
    assert_eq!(templates[0].1["databaseName"], "cache");
    assert_eq!(templates[1].0, "postgresql");
    assert_eq!(templates[1].1["name"], "db");
    assert_eq!(templates[1].1["version"], "16");
    assert_eq!(changes.len(), 3);

    let web = image(&changes, "web");
    assert_eq!(web["host"], "web.example.com");
    assert_eq!(
        web["startCommand"],
        json!({"type": "program", "command": [], "args": ["node", "server.js"]})
    );
    let mut variables = web["variables"].as_array().unwrap().clone();
    let place = |name: &str| variables.iter().position(|v| v["name"] == name);
    assert!(place("REDIS_PASSWORD") < place("REDIS_URL"));
    variables.sort_by_key(|v| v["name"].as_str().unwrap().to_owned());
    assert_eq!(
        variables,
        [
            from_secret("DATABASE_URL", "db-app", "uri"),
            json!({"name": "DB_HOST", "value": "db-rw.shop.svc:5432"}),
            from_secret("DB_PASSWORD", "db-app", "password"),
            json!({"name": "LOG", "value": "info"}),
            from_secret("REDIS_PASSWORD", "cache-auth", "password"),
            json!({"name": "REDIS_URL", "expands": true,
                "value": "redis://:$(REDIS_PASSWORD)@cache.shop.svc:6379"}),
        ]
    );
    assert_eq!(
        web["waitFor"]["hosts"],
        json!([
            {"host": "cache.shop.svc", "port": 6379},
            {"host": "db-rw.shop.svc", "port": 5432},
        ])
    );
}

/// Given addresses with a database number or options, when an operator makes the databases, then
/// the new addresses have them too.
#[tokio::test]
async fn an_address_keeps_its_database_number_and_its_options() {
    let file = r#"
services:
  web:
    image: ghcr.io/acme/web:1.4
    environment:
      QUEUE_URL: redis://cache:6379/1
      CACHE_URL: redis://cache:6379/2?protocol=3&prefix=a$$b
      DATABASE_URL: postgres://acme:s3cret@db/acme?schema=shop
      MYSQL_URL: mysql://acme:s3cret@sql:3306/acme?charset=utf8mb4
  db:
    image: postgres:16-alpine
    environment: {POSTGRES_USER: acme, POSTGRES_PASSWORD: s3cret}
  sql: {image: "mariadb:11", environment: {MARIADB_USER: acme, MARIADB_PASSWORD: s3cret}}
  cache: {image: "valkey/valkey:8"}
"#;
    let changes = opened(file, &["cache", "db", "sql"], &json!({}))
        .await
        .unwrap();
    let web = image(&changes, "web");
    let variables = web["variables"].as_array().unwrap();
    let of = |name: &str| variables.iter().find(|v| v["name"] == name).unwrap();
    assert_eq!(
        of("QUEUE_URL")["value"],
        "redis://:$(QUEUE_REDIS_PASSWORD)@cache.shop.svc:6379/1"
    );
    // Kubernetes reads `$$` as `$`.
    assert_eq!(
        of("CACHE_URL")["value"],
        "redis://:$(CACHE_REDIS_PASSWORD)@cache.shop.svc:6379/2?protocol=3&prefix=a$$b"
    );
    assert_eq!(
        *of("POSTGRES_URI"),
        from_secret("POSTGRES_URI", "db-app", "uri")
    );
    assert_eq!(
        *of("DATABASE_URL"),
        json!({"name": "DATABASE_URL", "expands": true, "value": "$(POSTGRES_URI)?schema=shop"})
    );
    let mysql = of("MYSQL_URL")["value"].as_str().unwrap();
    assert!(mysql.ends_with("?charset=utf8mb4"), "{mysql}");
}

/// Given variables of the service's own with the names that Zeabur would add, when an operator
/// makes the databases, then those variables stay as written and the new addresses read others.
#[tokio::test]
async fn an_added_variable_never_takes_the_place_of_one_in_the_file() {
    let file = r#"
services:
  web:
    image: ghcr.io/acme/web:1.4
    environment:
      DATABASE_URL: postgres://acme:s3cret@db/acme?schema=shop
      POSTGRES_URI: postgres://reports.example.org/reports
      REDIS_URL: redis://cache:6379
      REDIS_PASSWORD: of-another-server
  db:
    image: postgres:16-alpine
    environment: {POSTGRES_USER: acme, POSTGRES_PASSWORD: s3cret}
  cache: {image: "valkey/valkey:8"}
"#;
    let changes = opened(file, &["cache", "db"], &json!({})).await.unwrap();
    let web = image(&changes, "web");
    let variables = web["variables"].as_array().unwrap();
    let of = |name: &str| variables.iter().find(|v| v["name"] == name).unwrap();
    assert_eq!(
        of("POSTGRES_URI")["value"],
        "postgres://reports.example.org/reports"
    );
    assert_eq!(of("REDIS_PASSWORD")["value"], "of-another-server");
    assert_eq!(
        *of("POSTGRES_URI_2"),
        from_secret("POSTGRES_URI_2", "db-app", "uri")
    );
    assert_eq!(of("DATABASE_URL")["value"], "$(POSTGRES_URI_2)?schema=shop");
    assert_eq!(
        of("REDIS_URL")["value"],
        "redis://:$(REDIS_PASSWORD_2)@cache.shop.svc:6379"
    );
}

/// Given two addresses whose names differ only in their end, when they lead to two databases, then
/// each reads the Secret of its own.
#[tokio::test]
async fn two_databases_never_share_an_added_variable() {
    let file = r"
services:
  web:
    image: ghcr.io/acme/web:1.4
    environment:
      DB_URI: postgres://acme:s3cret@db/acme?schema=shop
      DB_URL: postgres://acme:s3cret@reports/acme?schema=all
  db:
    image: postgres:16-alpine
    environment: {POSTGRES_USER: acme, POSTGRES_PASSWORD: s3cret}
  reports:
    image: postgres:16-alpine
    environment: {POSTGRES_USER: acme, POSTGRES_PASSWORD: s3cret}
";
    let changes = opened(file, &["db", "reports"], &json!({})).await.unwrap();
    assert_eq!(
        image(&changes, "web")["variables"],
        json!([
            from_secret("DB_URI_POSTGRES_URI", "db-app", "uri"),
            {"name": "DB_URI", "expands": true, "value": "$(DB_URI_POSTGRES_URI)?schema=shop"},
            from_secret("DB_URL_POSTGRES_URI", "reports-app", "uri"),
            {"name": "DB_URL", "expands": true, "value": "$(DB_URL_POSTGRES_URI)?schema=all"},
        ])
    );
}

/// Given an empty `REDIS_PASSWORD` in the file, when an operator makes the database with a
/// password, then the service gets that password, before the address that reads it.
#[tokio::test]
async fn an_empty_password_gives_way_to_the_generated_one() {
    let file = r#"
services:
  web:
    image: ghcr.io/acme/web:1.4
    environment:
      - REDIS_PASSWORD=
      - REDIS_URL=redis://cache:6379
      - EMPTY=
  cache: {image: "valkey/valkey:8"}
"#;
    let changes = opened(file, &["cache"], &json!({})).await.unwrap();
    let web = image(&changes, "web");
    assert_eq!(
        web["variables"],
        json!([
            from_secret("REDIS_PASSWORD", "cache-auth", "password"),
            {"name": "REDIS_URL", "expands": true,
                "value": "redis://:$(REDIS_PASSWORD)@cache.shop.svc:6379"},
            {"name": "EMPTY", "value": ""},
        ])
    );
}

#[tokio::test]
async fn a_database_kept_as_its_image_has_its_usual_port_and_its_volume() {
    let changes = opened(SHOP, &[], &json!({})).await.unwrap();
    let db = image(&changes, "db");
    assert_eq!(db["port"], 5432);
    assert_eq!(db["volumes"][0]["name"], "db-data");
    let web = image(&changes, "web");
    assert_eq!(web["host"], Value::Null);
    assert_eq!(web["replicas"], 3);
    let variables = web["variables"].as_array().unwrap();
    assert!(variables.contains(
        &json!({"name": "DATABASE_URL", "value": "postgres://acme:s3cret@db:5432/acme"})
    ));
}

#[tokio::test]
async fn a_minio_service_becomes_object_storage_with_the_buckets_its_users_name() {
    let yaml = r#"
services:
  minio:
    image: minio/minio:latest
    environment:
      MINIO_ROOT_USER: admin
      MINIO_ROOT_PASSWORD: s3cret-key
      MINIO_DEFAULT_BUCKETS: "media:public,uploads"
  app:
    image: ghcr.io/acme/app:1
    environment:
      S3_ENDPOINT: http://minio:9000
      S3_ACCESS_KEY_ID: admin
      S3_SECRET_ACCESS_KEY: s3cret-key
      S3_BUCKET: uploads
"#;
    let changes = opened(yaml, &["minio"], &json!({})).await.unwrap();
    assert_eq!(changes[0]["template"], "seaweedfs");
    assert_eq!(changes[0]["inputs"]["storeName"], "minio");
    let created: Vec<_> = changes
        .iter()
        .filter(|c| c["op"] == "create")
        .map(|c| (&c["object"]["kind"], &c["object"]["metadata"]["name"]))
        .collect();
    assert_eq!(
        serde_json::to_value(created).unwrap(),
        json!([
            ["S3Identity", "minio-app"],
            ["S3Credentials", "minio-app"],
            ["S3Policy", "minio-app"],
            ["S3PolicyBinding", "minio-app"],
            ["Bucket", "minio-media"],
            ["Bucket", "minio-uploads"],
        ])
    );
    let variables = image(&changes, "app")["variables"].as_array().unwrap();
    for expected in [
        json!({"name": "S3_ENDPOINT", "value": "http://minio-s3.shop.svc:8333"}),
        from_secret("S3_ACCESS_KEY_ID", "minio-app", "accessKey"),
        from_secret("S3_SECRET_ACCESS_KEY", "minio-app", "secretKey"),
        json!({"name": "S3_BUCKET", "value": "uploads"}),
    ] {
        assert!(variables.contains(&expected));
    }
}

#[tokio::test]
async fn mysql_and_mongodb_urls_read_the_password_beside_them() {
    let yaml = r"
services:
  sql: {image: 'mysql:8.4', environment: {MYSQL_PASSWORD: s3cret}}
  docs: {image: 'mongo:8'}
  app:
    image: app:1
    environment:
      DATABASE_URL: mysql://root:s3cret@sql:3306/app
      EVENTS_MONGO_URL: mongodb://docs:27017/app
";
    let changes = opened(yaml, &["sql", "docs"], &json!({})).await.unwrap();
    let variables = image(&changes, "app")["variables"].as_array().unwrap();
    let value = |name: &str| {
        let variable = variables.iter().find(|v| v["name"] == name).unwrap();
        variable["value"].as_str().unwrap_or_default().to_owned()
    };
    assert!(value("DATABASE_URL").contains(":$(MYSQLPASSWORD)@"));
    assert!(value("EVENTS_MONGO_URL").contains(":$(EVENTS_MONGOPASSWORD)@"));
    assert!(value("EVENTS_MONGO_URL").contains("authSource="));
}

#[tokio::test]
#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "a variable as Compose writes it"
)]
async fn zero_replicas_need_a_choice_before_import() {
    for field in [
        "scale: 0",
        "deploy: {replicas: 0}",
        "scale: \"0\"",
        "deploy: {replicas: \"${COUNT:-0}\"}",
    ] {
        let file = format!(
            "services:\n  db:\n    image: postgres:16\n    volumes: [data:/data]\n    {field}"
        );
        for managed in [&[][..], &["db"][..]] {
            let error = opened(&file, managed, &json!({})).await.unwrap_err();
            assert_eq!(error.0.status, 400);
            assert!(error.0.detail.contains("db") && error.0.detail.contains("pause"));
        }
    }
}

#[tokio::test]
async fn a_choice_a_service_cannot_have_is_refused() {
    for (managed, published, named) in [
        (&["web"][..], json!({}), "web"),
        (&["gone"][..], json!({}), "gone"),
        (&["db"][..], json!({"db": "db.example.com"}), "db"),
    ] {
        let error = opened(SHOP, managed, &published).await.unwrap_err();
        assert_eq!(error.0.status, 400);
        let detail = error.0.detail;
        assert!(detail.contains(&format!("{named:?}")), "{detail}");
    }
}

#[test]
fn the_form_reads_what_an_operator_would_make() {
    let of = |image: &str, nodes| {
        managed(
            &format!("services: {{db: {{image: '{image}'}}}}"),
            "db",
            nodes,
        )
    };
    let postgres = of("postgres:16", 1);
    assert_eq!((postgres.port, postgres.members), (5432, 1));
    assert!(postgres.storage.ends_with("Gi"));
    assert_eq!(postgres.version, None);
    assert_eq!(of("postgres:16.4", 1).version, None);
    assert_eq!(of("postgres:16-alpine", 1).version, None);
    assert_eq!(of("postgres:16.4-bookworm", 1).version, None);
    assert!(of("postgres:9", 1).version.is_some());
    assert!(of("valkey/valkey:8", 1).version.is_some());
    // MOCO and MongoDB need a majority; the others have one member on any cluster.
    assert_eq!(of("mysql:8.4", 1).members, 1);
    assert_eq!(of("mysql:8.4", 3).members, 3);
    assert_eq!(of("mongo:8", 3).members, 3);
    assert_eq!(of("postgres:16", 3).members, 1);
    assert_eq!(of("minio/minio", 1).port, 8333);
}
