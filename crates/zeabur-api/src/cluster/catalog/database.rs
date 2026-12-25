//! Pinned database images from the default rendering of each catalog template.
//! Read once per snapshot. No installation or settings change happens on refresh.

use std::collections::BTreeMap;

use serde::Deserialize;
use zeabur_modules::databases::{Database, Engine};
use zeabur_modules::merge_patch::spec_of;
use zeabur_modules::{mariadb_operator, moco, percona_mongodb};

/// The database image of a rendered template. MOCO publishes four-part versions, and Percona adds a
/// build number (`8.0.32-14`).
#[derive(Debug)]
pub struct Patch {
    /// The database version shown in settings.
    pub version: String,
    /// The catalog image, including its digest.
    pub image: String,
}

fn release(version: &str) -> Option<[u32; 4]> {
    let mut parts = version.split(['.', '-']).map(|part| {
        if part.bytes().all(|b| b.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    });
    let result = [
        parts.next()??,
        parts.next()??,
        parts.next()??,
        parts.next().unwrap_or(Some(0))?,
    ];
    parts.next().is_none().then_some(result)
}

impl Patch {
    pub(super) fn latest(catalog: &zeabur_catalog::Catalog, engine: Engine) -> Option<Self> {
        #[derive(Deserialize)]
        struct KindOf {
            kind: String,
        }
        let (id, kind) = match engine {
            Engine::Mysql => ("mysql", "MySQLCluster"),
            Engine::Mariadb => ("mariadb", "MariaDB"),
            Engine::Mongodb => ("mongodb", "PerconaServerMongoDB"),
            Engine::Postgresql | Engine::Dragonfly => return None,
        };
        let template = catalog.template(id).ok()?;
        let rendered = catalog
            .render(
                id,
                &zeabur_catalog::RenderOptions {
                    namespace: "default",
                    inputs: &BTreeMap::new(),
                },
            )
            .ok()?;
        let object = rendered
            .objects
            .iter()
            .find(|o| KindOf::deserialize(*o).is_ok_and(|k| k.kind == kind))?;
        let image = match engine {
            Engine::Mysql => {
                spec_of::<moco::writes::ClusterEdit>(object)
                    .ok()?
                    .pod_template?
                    .spec?
                    .containers?
                    .into_iter()
                    .find(|c| c.name.as_deref() == Some("mysqld"))?
                    .image?
            }
            Engine::Mariadb => {
                spec_of::<mariadb_operator::writes::ClusterEdit>(object)
                    .ok()?
                    .image?
            }
            Engine::Mongodb => {
                let spec: percona_mongodb::writes::ClusterEdit = spec_of(object).ok()?;
                spec.image?.as_str()?.to_owned()
            }
            Engine::Postgresql | Engine::Dragonfly => return None,
        };
        let (named, digest) = image.split_once("@sha256:")?;
        if digest.len() != 64
            || !digest.bytes().all(|b| b.is_ascii_hexdigit())
            || named.rsplit_once(':')?.1 != template.version
        {
            return None;
        }
        Some(Self {
            version: template.version,
            image,
        })
    }

    /// Whether it is offered to `database`: its operator does not update it on its own, and this
    /// release is newer.
    pub(crate) fn updates(&self, database: &Database) -> bool {
        database.automatic_updates != Some(true) && self.applies(database.image.as_deref())
    }

    fn applies(&self, image: Option<&str>) -> bool {
        let Some((repository, version)) = image.and_then(|i| i.split('@').next()?.rsplit_once(':'))
        else {
            return false;
        };
        let Some((target, _)) = self
            .image
            .split('@')
            .next()
            .and_then(|i| i.rsplit_once(':'))
        else {
            return false;
        };
        let Some((current, next)) = release(version).zip(release(&self.version)) else {
            return false;
        };
        let on_docker_hub = |name: &str| name.strip_prefix("docker.io/").unwrap_or(name).to_owned();
        on_docker_hub(repository) == on_docker_hub(target)
            && current[0] == next[0]
            && current[1] == next[1]
            && current < next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_newer_patches_in_the_same_repository_and_release_line_are_offered() {
        let patch = Patch {
            version: "8.4.13.1".into(),
            image: "mysql:8.4.13.1@sha256:abcd".into(),
        };
        for image in ["mysql:8.4.9", "mysql:8.4.13@sha256:abcd", "mysql:8.4.13.0"] {
            assert!(patch.applies(Some(image)), "{image}");
        }
        for image in [
            "mysql:8.4.13.1",
            "mysql:8.4.14",
            "mysql:8.3.1",
            "mysql:7.4.3",
            "mysql:8.4.13-rc",
            "mysql:8.4.13.rc",
            "mysql:8.4",
            "mysql:latest",
            "private/mysql:8.4.12",
            "mysql@sha256:abc",
        ] {
            assert!(!patch.applies(Some(image)), "{image}");
        }
        assert!(!patch.applies(None));

        let percona = Patch {
            version: "8.0.32-14".into(),
            image: "docker.io/percona/percona-server-mongodb:8.0.32-14@sha256:abcd".into(),
        };
        for (tag, offered) in [
            ("8.0.12-4", true),
            ("8.0.32-13", true),
            ("8.0.32-14", false),
            ("7.0.43-23", false),
        ] {
            let image = format!("percona/percona-server-mongodb:{tag}");
            assert_eq!(percona.applies(Some(&image)), offered, "{image}");
        }
    }
}
