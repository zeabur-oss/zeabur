//! `GET /projects/{p}/databases/{engine}/{name}/export`: a database's dump, streamed as a file.
//!
//! The engine's own dump tool runs in the database's server container, through the person's
//! `pods/exec`, as a terminal would. Its output goes to the browser as it is made, a chunk at a
//! time, so memory stays bounded for any size. Each dump is one consistent snapshot:
//!
//! - PostgreSQL: `pg_dump --format=custom` in the primary, as `postgres` over the local socket
//!   [pg-dump]. A dump is one transaction.
//! - MongoDB: `mongodump --archive --gzip --oplog` as the operator's backup user, whose password
//!   the operator mounts in each member [mongodump].
//! - MySQL and MariaDB: `mysqldump` or `mariadb-dump` with `--single-transaction` of every database
//!   but the system ones, compressed with `gzip` [mysqldump]. MariaDB's root password is in the
//!   server container's environment. MOCO's is not, so Zeabur reads `moco-writable`'s password from
//!   the Secret as the person and writes it to the command's standard input. It is never logged or
//!   kept.
//!
//! Zeabur waits for the first bytes before it answers, so a dump that fails at once is a problem,
//! not a broken file. A dump that fails later ends the download with an error.
//!
//! [pg-dump]: https://www.postgresql.org/docs/current/app-pgdump.html
//! [mongodump]: https://www.mongodb.com/docs/database-tools/mongodump/
//! [mysqldump]: https://dev.mysql.com/doc/refman/8.4/en/mysqldump.html

use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse as _, Response};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use zeabur_core::message::Message;
use zeabur_core::problem::{Kind, Problem};
use zeabur_kube::k8s_openapi::jiff::Timestamp;
use zeabur_kube::{Cluster, ClusterError, ClusterExt as _, ExecStream, ExitStatus, read_error};
use zeabur_modules::databases::{Database, DatabaseProvider, Engine, Objects};
use zeabur_modules::moco;

use crate::error::{ApiError, Problems, get_read, read_problem};
use crate::extract::Path;
use crate::handlers::{AppState, Person};
use crate::pods::exec::{exec_refusal, exec_right};

/// The size of each chunk sent.
const CHUNK: usize = 64 * 1024;

/// A dump: where it runs, what it runs, and what it is called.
struct Dump {
    pod: String,
    container: &'static str,
    command: Vec<String>,
    /// Written to the command's standard input, then closed.
    input: Option<Vec<u8>>,
    extension: &'static str,
}

/// Bash that escapes `\` and `"` in `$p`, for a value inside double quotes in an option or YAML
/// file.
const ESCAPE_QUOTED: &str = r#"p=${p//\\/\\\\}; p=${p//\"/\\\"};"#;

const SYSTEM_SCHEMAS: &str = "'mysql','information_schema','performance_schema','sys'";

/// Where a SQL dump's script reads the password.
#[derive(Clone, Copy)]
enum PasswordSource {
    /// The first line of standard input.
    Stdin,
    /// The server container's environment variable.
    Env(&'static str),
}

/// A Bash script that dumps every database but the system ones with `client` and `dump`, as
/// `user` with the password from `source`.
fn sql_dump(
    client: &str,
    dump: &str,
    user: &str,
    source: PasswordSource,
    extra: &str,
) -> Vec<String> {
    let (read, variable) = match source {
        PasswordSource::Stdin => ("IFS= read -r password\n", "password"),
        PasswordSource::Env(variable) => ("", variable),
    };
    let script = format!(
        "set -o pipefail\n{read}\
         options() {{ local p=\"${variable}\"; {ESCAPE_QUOTED} printf '[client]\\nuser=%s\\npassword=\"%s\"\\nhost=127.0.0.1\\n' '{user}' \"$p\"; }}\n\
         names=$({client} --defaults-extra-file=<(options) -N -B -e \"SELECT schema_name FROM information_schema.schemata WHERE schema_name NOT IN ({SYSTEM_SCHEMAS})\") || exit\n\
         if [ -z \"$names\" ]; then printf -- '-- No databases\\n' | gzip; exit 0; fi\n\
         mapfile -t schemas <<< \"$names\"\n\
         {dump} --defaults-extra-file=<(options) --single-transaction --quick --routines --triggers --events{extra} --databases -- \"${{schemas[@]}}\" | gzip\n"
    );
    vec!["bash".to_owned(), "-c".to_owned(), script]
}

/// The dump of `database`, which may read `secret` (a Secret's values) for its password.
async fn plan(cluster: &dyn Cluster, project: &str, database: &Database) -> Result<Dump, ApiError> {
    let first = |fallback: String| database.overview.primary.clone().unwrap_or(fallback);
    let name = &database.id.name;
    Ok(match database.id.engine {
        Engine::Postgresql => Dump {
            pod: first(format!("{name}-1")),
            container: "postgres",
            command: vec![
                "pg_dump".to_owned(),
                "--format=custom".to_owned(),
                format!(
                    "--dbname={}",
                    database
                        .overview
                        .connection
                        .database
                        .as_deref()
                        .unwrap_or("app")
                ),
            ],
            input: None,
            extension: "dump",
        },
        Engine::Mongodb => Dump {
            pod: first(format!("{name}-rs0-0")),
            container: "mongod",
            command: vec![
                "bash".to_owned(),
                "-c".to_owned(),
                format!(
                    "exec mongodump --quiet --archive --gzip --oplog --authenticationDatabase=admin \
                     --username=\"$(cat /etc/users-secret/MONGODB_BACKUP_USER)\" \
                     --config=<(p=$(cat /etc/users-secret/MONGODB_BACKUP_PASSWORD); {ESCAPE_QUOTED} printf 'password: \"%s\"\\n' \"$p\")"
                ),
            ],
            input: None,
            extension: "archive.gz",
        },
        Engine::Mysql => {
            let secret = &format!("moco-{name}");
            let values = cluster.reveal_secret(project, secret).await.map_err(|e| {
                read_problem(
                    e,
                    &format!("secret {secret}"),
                    get_read("", "secrets", Some(project), secret),
                )
            })?;
            let mut password = values
                .get(moco::WRITABLE_KEY)
                .cloned()
                .ok_or_else(|| failed(&format!("Secret {secret} holds no password.")))?;
            password.push(b'\n');
            Dump {
                pod: first(format!("moco-{name}-0")),
                container: "mysqld",
                command: sql_dump(
                    "mysql",
                    "mysqldump",
                    moco::WRITABLE,
                    PasswordSource::Stdin,
                    " --set-gtid-purged=OFF",
                ),
                input: Some(password),
                extension: "sql.gz",
            }
        }
        Engine::Mariadb => Dump {
            pod: first(format!("{name}-0")),
            container: "mariadb",
            command: sql_dump(
                "mariadb",
                "mariadb-dump",
                "root",
                PasswordSource::Env("MARIADB_ROOT_PASSWORD"),
                "",
            ),
            input: None,
            extension: "sql.gz",
        },
        Engine::Dragonfly => {
            return Err(failed(
                "Dragonfly has no dump to export; its data is on its volume.",
            ));
        }
    })
}

fn failed(detail: &str) -> ApiError {
    let mut problem = Problem::new(Kind::Conflict, detail);
    problem.summary = Message::new("databases.exportFailed").with("detail", detail);
    ApiError::from(problem)
}

/// The database `name` of `engine`, read as the person, from the provider Zeabur manages it with.
async fn find(
    cluster: &dyn Cluster,
    project: &str,
    engine: Engine,
    name: &str,
) -> Result<Database, ApiError> {
    let not_found = || {
        ApiError::from(Problem::new(
            Kind::NotFound,
            format!("Database {name} could not be found."),
        ))
    };
    let provider = DatabaseProvider::managed(engine).ok_or_else(not_found)?;
    let read = &provider.clusters;
    let object = cluster
        .find_object(&read.resource(), Some(project), name)
        .await
        .map_err(|e| {
            read_problem(
                e,
                &format!("database {name}"),
                get_read(read.group, read.resource, Some(project), name),
            )
        })?
        .ok_or_else(not_found)?;
    let database = provider.database(project, &object, &Objects::default());
    if database.unread().is_some() {
        let why = database.details.message.unwrap_or_default();
        return Err(ApiError::from(Problem::new(Kind::Invalid, why)));
    }
    Ok(database)
}

fn exec_problem(error: ClusterError, project: &str, pod: &str) -> ApiError {
    exec_refusal(read_problem(
        error,
        &format!("a dump in pod {pod}"),
        exec_right(project, pod),
    ))
}

/// The database's dump, streamed as it is made.
#[utoipa::path(get, path = "/api/v1/projects/{project}/databases/{engine}/{name}/export", tag = "projects",
    operation_id = "exportDatabase",
    params(("project" = crate::rules::ProjectName, Path, description = "The project's namespace"),
           ("engine" = String, Path, description = "`postgresql`, `mongodb`, `mysql` or `mariadb`"),
           ("name" = String, Path, description = "The database")),
    responses((status = 200, description = "The dump's bytes", content_type = "application/octet-stream"),
              Problems<403>,
              Problems<404>,
              Problems<409>))]
pub(crate) async fn export(
    State(state): State<AppState>,
    Person(cluster): Person,
    Path((project, engine, name)): Path<(String, Engine, String)>,
) -> Result<Response, ApiError> {
    let database = find(cluster.as_ref(), &project, engine, &name).await?;
    let dump = plan(cluster.as_ref(), &project, &database).await?;
    let ExecStream {
        mut input,
        mut output,
        error,
        exit,
    } = cluster
        .stream(&project, &dump.pod, dump.container, &dump.command)
        .await
        .map_err(|e| exec_problem(e, &project, &dump.pod))?;
    if let Some(bytes) = dump.input {
        // A failed write shows as the dump's own failure below.
        let _written = input.write_all(&bytes).await;
    }
    drop(input);
    let stderr = tokio::spawn(read_error(error));
    let mut first = vec![0_u8; CHUNK];
    let n = output.read(&mut first).await.unwrap_or(0);
    if n == 0 {
        let status = exit.await;
        let words = String::from_utf8_lossy(&stderr.await.unwrap_or_default())
            .trim()
            .to_owned();
        let tool = dump.command.first().cloned().unwrap_or_default();
        return Err(match status {
            ExitStatus::CommandNotFound => failed(&format!(
                "Container {} has no {tool}, which the dump takes.",
                dump.container
            )),
            ExitStatus::Exited(0) => failed("The dump wrote nothing."),
            ExitStatus::Exited(_) | ExitStatus::Failed(_) => failed(if words.is_empty() {
                "The dump failed without a message."
            } else {
                &words
            }),
        });
    }
    first.truncate(n);
    let exported: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        crate::used::tell(&state, zeabur_telemetry::Feature::DatabaseExported);
    });
    let stream = (output, Some(first), Some(exit));
    let body = futures_util::stream::unfold(stream, move |(mut output, first, exit)| {
        let exported = Arc::clone(&exported);
        async move {
            if let Some(chunk) = first {
                return Some((Ok(chunk), (output, None, exit)));
            }
            let exit = exit?;
            let mut buffer = vec![0_u8; CHUNK];
            match output.read(&mut buffer).await {
                Ok(0) => match exit.await {
                    ExitStatus::Exited(0) => {
                        exported();
                        None
                    }
                    ExitStatus::Exited(_) | ExitStatus::CommandNotFound | ExitStatus::Failed(_) => {
                        Some((
                            Err(std::io::Error::other("the dump failed")),
                            (output, None, None),
                        ))
                    }
                },
                Ok(n) => {
                    buffer.truncate(n);
                    Some((Ok(buffer), (output, None, Some(exit))))
                }
                Err(e) => Some((Err(e), (output, None, None))),
            }
        }
    });
    let stamp = Timestamp::now().strftime("%Y%m%d-%H%M%S").to_string();
    let mut response = Body::from_stream(body).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        crate::pods::files::disposition(&format!("{name}-{stamp}.{}", dump.extension)),
    );
    Ok(response)
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::process::Command;

    use super::*;

    const SCHEMAS: &str = "printf '%s\\n' '-x y*' 'plain'";

    /// Runs the dump's script with `client` as the body of the client.
    fn output(client: &str) -> std::process::Output {
        let script = sql_dump("client", "dump", "root", PasswordSource::Env("PW"), "")
            .pop()
            .unwrap();
        Command::new("bash")
            .arg("-c")
            .arg(format!(
                "client() {{ {client}; }}\n\
                 dump() {{ for a; do printf '[%s]\\n' \"$a\"; done; cat \"${{1#--defaults-extra-file=}}\"; }}\n\
                 {script}"
            ))
            .env("PW", "a\"b\\c")
            .output()
            .unwrap()
    }

    fn run(client: &str) -> String {
        let output = output(client);
        assert!(output.status.success(), "{output:?}");
        let mut text = String::new();
        flate2::read::GzDecoder::new(output.stdout.as_slice())
            .read_to_string(&mut text)
            .unwrap();
        text
    }

    #[test]
    fn a_dump_fails_when_the_names_of_the_databases_could_not_be_read() {
        for client in ["return 1", "echo shop; return 1"] {
            let output = output(client);
            assert!(!output.status.success(), "{client}");
            assert!(output.stdout.is_empty(), "{client}");
        }
    }

    #[test]
    fn a_server_without_databases_gives_an_empty_dump() {
        assert_eq!(run("true"), "-- No databases\n");
    }

    #[test]
    fn a_dump_names_each_database_whole_after_the_end_of_options() {
        let text = run(SCHEMAS);
        let lines: Vec<&str> = text.lines().collect();
        let at = lines.iter().position(|l| *l == "[--]").unwrap();
        assert_eq!(&lines[at + 1..at + 3], ["[-x y*]", "[plain]"], "{text}");
    }

    #[test]
    fn a_password_with_a_quote_or_backslash_is_written_escaped() {
        let text = run(SCHEMAS);
        assert!(text.contains("password=\"a\\\"b\\\\c\"\n"), "{text}");
    }
}
