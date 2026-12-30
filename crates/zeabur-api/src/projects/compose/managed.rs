//! What an operator makes in place of a database or object storage image of a Compose file: a
//! template of Zeabur Catalog with the values its form starts from.
//!
//! Where services reach it comes from the objects the template renders, read as a running
//! database is ([`zeabur_modules::databases::DatabaseProvider::database`]), so no name of an
//! operator's Service or Secret is written here.

use std::collections::BTreeMap;

use zeabur_catalog::templates::{InputScalar, InputValue, TemplateInput};
use zeabur_catalog::{Catalog, Template};
use zeabur_core::problem::{Kind, Problem};
use zeabur_model::kernel::s3::is_bucket_name;
use zeabur_modules::databases::{AppUser, Connection, DatabaseProvider, Objects};
use zeabur_modules::seaweedfs::{self, writes};
use zeabur_plan::compose::{
    ComposeService, ComposeVariable, Conversion, Counterpart, ManagedService, Part,
};
use zeabur_plan::rules::EnvValueFrom;
use zeabur_plan::{Change, HostPort, NewObjectStorage, ServiceVariable};

use crate::error::ApiError;
use crate::projects::templates::{self, template_change};

/// The value of a template's input `updates` that keeps the operator from updating the database.
const NO_UPDATES: &str = "disabled";

/// Makes the counterparts of the services of a Compose file.
pub(super) struct Maker<'a> {
    pub(super) catalog: &'a Catalog,
    pub(super) project: &'a str,
    /// How many nodes the cluster has.
    pub(super) nodes: usize,
}

/// What an operator makes for a service.
pub(super) struct Made {
    /// The change that creates it.
    pub(super) change: Change,
    /// What it is, for the form.
    pub(super) summary: ManagedService,
    /// Where services reach it.
    pub(super) target: Target,
}

/// Where services reach what an operator makes, and as whom.
pub(super) struct Target {
    counterpart: Counterpart,
    connection: Connection,
    app: AppUser,
}

/// The template of Zeabur Catalog that makes a counterpart.
pub(crate) const fn template_of(counterpart: Counterpart) -> &'static str {
    match counterpart {
        Counterpart::Postgresql => "postgresql",
        Counterpart::Mysql => "mysql",
        Counterpart::Mariadb => "mariadb",
        Counterpart::Mongodb => "mongodb",
        Counterpart::Dragonfly => "dragonfly",
        Counterpart::ObjectStorage => templates::object_storage::TEMPLATE,
    }
}

impl Maker<'_> {
    /// What an operator makes in place of `service`; none for an image without a counterpart.
    pub(super) fn make(
        &self,
        conversion: &Conversion,
        service: &ComposeService,
    ) -> Option<Result<Made, ApiError>> {
        let counterpart = service.counterpart?;
        let image = service.image.as_deref()?;
        Some(if matches!(counterpart, Counterpart::ObjectStorage) {
            self.store(conversion, service, image)
        } else {
            self.database(service, image, counterpart)
        })
    }

    fn template(&self, counterpart: Counterpart) -> Result<Template, ApiError> {
        let id = template_of(counterpart);
        self.catalog
            .template(id)
            .map_err(|e| templates::problem(&e, 0, id))
    }

    fn database(
        &self,
        service: &ComposeService,
        image: &str,
        counterpart: Counterpart,
    ) -> Result<Made, ApiError> {
        let template = self.template(counterpart)?;
        let (version, own) = version(&template, image);
        let postgresql = matches!(counterpart, Counterpart::Postgresql);
        // A replica set and a MOCO cluster vote, so one of several nodes gets three members.
        let votes = matches!(counterpart, Counterpart::Mongodb | Counterpart::Mysql);
        let members = if votes && self.nodes > 1 { "3" } else { "1" };
        let mut inputs = BTreeMap::from([
            (
                if postgresql { "name" } else { "databaseName" }.to_owned(),
                service.name.clone(),
            ),
            ("members".to_owned(), members.to_owned()),
        ]);
        if postgresql {
            inputs.insert("version".to_owned(), version.clone());
        }
        if let Some(storage) = default_of(&template, "storage") {
            inputs.insert("storage".to_owned(), storage);
        }
        if input(&template, "updates").is_some() {
            inputs.insert("updates".to_owned(), NO_UPDATES.to_owned());
        }
        let (rendered, _) = templates::render(
            self.catalog,
            &template,
            self.project,
            None,
            None,
            &inputs,
            0,
        )?;
        let database = rendered
            .objects
            .into_iter()
            .find_map(|object| {
                let object = dynamic(object)?;
                let types = object.types.as_ref()?;
                let provider = DatabaseProvider::of(&types.api_version, &types.kind)?;
                (provider.database)(self.project, &object, &Objects::default()).ok()
            })
            .ok_or_else(|| unusable(&template))?;
        let app = database.app.ok_or_else(|| unusable(&template))?;
        Ok(Made {
            summary: ManagedService {
                port: database.connection.port,
                members: u32::try_from(database.members).unwrap_or(1),
                storage: database.storage.unwrap_or_default(),
                version: (!own).then_some(version),
            },
            change: template_change(&template, inputs),
            target: Target {
                counterpart,
                connection: database.connection,
                app,
            },
        })
    }

    fn store(
        &self,
        conversion: &Conversion,
        service: &ComposeService,
        image: &str,
    ) -> Result<Made, ApiError> {
        let template = self.template(Counterpart::ObjectStorage)?;
        let form = NewObjectStorage {
            name: service.name.clone(),
            storage: default_of(&template, "storage").unwrap_or_default(),
            storage_class: None,
            buckets: buckets(conversion, service),
        };
        let (rendered, _) = templates::render(
            self.catalog,
            &template,
            self.project,
            None,
            None,
            &templates::object_storage::inputs(&form),
            0,
        )?;
        let user = writes::store_user(&form.name);
        let credentials = serde_json::to_value(&user.credentials)
            .ok()
            .and_then(dynamic);
        let connection = rendered
            .objects
            .into_iter()
            .filter_map(dynamic)
            .find(|o| {
                o.types
                    .as_ref()
                    .is_some_and(|t| t.kind == seaweedfs::SEAWEEDS.kind)
            })
            .and_then(|seaweed| {
                seaweedfs::object_storage(
                    self.project,
                    &seaweed,
                    &[],
                    credentials.as_slice(),
                    seaweedfs::Iam::default(),
                )
                .ok()?
                .connection
            })
            .ok_or_else(|| unusable(&template))?;
        let (version, own) = version(&template, image);
        Ok(Made {
            summary: ManagedService {
                port: connection.port,
                members: 1,
                storage: form.storage.clone(),
                version: (!own).then_some(version),
            },
            change: Change::CreateObjectStorage(form),
            target: Target {
                counterpart: Counterpart::ObjectStorage,
                app: AppUser {
                    username: connection.username.clone().unwrap_or_default(),
                    database: None,
                    secret_name: connection.secret_name.clone(),
                    password_key: connection.password_key.clone(),
                },
                connection,
            },
        })
    }
}

#[expect(
    clippy::disallowed_types,
    reason = "reads a rendered object as its operator's module does"
)]
fn dynamic(object: serde_json::Value) -> Option<zeabur_kube::DynamicObject> {
    serde_json::from_value(object).ok()
}

fn unusable(template: &Template) -> ApiError {
    ApiError::from(Problem::new(
        Kind::Internal,
        format!(
            "Zeabur could not read where services reach what template {} makes.",
            template.id
        ),
    ))
}

fn input<'a>(template: &'a Template, name: &str) -> Option<&'a TemplateInput> {
    template.inputs.iter().find(|input| input.name == name)
}

fn text(value: &InputScalar) -> String {
    match value {
        InputScalar::Boolean(b) => b.to_string(),
        InputScalar::Integer(i) => i.to_string(),
        InputScalar::String(s) => s.clone(),
    }
}

fn default_of(template: &Template, name: &str) -> Option<String> {
    match input(template, name)?.schema.default.as_ref()? {
        InputValue::Scalar(value) => Some(text(value)),
        InputValue::List(_) => None,
    }
}

/// The version of `template` for the tag of `image`, and whether the tag names it. A PostgreSQL
/// template offers several; the others have one.
fn version(template: &Template, image: &str) -> (String, bool) {
    let name = image.split('@').next().unwrap_or_default();
    let tag = name
        .rsplit('/')
        .next()
        .and_then(|last| last.split_once(':'))
        .map_or("", |(_, tag)| tag);
    let names = |version: &str| {
        tag.strip_prefix(version)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '-']))
    };
    // The version input of MariaDB and MongoDB is a pinned image.
    let choices = input(template, "version")
        .filter(|_| template.id == template_of(Counterpart::Postgresql))
        .and_then(|input| input.schema.choices.as_ref());
    let Some(choices) = choices else {
        return (template.version.clone(), names(&template.version));
    };
    choices.iter().map(text).find(|v| names(v)).map_or_else(
        || {
            let default = default_of(template, "version");
            (default.unwrap_or_else(|| template.version.clone()), false)
        },
        |version| (version, true),
    )
}

/// The buckets the users of the `MinIO` service `store` name: its `MINIO_DEFAULT_BUCKETS`, and the
/// `*BUCKET*` variables of the services that reach it.
fn buckets(conversion: &Conversion, store: &ComposeService) -> Vec<String> {
    let own = store
        .variables
        .iter()
        .filter(|v| v.name == "MINIO_DEFAULT_BUCKETS")
        .flat_map(|v| v.value.split([',', ';', ' ', '\n', '\t']))
        .filter_map(|bucket| bucket.split(':').next());
    let uses = |v: &ComposeVariable| v.refers.as_ref().is_some_and(|r| r.service == store.name);
    let named = conversion
        .services
        .iter()
        .filter(|service| service.variables.iter().any(uses))
        .flat_map(|service| &service.variables)
        .filter(|v| v.name.contains("BUCKET") && v.refers.is_none())
        .map(|v| v.value.trim());
    let mut buckets: Vec<String> = Vec::new();
    for bucket in own.chain(named).filter(|bucket| is_bucket_name(bucket)) {
        if !buckets.iter().any(|b| b == bucket) {
            buckets.push(bucket.to_owned());
        }
    }
    buckets
}

impl Target {
    pub(super) fn address(&self) -> HostPort {
        HostPort {
            host: self.connection.host.clone(),
            port: self.connection.port,
        }
    }

    /// The variables `variable` becomes, by the `part` of the connection it holds; none when it
    /// stays as written. `all` are the variables of the same service.
    pub(super) fn rewrite(
        &self,
        variable: &ComposeVariable,
        all: &[ComposeVariable],
        part: Part,
    ) -> Option<Vec<ServiceVariable>> {
        let name = variable.name.as_str();
        let Self {
            app, connection, ..
        } = self;
        let store = matches!(self.counterpart, Counterpart::ObjectStorage);
        Some(match part {
            Part::Url => self.url(variable, all),
            Part::Host => {
                // The value's own port, which a pooler in the file can differ in; the gateway of
                // object storage has one port.
                let own_port = variable.value.split(':').nth(1).map(|own| {
                    if store {
                        connection.port.to_string()
                    } else {
                        own.to_owned()
                    }
                });
                let host = &connection.host;
                let value = own_port.map_or_else(|| host.clone(), |own| format!("{host}:{own}"));
                vec![literal(name, value)]
            }
            Part::Password => vec![self.secret(name, &app.password_key)],
            Part::User => vec![match (&connection.username_key, store) {
                (Some(key), true) => self.secret(name, key),
                _ => literal(name, app.username.clone()),
            }],
            Part::Database => vec![literal(name, app.database.clone()?)],
            Part::Mention => return None,
        })
    }

    fn secret(&self, name: &str, key: &str) -> ServiceVariable {
        ServiceVariable {
            name: name.to_owned(),
            value: String::new(),
            value_from: Some(EnvValueFrom {
                secret_name: Some(self.app.secret_name.clone()),
                key: Some(key.to_owned()),
                config_map_name: None,
                field_path: None,
            }),
            expands: false,
        }
    }

    /// The connection URL as the variable `name`, in place of `written`: PostgreSQL's from its
    /// Secret; for the others, the password before the URL that reads it. It keeps the number of
    /// a Redis database, and the options. MongoDB's options are the operator's, because those
    /// written name the file's own user and replica set.
    fn url(&self, variable: &ComposeVariable, all: &[ComposeVariable]) -> Vec<ServiceVariable> {
        let ComposeVariable {
            name,
            value: written,
            ..
        } = variable;
        let beside = |main, companion| free_beside(variable, all, main, companion);
        let after_host = written
            .split_once("://")
            .and_then(|(_, rest)| Some(rest.get(rest.find(['/', '?'])?..)?.replace('$', "$$")))
            .unwrap_or_default();
        let options = after_host
            .find('?')
            .and_then(|at| after_host.get(at..))
            .unwrap_or_default();
        let HostPort { host, port } = self.address();
        let user = &self.app.username;
        let database = self.app.database.as_deref().unwrap_or_default();
        // The usual name of the main variable, and of the password beside it, then the URL.
        let (password, url) = match self.counterpart {
            Counterpart::Postgresql if options.is_empty() => {
                return vec![self.secret(name, "uri")];
            }
            Counterpart::Postgresql => {
                let uri = beside("DATABASE_URL", "POSTGRES_URI");
                return vec![
                    self.secret(&uri, "uri"),
                    ServiceVariable {
                        expands: true,
                        ..literal(name, format!("$({uri}){options}"))
                    },
                ];
            }
            Counterpart::ObjectStorage => {
                return vec![literal(name, format!("http://{host}:{port}"))];
            }
            Counterpart::Mongodb => {
                let password = beside("MONGO_URL", "MONGOPASSWORD");
                let options = self
                    .connection
                    .options
                    .as_ref()
                    .map_or_else(String::new, |options| format!("{options}&"));
                let url = format!(
                    "mongodb://{user}:$({password})@{host}:{port}/{database}?{options}authSource={database}"
                );
                (password, url)
            }
            Counterpart::Mysql | Counterpart::Mariadb => {
                let password = beside("DATABASE_URL", "MYSQLPASSWORD");
                let url = format!("mysql://{user}:$({password})@{host}:{port}/{database}{options}");
                (password, url)
            }
            Counterpart::Dragonfly => {
                let password = beside("REDIS_URL", "REDIS_PASSWORD");
                let url = format!("redis://:$({password})@{host}:{port}{after_host}");
                (password, url)
            }
        };
        vec![
            self.secret(&password, &self.app.password_key),
            ServiceVariable {
                expands: true,
                ..literal(name, url)
            },
        ]
    }
}

fn literal(name: &str, value: String) -> ServiceVariable {
    ServiceVariable {
        name: name.to_owned(),
        value,
        value_from: None,
        expands: false,
    }
}

/// The name of the variable beside the URL `variable`: [`beside`], or with the URL's whole name
/// when the URL of another database has the same one. It gets a number when the service uses the
/// name for something else than the same password.
fn free_beside(
    variable: &ComposeVariable,
    all: &[ComposeVariable],
    main: &str,
    companion: &str,
) -> String {
    let short = beside(&variable.name, main, companion);
    let service = variable.refers.as_ref().map(|r| &r.service);
    // `DB_URL` and `DB_URI` of two databases.
    let shared = all.iter().any(|v| {
        v.refers
            .as_ref()
            .is_some_and(|r| r.part == Part::Url && Some(&r.service) != service)
            && beside(&v.name, main, companion) == short
    });
    let usual = if shared {
        format!("{}_{companion}", variable.name)
    } else {
        short
    };
    let taken = |name: &str| {
        all.iter().any(|v| {
            let same = v
                .refers
                .as_ref()
                .is_some_and(|r| r.part == Part::Password && Some(&r.service) == service);
            v.name == name && !v.value.is_empty() && !same
        })
    };
    let mut name = usual.clone();
    let mut number = 2;
    while taken(&name) {
        name = format!("{usual}_{number}");
        number += 1;
    }
    name
}

/// The name of the password beside the URL `name`: `companion` with what `name` has before
/// `main`, so `CACHE_REDIS_URL` reads `CACHE_REDIS_PASSWORD`.
fn beside(name: &str, main: &str, companion: &str) -> String {
    let stem = [main, "URL", "URI", "ENDPOINT"]
        .iter()
        .find_map(|suffix| name.strip_suffix(suffix))
        .map_or(name, |stem| stem.strip_suffix('_').unwrap_or(stem));
    if stem.is_empty() {
        companion.to_owned()
    } else {
        format!("{stem}_{companion}")
    }
}
