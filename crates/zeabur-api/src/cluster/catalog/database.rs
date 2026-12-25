//! Pinned database and object storage images from the default rendering of each catalog template.
//! Read once per snapshot. No installation or settings change happens on refresh.

use std::collections::BTreeMap;

use serde::Deserialize;
use zeabur_modules::databases::{Database, Engine};
use zeabur_modules::merge_patch::spec_of;
use zeabur_modules::{mariadb_operator, moco, percona_mongodb, seaweedfs};

#[expect(
    clippy::disallowed_types,
    reason = "the catalog renders objects of different kinds"
)]
type RenderedObject = serde_json::Value;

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

/// The version of the template `id` and its object of `kind`, rendered with its defaults.
fn default_object(
    catalog: &zeabur_catalog::Catalog,
    id: &str,
    kind: &str,
) -> Option<(String, RenderedObject)> {
    #[derive(Deserialize)]
    struct KindOf {
        kind: String,
    }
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
        .into_iter()
        .find(|o| KindOf::deserialize(o).is_ok_and(|k| k.kind == kind))?;
    Some((template.version, object))
}

impl Patch {
    pub(super) fn latest(catalog: &zeabur_catalog::Catalog, engine: Engine) -> Option<Self> {
        let (id, kind) = match engine {
            Engine::Mysql => ("mysql", "MySQLCluster"),
            Engine::Mariadb => ("mariadb", "MariaDB"),
            Engine::Mongodb => ("mongodb", "PerconaServerMongoDB"),
            Engine::Postgresql | Engine::Dragonfly => return None,
        };
        let (version, object) = default_object(catalog, id, kind)?;
        let image = match engine {
            Engine::Mysql => {
                spec_of::<moco::writes::ClusterEdit>(&object)
                    .ok()?
                    .pod_template?
                    .spec?
                    .containers?
                    .into_iter()
                    .find(|c| c.name.as_deref() == Some("mysqld"))?
                    .image?
            }
            Engine::Mariadb => {
                spec_of::<mariadb_operator::writes::ClusterEdit>(&object)
                    .ok()?
                    .image?
            }
            Engine::Mongodb => {
                let spec: percona_mongodb::writes::ClusterEdit = spec_of(&object).ok()?;
                spec.image?.as_str()?.to_owned()
            }
            Engine::Postgresql | Engine::Dragonfly => return None,
        };
        Self::pinned(version, image)
    }

    /// The object storage image of the catalog.
    pub(super) fn latest_store(catalog: &zeabur_catalog::Catalog) -> Option<Self> {
        let (version, object) = default_object(catalog, "seaweedfs", "Seaweed")?;
        let spec: seaweedfs::writes::StoreEdit = spec_of(&object).ok()?;
        Self::pinned(version, spec.image?)
    }

    /// `image` when its tag is `version` and it has a digest.
    fn pinned(version: String, image: String) -> Option<Self> {
        let (named, digest) = image.split_once("@sha256:")?;
        let pinned = digest.len() == 64
            && digest.bytes().all(|b| b.is_ascii_hexdigit())
            && named.rsplit_once(':')?.1 == version;
        pinned.then_some(Self { version, image })
    }

    /// Whether it is a newer release of the line of a store's `image`. `SeaweedFS` numbers its
    /// releases `4.57`: the first number is the line.
    pub(crate) fn applies_to_store(&self, image: Option<&str>) -> bool {
        let numbers = |version: &str| {
            let (line, release) = version.split_once('.')?;
            Some((line.parse::<u32>().ok()?, release.parse::<u32>().ok()?))
        };
        let tagged = |image: &str| {
            let (repository, version) = image.split('@').next()?.rsplit_once(':')?;
            let repository = repository.strip_prefix("docker.io/").unwrap_or(repository);
            Some((repository.to_owned(), numbers(version)?))
        };
        let Some(((repository, current), (target, next))) =
            image.and_then(tagged).zip(tagged(&self.image))
        else {
            return false;
        };
        repository == target && current.0 == next.0 && current.1 < next.1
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

    #[test]
    fn a_store_is_offered_only_a_newer_release_of_its_line() {
        let patch = Patch {
            version: "4.57".into(),
            image: "chrislusf/seaweedfs:4.57@sha256:abcd".into(),
        };
        for (image, offered) in [
            ("chrislusf/seaweedfs:4.48", true),
            ("docker.io/chrislusf/seaweedfs:4.9@sha256:abcd", true),
            ("chrislusf/seaweedfs:4.57", false),
            ("chrislusf/seaweedfs:4.60", false),
            ("chrislusf/seaweedfs:3.99", false),
            ("chrislusf/seaweedfs:4.48_large_disk", false),
            ("chrislusf/seaweedfs:latest", false),
            ("private/seaweedfs:4.48", false),
            ("chrislusf/seaweedfs", false),
        ] {
            assert_eq!(patch.applies_to_store(Some(image)), offered, "{image}");
        }
        assert!(!patch.applies_to_store(None));
    }
}
