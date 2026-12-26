//! How to install a catalogue component, in four forms: Helm commands, a K3s/RKE2 `HelmChart`, Flux
//! objects and an Argo CD `Application`.
//!
//! Each is a text to copy, or to commit to a Git repository a GitOps tool watches
//! (`zeaburctl components export`). Each renders the component's releases in order, with the
//! catalogue's pinned versions and the release's values. A person sets the values of its
//! `settings` over them, as Helm merges values files: maps merged and lists replaced
//! [helm-values].
//!
//! - **Helm** writes the values to a file and passes it (`--values`). `helm upgrade --install`
//!   installs or upgrades in one command [helm-upgrade]; a chart from an HTTP repository is named
//!   with `--repo`.
//! - **K3s/RKE2** writes a `HelmChart` for the Helm controller both run, which installs it; the
//!   file can go in the server's auto-deploying manifests directory [k3s-helm] [rke2-helm]. Values
//!   are merged into `valuesContent`.
//! - **Flux** writes the chart's source (`OCIRepository` for an OCI chart, pinned to the catalog's
//!   digest, or `HelmRepository` for an HTTP repository) and a `HelmRelease` that waits for the
//!   component's chart release before it [flux-helmrelease] [flux-ocirepository]. Namespaces are
//!   kept when Flux prunes, as Zeabur keeps them on removal.
//! - **Argo CD** writes an `Application` with the values in `helm.valuesObject`; an OCI chart also
//!   needs a repository Secret with `enableOCI` [argocd-helm].
//!
//! A component k3s also packages (Traefik, metrics-server) cannot run beside k3s's copy: two
//! Traefiks compete for ports 80 and 443, two metrics-servers for the `v1beta1.metrics.k8s.io`
//! `APIService`, and the k3s form's `HelmChart kube-system/<name>` would overwrite k3s's own, which
//! k3s re-applies on its next restart. So every form, on k3s, begins with how to disable the
//! packaged one first (`disable` in `/etc/rancher/k3s/config.yaml` on every server, then a
//! restart), and what that removes [k3s-packaged]. RKE2 packages its own copies, which the
//! catalog names per distribution, and chooses its ingress controller with `ingress-controller`
//! in `/etc/rancher/rke2/config.yaml` [rke2-packaged] [rke2-ingress], so the comment gives that
//! form too. The guide lists the k3s add-ons.
//!
//! Releases that are manifests (by URL or inline) are applied with `kubectl apply
//! --server-side` in the Helm form, and listed in the others for the person's own repository.
//! The Secrets of the component are created before the releases, by a `kubectl create` command: the
//! Helm form runs it, and the others hold it as a comment. It leaves a Secret that exists as it is.
//! A key a person gives is a `<key>` placeholder, and `openssl rand` makes a generated one. Each
//! release that needs a setting before install says so in a comment. A value Zeabur generates into
//! a release's layer (a Service's fixed `ClusterIP`) is a `<...>` placeholder that the comment
//! lists.
//!
//! [helm-values]: https://helm.sh/docs/chart_template_guide/values_files/
//! [helm-upgrade]: https://helm.sh/docs/helm/helm_upgrade/
//! [k3s-helm]: https://docs.k3s.io/add-ons/helm
//! [flux-helmrelease]: https://fluxcd.io/flux/components/helm/helmreleases/
//! [flux-ocirepository]: https://fluxcd.io/flux/components/source/ocirepositories/
//! [argocd-helm]: https://argo-cd.readthedocs.io/en/stable/user-guide/helm/
//! [k3s-packaged]: https://docs.k3s.io/installation/packaged-components
//! [rke2-helm]: https://docs.rke2.io/helm
//! [rke2-packaged]: https://docs.rke2.io/advanced
//! [rke2-ingress]: https://docs.rke2.io/networking/networking_services

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;
use zeabur_catalog_engine::pod_security::Level;
use zeabur_catalog_engine::steps::ChartRelease;
use zeabur_catalog_engine::{self as engine};
use zeabur_catalog_format::common::{Distribution, Encoding, Generate, Reference};
use zeabur_catalog_format::component::{self, Component, Secret as CatalogSecret};
use zeabur_catalog_format::values::set_path;
use zeabur_kube::k8s_openapi::Resource;
use zeabur_model::kernel::isolation::PLATFORM_LABEL;
use zeabur_model::kernel::names::is_system_namespace;

use crate::api::ComponentFile;
use crate::zeabur;

/// One way to install a component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum InstallFormat {
    /// Shell commands: `kubectl` and `helm upgrade --install`.
    Helm,
    /// A K3s/RKE2 `HelmChart` object.
    K3s,
    /// Flux source and `HelmRelease` objects.
    Flux,
    /// An Argo CD `Application`.
    ArgoCd,
}

/// One rendering of the install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstallText {
    /// The form.
    pub format: InstallFormat,
    /// The text to copy: shell for Helm, YAML for the others.
    pub text: String,
}

/// How privileged a component is, from the catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Security {
    /// The Pod Security level its namespaces need: `restricted`, `baseline` or `privileged`.
    pub pod_security: String,
}

/// A Secret key the install needs from the person, or generates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstallInput {
    /// The key, `namespace/name/key`; its key is the `<key>` placeholder in the texts.
    pub name: String,
    /// What it is.
    pub description: String,
    /// It must be given.
    pub required: bool,
    /// It is generated at random, not asked for.
    pub generated: bool,
}

/// How to install one catalogue component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstallGuide {
    /// Its id (`traefik`).
    pub component: String,
    /// What it needs installed first: a component id, or a capability that any of its
    /// components provides.
    pub requires: Vec<String>,
    /// Its RBAC and network access.
    pub security: Security,
    /// Secret keys asked for or generated.
    pub inputs: Vec<InstallInput>,
    /// The values a person sets before install, as `<release>: <path>: <what is wrong>` with the
    /// catalog's values alone.
    pub settings: Vec<String>,
    /// Other components whose releases it adds values to, by id; those values
    /// are not in these texts.
    pub contributes_to: Vec<String>,
    /// K3s packaged components of the same kind (`traefik`, `metrics-server`) that must be
    /// turned off on K3s, or RKE2's copies on RKE2, before installing this one; each text begins
    /// by saying how.
    pub replaces_k3s_packaged: Vec<String>,
    /// The texts, one per form.
    pub formats: Vec<InstallText>,
}

/// Why a guide could not be rendered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InstallError {
    /// No such component in the catalogue.
    #[error("Zeabur Catalog has no component {0}")]
    UnknownComponent(String),
    /// The component needs something this build does not know: a release type, a Pod Security
    /// level or a way to generate an input.
    #[error("Zeabur Catalog, {0}: this build cannot install it ({1})")]
    Unknown(String, String),
    /// The catalogue file or its values do not parse; a test renders them all.
    #[error("Zeabur Catalog, {0}: {1}")]
    Catalogue(String, String),
}

/// The shell command that makes a random value like the one Zeabur generates.
fn random(secret: &CatalogSecret) -> Option<String> {
    let Some(Generate::Random { bytes, encoding }) = &secret.generate else {
        return None;
    };
    Some(if *encoding == Encoding::Base64url {
        format!("openssl rand -base64 {bytes} | tr '+/' '-_' | tr -d '='")
    } else {
        format!("openssl rand -hex {bytes}")
    })
}

/// What a `generated` value of a release is, for a person who sets it.
fn what_is_generated(generate: Generate) -> String {
    match generate {
        Generate::ClusterIp => "a free address of the cluster's Service CIDR".to_owned(),
        Generate::Random { bytes, encoding } => format!(
            "{bytes} random bytes in {}",
            if encoding == Encoding::Base64url {
                "base64url"
            } else {
                "hex"
            }
        ),
        Generate::Unknown => "a value Zeabur generates".to_owned(),
    }
}

/// Keeps an object when Flux prunes: a Namespace holds the volumes and Secrets a component leaves
/// [flux-prune].
///
/// [flux-prune]: https://fluxcd.io/flux/components/kustomize/kustomizations/#prune
const FLUX_PRUNE: &str = "kustomize.toolkit.fluxcd.io/prune";

/// A release of the file, as the forms render it.
#[expect(
    clippy::disallowed_types,
    reason = "chart values, whose schema the chart owns"
)]
struct Release<'a> {
    name: &'a str,
    namespace: &'a str,
    /// The Helm release name; `name` for manifests.
    helm_name: &'a str,
    skip_if_present: &'a [String],
    source: Source<'a>,
    values: Option<&'a Map<String, Value>>,
    settings: Option<&'a Map<String, Value>>,
    /// The values Zeabur generates on install, which a person sets in a guide.
    generated: &'a [component::Generated],
}

/// What one release installs.
enum Source<'a> {
    /// A chart from an OCI registry: `oci://host/path/name`.
    Oci {
        url: &'a str,
        version: &'a str,
        /// The chart's manifest digest.
        digest: &'a str,
    },
    /// A chart from an HTTP repository.
    Repo {
        repo: &'a str,
        chart: &'a str,
        version: &'a str,
    },
    /// Manifests at these URLs.
    Urls(Vec<String>),
    /// Manifests as written.
    Manifests(&'a str),
}

impl<'a> Release<'a> {
    fn new(release: &'a component::Release) -> Result<Self, String> {
        Ok(match release {
            component::Release::Helm(r) => Self {
                name: &r.name,
                namespace: &r.namespace,
                helm_name: r.helm_name(),
                skip_if_present: &r.skip_if_present,
                source: match &r.repo {
                    None if r.chart.starts_with("oci://") => Source::Oci {
                        url: &r.chart,
                        version: &r.version,
                        digest: &r.chart_digest,
                    },
                    Some(repo) => Source::Repo {
                        repo,
                        chart: &r.chart,
                        version: &r.version,
                    },
                    None => return Err(format!("release {}: chart has no repository", r.name)),
                },
                values: Some(&r.values),
                settings: Some(&r.settings),
                generated: &r.generated,
            },
            component::Release::Manifest(r) => Self {
                name: &r.name,
                namespace: &r.namespace,
                helm_name: &r.name,
                skip_if_present: &r.skip_if_present,
                source: Source::Urls(r.resolved_urls()),
                values: None,
                settings: None,
                generated: &[],
            },
            component::Release::Inline(r) => Self {
                name: &r.name,
                namespace: &r.namespace,
                helm_name: &r.name,
                skip_if_present: &r.skip_if_present,
                source: Source::Manifests(&r.manifests),
                values: None,
                settings: None,
                generated: &[],
            },
            component::Release::Unknown => return Err("a release type it does not know".to_owned()),
        })
    }
}

/// The first thing `file` names that this build does not know: a release type, a Pod Security
/// level or a way to generate an input.
fn unknown(file: &Component) -> Option<String> {
    if file
        .releases
        .iter()
        .any(|r| matches!(r, component::Release::Unknown))
    {
        return Some("a release type".to_owned());
    }
    if Level::of(file.security.pod_security).is_none() {
        return Some("a Pod Security level".to_owned());
    }
    (!file.known()).then(|| "a way to generate a value".to_owned())
}

/// How to install the component of `file`.
///
/// Each text ends with the objects Zeabur adds to the component ([`zeabur::objects`]).
/// Apply them once the component is installed.
///
/// # Errors
///
/// A component Zeabur cannot install.
pub fn guide(file: &ComponentFile) -> Result<InstallGuide, InstallError> {
    let component = file.id.as_str();
    let file = &file.declaration;
    let catalogue = |message: String| InstallError::Catalogue(component.to_owned(), message);
    if let Some(unknown) = unknown(file) {
        return Err(InstallError::Unknown(component.to_owned(), unknown));
    }
    let rendered = Rendered::new(component, file).map_err(catalogue)?;
    let zeaburs = zeabur::yaml(component).map_err(catalogue)?;
    Ok(InstallGuide {
        component: component.to_owned(),
        requires: file
            .requires
            .iter()
            .map(|r| match r {
                Reference::Capability(name) | Reference::Component(name) => name.clone(),
            })
            .collect(),
        security: Security {
            pod_security: Level::of(file.security.pod_security)
                .map_or_else(String::new, |level| level.as_str().to_owned()),
        },
        inputs: file
            .secrets
            .iter()
            .map(|s| InstallInput {
                name: engine::inputs::secret_key(s),
                description: s.description.trim().to_owned(),
                required: s.required,
                generated: random(s).is_some(),
            })
            .collect(),
        settings: rendered.settings(),
        contributes_to: file
            .contributes
            .iter()
            .map(|c| c.target.component.clone())
            .collect(),
        replaces_k3s_packaged: file
            .detection
            .addons_on(Distribution::K3s)
            .map(str::to_owned)
            .collect(),
        formats: [
            InstallFormat::Helm,
            InstallFormat::K3s,
            InstallFormat::Flux,
            InstallFormat::ArgoCd,
        ]
        .into_iter()
        .map(|format| InstallText {
            format,
            text: rendered.text(format) + &zeaburs_text(component, format, &zeaburs),
        })
        .collect(),
    })
}

/// `yaml`, the objects Zeabur adds to `component`, in `format`; empty when there are none.
fn zeaburs_text(component: &str, format: InstallFormat, yaml: &str) -> String {
    if yaml.is_empty() {
        return String::new();
    }
    let comment = format!("# Zeabur's objects for {component}: apply them once it is installed.\n");
    if format == InstallFormat::Helm {
        format!(
            "\n{comment}kubectl apply --server-side --field-manager zeabur -f - <<'EOF'\n{yaml}EOF\n"
        )
    } else {
        format!("---\n{comment}{yaml}")
    }
}

/// A Secret of the component: `(namespace, name)`, and each of its keys.
type SecretInputs<'a> = ((&'a str, &'a str), Vec<(&'a CatalogSecret, &'a str)>);

/// The releases of a file, with their values.
struct Rendered<'a> {
    file: &'a Component,
    releases: Vec<Release<'a>>,
    /// Per release: its values, as YAML; empty when none.
    merged: Vec<String>,
    /// The Namespace of each release, as Zeabur's installer writes it, as YAML documents.
    namespaces: String,
    /// The same, kept when Flux prunes.
    flux_namespaces: String,
    /// Per release: its `HelmChart` as Zeabur's installer writes it, as YAML; `None` for
    /// manifests.
    charts: Vec<Option<String>>,
}

impl<'a> Rendered<'a> {
    fn new(id: &str, file: &'a Component) -> Result<Self, String> {
        let level = Level::of(file.security.pod_security)
            .ok_or_else(|| "a Pod Security level".to_owned())?;
        let releases = file
            .releases
            .iter()
            .map(Release::new)
            .collect::<Result<Vec<_>, _>>()?;
        let mut namespaces = String::new();
        let mut flux_namespaces = String::new();
        let mut seen = Vec::new();
        for release in &releases {
            if !seen.contains(&release.namespace)
                && let Some(namespace) =
                    engine::steps::namespace(release.namespace, level, &zeabur::namespace_labels())
            {
                seen.push(release.namespace);
                namespaces.push_str(&yaml(&namespace)?);
                namespaces.push_str("---\n");
                let mut kept = namespace;
                kept.metadata
                    .annotations
                    .get_or_insert_default()
                    .insert(FLUX_PRUNE.to_owned(), "disabled".to_owned());
                flux_namespaces.push_str(&yaml(&kept)?);
                flux_namespaces.push_str("---\n");
            }
        }
        let mut merged = Vec::new();
        let mut charts = Vec::new();
        for release in &releases {
            let mut values = release.values.cloned().unwrap_or_default();
            for generated in release.generated {
                if engine::inputs::lookup(&values, &generated.path)
                    .is_none_or(|v| v.is_null() || v.as_str() == Some(""))
                {
                    let placeholder = format!("<{}>", what_is_generated(generated.generate));
                    set_path(&mut values, &generated.path, Value::String(placeholder))
                        .map_err(|e| format!("{}: {e}", generated.path))?;
                }
            }
            let values = Value::Object(values);
            charts.push(Self::chart(id, release, &values)?);
            merged.push(if values.as_object().is_some_and(Map::is_empty) {
                String::new()
            } else {
                serde_saphyr::to_string(&values).map_err(|e| e.to_string())?
            });
        }
        Ok(Self {
            file,
            releases,
            merged,
            namespaces,
            flux_namespaces,
            charts,
        })
    }

    /// A chart release's `HelmChart`, as YAML; `None` for manifests.
    #[expect(
        clippy::disallowed_types,
        reason = "chart values, whose schema the chart owns"
    )]
    fn chart(id: &str, release: &Release<'_>, values: &Value) -> Result<Option<String>, String> {
        let (chart, repo, version) = match release.source {
            Source::Oci { url, version, .. } => (url, None, version),
            Source::Repo {
                repo,
                chart,
                version,
            } => (chart, Some(repo), version),
            Source::Urls(_) | Source::Manifests(_) => return Ok(None),
        };
        let empty = Map::new();
        let mut object = engine::steps::chart_object(
            &ChartRelease {
                name: release.helm_name,
                chart,
                repo,
                version,
                namespace: release.namespace,
            },
            values.as_object().unwrap_or(&empty),
        )?;
        engine::steps::label_release(&mut object.metadata, id, release.name);
        yaml(&object).map(Some)
    }

    /// What each release needs a person to set before install, as `<release>: <problem>`.
    fn settings(&self) -> Vec<String> {
        self.releases
            .iter()
            .flat_map(|release| {
                Self::to_set(release)
                    .into_iter()
                    .map(move |line| format!("{}: {line}", release.name))
            })
            .collect()
    }

    /// What `release` needs a person to set before install: the problems of its values with its
    /// `settings`, and each value Zeabur generates, which the guide holds as a placeholder.
    fn to_set(release: &Release<'_>) -> Vec<String> {
        let mut lines = match (release.settings, release.values) {
            (Some(schema), Some(values)) => engine::settings::problems(schema, values)
                .iter()
                .map(ToString::to_string)
                .collect(),
            _ => Vec::new(),
        };
        lines.extend(release.generated.iter().map(|g| {
            format!(
                "{}: {}, which Zeabur picks on install",
                g.path,
                what_is_generated(g.generate)
            )
        }));
        lines
    }

    /// The component's Secrets, each with its keys: several keys may share one Secret, so each
    /// Secret is written once with every key.
    fn secrets(&self) -> Vec<SecretInputs<'_>> {
        let mut secrets: Vec<SecretInputs<'_>> = Vec::new();
        for input in &self.file.secrets {
            let secret = &input.secret_ref;
            let id = (
                secret.namespace.as_deref().unwrap_or_default(),
                secret.name.as_str(),
            );
            let entry = (input, secret.key.as_str());
            match secrets.iter_mut().find(|(s, _)| *s == id) {
                Some((_, inputs)) => inputs.push(entry),
                None => secrets.push((id, vec![entry])),
            }
        }
        secrets
    }

    /// `kubectl` commands that make the namespaces of the releases and the secrets, label the
    /// releases' namespaces as the platform's, and give a privileged component its Pod Security
    /// level.
    fn namespace_commands(&self, secrets: &[SecretInputs<'_>]) -> String {
        let mut out = String::new();
        let exempt = self.exempt_namespaces();
        let releases: Vec<&str> = self
            .releases
            .iter()
            .map(|r| r.namespace)
            .filter(|ns| !is_system_namespace(ns))
            .collect();
        let mut namespaces: Vec<&str> = Vec::new();
        let wanted = exempt
            .iter()
            .map(|(ns, _)| *ns)
            .chain(releases.iter().copied());
        for ns in wanted.chain(secrets.iter().map(|((ns, _), _)| *ns)) {
            if !namespaces.contains(&ns) {
                namespaces.push(ns);
            }
        }
        for ns in namespaces {
            push(
                &mut out,
                format!(
                    "\nkubectl create namespace {ns} --dry-run=client -o yaml | kubectl apply -f -\n"
                ),
            );
            let mut labels = Vec::new();
            if releases.contains(&ns) {
                labels.push(format!("{PLATFORM_LABEL}=true"));
            }
            if let Some((_, level)) = exempt.iter().find(|(name, _)| *name == ns) {
                labels.extend(
                    engine::steps::POD_SECURITY_MODES
                        .iter()
                        .map(|mode| format!("{mode}={level}")),
                );
            }
            if !labels.is_empty() {
                push(
                    &mut out,
                    format!(
                        "kubectl label namespace {ns} --overwrite \\\n  {}\n",
                        labels.join(" \\\n  ")
                    ),
                );
            }
        }
        out
    }

    /// Shell commands for `kubectl` and Helm.
    fn helm(&self) -> String {
        let mut out = self.k3s_packaged();
        let secrets = self.secrets();
        out.push_str(&self.namespace_commands(&secrets));
        if !secrets.is_empty() {
            out.push_str(
                "# kubectl refuses to create a Secret that exists, and its values stay.\n",
            );
        }
        for secret in &secrets {
            out.push_str(&Self::secret_comments(secret));
            push(&mut out, Self::create_secret(secret));
        }
        for release in &self.releases {
            out.push('\n');
            push(&mut out, format!("# {}\n", release.name));
            out.push_str(&Self::settings_comment(release));
            let indent = if release.skip_if_present.is_empty() {
                ""
            } else {
                let checks: Vec<String> = release
                    .skip_if_present
                    .iter()
                    .map(|crd| format!("kubectl get crd {crd} >/dev/null 2>&1"))
                    .collect();
                push(&mut out, format!("if ! {}; then\n", checks.join(" && ")));
                "  "
            };
            match &release.source {
                Source::Urls(urls) => {
                    for url in urls {
                        push(
                            &mut out,
                            format!("{indent}kubectl apply --server-side -f {url}\n"),
                        );
                    }
                }
                Source::Manifests(manifests) => {
                    push(
                        &mut out,
                        format!(
                            "{indent}kubectl create namespace {ns} --dry-run=client -o yaml | kubectl apply -f -\n\
                         {indent}kubectl -n {ns} apply --server-side -f - <<'ZEABUR_MANIFESTS'\n{}ZEABUR_MANIFESTS\n",
                            ensure_newline(manifests),
                            ns = release.namespace,
                        ),
                    );
                }
                Source::Oci { url, version, .. } => {
                    self.helm_chart(&mut out, indent, release, url, None, version);
                }
                Source::Repo {
                    repo,
                    chart,
                    version,
                } => {
                    self.helm_chart(&mut out, indent, release, chart, Some(repo), version);
                }
            }
            if !release.skip_if_present.is_empty() {
                out.push_str("fi\n");
            }
        }
        out
    }

    /// `helm upgrade --install` for one chart release, after its values files.
    fn helm_chart(
        &self,
        out: &mut String,
        indent: &str,
        release: &Release<'_>,
        chart: &str,
        repo: Option<&str>,
        version: &str,
    ) {
        let index = self.releases.iter().position(|r| std::ptr::eq(r, release));
        let values = index
            .and_then(|i| self.merged.get(i))
            .filter(|v| !v.is_empty());
        let mut files = Vec::new();
        if let Some(values) = values {
            let file = format!("{}-values.yaml", release.name);
            push(
                out,
                format!(
                    "{indent}cat > {file} <<'ZEABUR_VALUES'\n{}ZEABUR_VALUES\n",
                    ensure_newline(values)
                ),
            );
            files.push(file);
        }
        let mut args = vec![format!(
            "{indent}helm upgrade --install {} {chart}",
            release.helm_name
        )];
        if let Some(repo) = repo {
            args.push(format!("--repo {repo}"));
        }
        args.push(format!("--version {version}"));
        args.push(format!(
            "--namespace {} --create-namespace",
            release.namespace
        ));
        args.extend(files.iter().map(|file| format!("--values {file}")));
        out.push_str(&args.join(&format!(" \\\n{indent}  ")));
        out.push('\n');
    }

    /// A comment on the values `release` needs a person to set before install; empty when none.
    fn settings_comment(release: &Release<'_>) -> String {
        let problems = Self::to_set(release);
        if problems.is_empty() {
            return String::new();
        }
        let mut out =
            "# Set these values before install (Helm replaces a list as a whole):\n".to_owned();
        for problem in problems {
            push(&mut out, format!("#   {problem}\n"));
        }
        out
    }

    /// For each k3s packaged component this one replaces, a comment on disabling it first and
    /// what that removes, at the head of every form; empty for any other component.
    fn k3s_packaged(&self) -> String {
        let detection = &self.file.detection;
        let mut out = String::new();
        for addon in detection.addons_on(Distribution::K3s) {
            push(
                &mut out,
                format!(
                    "# On K3s, first turn off the packaged {addon}: add it to `disable` in\n# /etc/rancher/k3s/config.yaml on every server, then restart k3s.\n"
                ),
            );
        }
        for addon in detection.addons_on(Distribution::Rke2) {
            if addon == "rke2-traefik" {
                out.push_str("# On RKE2, set `ingress-controller: none` in /etc/rancher/rke2/config.yaml on\n# every server, then restart rke2-server.\n");
            } else {
                push(
                    &mut out,
                    format!(
                        "# On RKE2, add {addon} to `disable` in /etc/rancher/rke2/config.yaml on\n# every server, then restart rke2-server.\n"
                    ),
                );
            }
        }
        let names: Vec<&str> = detection.addons.iter().map(|a| a.name.as_str()).collect();
        if names
            .iter()
            .any(|n| ["traefik", "rke2-traefik"].contains(n))
        {
            out.push_str("# That deletes the Traefik CRDs and any IngressRoute or Middleware objects;\n# Ingress traffic stops until this one runs.\n");
        } else if names
            .iter()
            .any(|n| ["metrics-server", "rke2-metrics-server"].contains(n))
        {
            out.push_str("# The metrics API is unavailable until this one runs.\n");
        } else if !out.is_empty() {
            out.push_str("# Its workloads stop until this one runs.\n");
        }
        if !out.is_empty() {
            out.push_str("# https://docs.k3s.io/installation/packaged-components\n");
            out.push_str("# https://docs.rke2.io/advanced\n");
        }
        out
    }

    /// Secret objects for inputs stored in Secrets, for the YAML forms.
    /// The namespaces of its releases with the Pod Security level they need when it is not
    /// `restricted`; in release order.
    fn exempt_namespaces(&self) -> Vec<(&str, &'static str)> {
        let level = match Level::of(self.file.security.pod_security) {
            Some(level @ (Level::Privileged | Level::Baseline)) => level.as_str(),
            Some(Level::Restricted) | None => return Vec::new(),
        };
        let mut namespaces: Vec<(&str, &'static str)> = Vec::new();
        for release in &self.releases {
            if !namespaces.iter().any(|(ns, _)| *ns == release.namespace) {
                namespaces.push((release.namespace, level));
            }
        }
        namespaces
    }

    /// What each key of `secret` holds, as comments.
    fn secret_comments((_, inputs): &SecretInputs<'_>) -> String {
        inputs
            .iter()
            .map(|(input, key)| format!("# {key}: {}\n", input.description.trim()))
            .collect::<Vec<_>>()
            .concat()
    }

    /// The command that makes `secret`. kubectl refuses it when the Secret exists.
    fn create_secret(((ns, name), inputs): &SecretInputs<'_>) -> String {
        let literals: String = inputs
            .iter()
            .map(|(input, key)| {
                let value = random(input)
                    .map_or_else(|| format!("'<{key}>'"), |random| format!("\"$({random})\""));
                format!(" --from-literal={key}={value}")
            })
            .collect::<Vec<_>>()
            .concat();
        format!("kubectl -n {ns} create secret generic {name}{literals}\n")
    }

    /// The commands that make the component's Secrets, as comments for the YAML forms. A Secret
    /// in the file would replace the values of the one on the cluster at each apply.
    fn secret_commands(&self) -> String {
        let secrets = self.secrets();
        let mut out = String::new();
        if secrets.is_empty() {
            return out;
        }
        out.push_str(
            "# Run these commands once, before you apply this file the first time. kubectl refuses to\n\
             # create a Secret that exists, and its values stay.\n",
        );
        let mut namespaces: Vec<&str> = Vec::new();
        for secret in &secrets {
            let ((ns, _), _) = secret;
            if !namespaces.contains(ns) && !is_system_namespace(ns) {
                namespaces.push(ns);
                push(&mut out, format!("#   kubectl create namespace {ns}\n"));
            }
            out.push_str(&Self::secret_comments(secret));
            push(&mut out, format!("#   {}", Self::create_secret(secret)));
        }
        out
    }

    /// Manifest releases, for the YAML forms: listed as they would be applied.
    fn manifest_release(release: &Release<'_>) -> Option<String> {
        match &release.source {
            Source::Urls(urls) => Some(format!(
                "# {}: apply with `kubectl apply --server-side -f`, or vendor into your repository:\n{}",
                release.name,
                urls.iter().fold(String::new(), |mut list, url| {
                    list.push_str("#   ");
                    list.push_str(url);
                    list.push('\n');
                    list
                })
            )),
            Source::Manifests(manifests) => Some(format!(
                "# {} (namespace {})\n{}---\n",
                release.name,
                release.namespace,
                ensure_newline(manifests)
            )),
            Source::Oci { .. } | Source::Repo { .. } => None,
        }
    }

    /// K3s/RKE2 `HelmChart` objects.
    fn k3s(&self) -> String {
        let mut out = self.k3s_packaged();
        push(
            &mut out,
            "# Apply with kubectl, or save in /var/lib/rancher/k3s/server/manifests/\n# (K3s) or /var/lib/rancher/rke2/server/manifests/ (RKE2).\n",
        );
        self.append_releases(&mut out, InstallFormat::K3s);
        trim_separator(out)
    }

    /// The commands for the Secrets, then each release: a manifest release as listed, a chart as
    /// its objects.
    fn append_releases(&self, out: &mut String, format: InstallFormat) {
        out.push_str(&self.secret_commands());
        out.push_str(if format == InstallFormat::Flux {
            &self.flux_namespaces
        } else {
            &self.namespaces
        });
        let mut after = None;
        for ((release, merged), chart) in self.releases.iter().zip(&self.merged).zip(&self.charts) {
            if let Some(text) = Self::manifest_release(release) {
                out.push_str(&text);
                continue;
            }
            out.push_str(&Self::settings_comment(release));
            for object in Self::release_objects(format, release, merged, chart.as_deref(), after) {
                out.push_str(&object);
                out.push_str("---\n");
            }
            after = Some(release.helm_name);
        }
    }

    /// A chart release's objects in one form; empty for manifests and for Helm.
    fn release_objects(
        format: InstallFormat,
        release: &Release<'_>,
        merged: &str,
        chart: Option<&str>,
        after: Option<&str>,
    ) -> Vec<String> {
        match format {
            InstallFormat::Helm => Vec::new(),
            InstallFormat::K3s => chart.map(str::to_owned).into_iter().collect(),
            InstallFormat::Flux => Self::flux_objects(release, merged, after),
            InstallFormat::ArgoCd => Self::argo_cd_objects(release, merged),
        }
    }

    /// The text of one form.
    fn text(&self, format: InstallFormat) -> String {
        match format {
            InstallFormat::Helm => self.helm(),
            InstallFormat::K3s => self.k3s(),
            InstallFormat::Flux => self.flux(),
            InstallFormat::ArgoCd => self.argo_cd(),
        }
    }

    /// Flux sources and `HelmRelease`s.
    fn flux(&self) -> String {
        let mut out = self.k3s_packaged();
        push(&mut out, "# Commit to the repository Flux reconciles.\n");
        self.append_releases(&mut out, InstallFormat::Flux);
        trim_separator(out)
    }

    /// A chart release's Flux source and `HelmRelease` in `flux-system`, after the chart release
    /// `after` of the same component.
    fn flux_objects(release: &Release<'_>, merged: &str, after: Option<&str>) -> Vec<String> {
        let name = release.helm_name;
        let (source, chart_ref) = match release.source {
            Source::Oci {
                url,
                version,
                digest,
            } => (
                format!(
                    "apiVersion: source.toolkit.fluxcd.io/v1\nkind: OCIRepository\nmetadata:\n  name: {name}\n  namespace: flux-system\nspec:\n  interval: 1h\n  url: {url}\n  ref:\n    tag: {version}\n    digest: {digest}\n  layerSelector:\n    mediaType: application/vnd.cncf.helm.chart.content.v1.tar+gzip\n    operation: copy\n"
                ),
                format!("  chartRef:\n    kind: OCIRepository\n    name: {name}\n"),
            ),
            Source::Repo {
                repo,
                chart,
                version,
            } => (
                format!(
                    "apiVersion: source.toolkit.fluxcd.io/v1\nkind: HelmRepository\nmetadata:\n  name: {name}\n  namespace: flux-system\nspec:\n  interval: 1h\n  url: {repo}\n"
                ),
                format!(
                    "  chart:\n    spec:\n      chart: {chart}\n      version: {version}\n      sourceRef:\n        kind: HelmRepository\n        name: {name}\n"
                ),
            ),
            Source::Urls(_) | Source::Manifests(_) => return Vec::new(),
        };
        let mut helm_release = format!(
            "apiVersion: helm.toolkit.fluxcd.io/v2\nkind: HelmRelease\nmetadata:\n  name: {name}\n  namespace: flux-system\nspec:\n  interval: 1h\n  releaseName: {name}\n  targetNamespace: {}\n  install:\n    createNamespace: true\n{chart_ref}",
            release.namespace
        );
        if let Some(after) = after {
            push(
                &mut helm_release,
                format!("  dependsOn:\n    - name: {after}\n"),
            );
        }
        if !merged.is_empty() {
            helm_release.push_str("  values:\n");
            helm_release.push_str(&indent_block(merged, 4));
        }
        vec![source, helm_release]
    }

    /// Argo CD `Application`s, and a repository Secret per OCI registry path.
    fn argo_cd(&self) -> String {
        let mut out = self.k3s_packaged();
        push(
            &mut out,
            "# Apply in the namespace Argo CD runs in (argocd).\n",
        );
        self.append_releases(&mut out, InstallFormat::ArgoCd);
        trim_separator(out)
    }

    /// A chart release's Argo CD `Application` in `argocd`, after the repository Secret an OCI
    /// chart needs.
    fn argo_cd_objects(release: &Release<'_>, merged: &str) -> Vec<String> {
        let name = release.helm_name;
        let mut objects = Vec::new();
        let (repo_url, chart, version) = match release.source {
            Source::Oci { url, version, .. } => {
                let path = url.trim_start_matches("oci://");
                let (registry_path, chart) = path.rsplit_once('/').unwrap_or((path, path));
                objects.push(format!(
                    "# Argo CD reads OCI Helm charts through a repository with enableOCI.\napiVersion: v1\nkind: Secret\nmetadata:\n  name: {name}-oci\n  namespace: argocd\n  labels:\n    argocd.argoproj.io/secret-type: repository\nstringData:\n  type: helm\n  name: {name}-oci\n  url: {registry_path}\n  enableOCI: \"true\"\n"
                ));
                (registry_path.to_owned(), chart.to_owned(), version)
            }
            Source::Repo {
                repo,
                chart,
                version,
            } => (repo.to_owned(), chart.to_owned(), version),
            Source::Urls(_) | Source::Manifests(_) => return Vec::new(),
        };
        let mut application = format!(
            "apiVersion: argoproj.io/v1alpha1\nkind: Application\nmetadata:\n  name: {name}\n  namespace: argocd\nspec:\n  project: default\n  source:\n    repoURL: {repo_url}\n    chart: {chart}\n    targetRevision: {version}\n    helm:\n      releaseName: {name}\n"
        );
        if !merged.is_empty() {
            application.push_str("      valuesObject:\n");
            application.push_str(&indent_block(merged, 8));
        }
        push(
            &mut application,
            format!(
                "  destination:\n    server: https://kubernetes.default.svc\n    namespace: {}\n  syncPolicy:\n    syncOptions:\n      - CreateNamespace=true\n      - ServerSideApply=true\n",
                release.namespace
            ),
        );
        objects.push(application);
        objects
    }
}

/// `object` as a YAML document, with its `apiVersion` and `kind`.
fn yaml<K: Resource + Serialize>(object: &K) -> Result<String, String> {
    serde_saphyr::to_string(&engine::steps::dynamic(object)?).map_err(|e| e.to_string())
}

fn push(out: &mut String, text: impl AsRef<str>) {
    out.push_str(text.as_ref());
}

fn ensure_newline(text: &str) -> String {
    if text.ends_with('\n') {
        text.to_owned()
    } else {
        format!("{text}\n")
    }
}

fn indent_block(text: &str, depth: usize) -> String {
    let pad = " ".repeat(depth);
    text.lines()
        .map(|line| {
            if line.is_empty() {
                "\n".to_owned()
            } else {
                format!("{pad}{line}\n")
            }
        })
        .collect()
}

fn trim_separator(mut out: String) -> String {
    if out.ends_with("---\n") {
        out.truncate(out.len() - 4);
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::api::Snapshot;

    fn snapshot() -> Snapshot {
        crate::api::fixture().unwrap()
    }

    /// Each component of the fixture: its id and its declaration.
    fn files() -> Vec<(String, Component)> {
        snapshot()
            .components
            .into_values()
            .map(|c| (c.id, c.declaration))
            .collect()
    }

    fn file(id: &str) -> Component {
        snapshot().components.remove(id).unwrap().declaration
    }

    fn guide(component: &str) -> Result<InstallGuide, InstallError> {
        super::guide(&snapshot().components[component])
    }

    /// The values written for a chart read back the same, whatever the strings look like.
    #[test]
    fn written_values_read_back_the_same() {
        let strings = [
            "yes",
            "on",
            "no",
            "off",
            "0123",
            "1e3",
            "1:20",
            ":",
            "#",
            "a #b",
            "a: b",
            "true",
            "null",
            "~",
            "",
            "- x",
            "2024-01-01",
            " lead",
            "trail ",
            "multi\nline\n",
            "\"q\"",
            "'q'",
        ];
        let values = json!({
            "list": strings,
            "map": strings.iter().map(|s| ((*s).to_owned(), json!(s))).collect::<Map<_, _>>(),
            "number": 123, "float": 1.5, "flag": true, "none": null,
        });
        let yaml = serde_saphyr::to_string(&values).unwrap();
        let back: Value = serde_saphyr::from_str(&yaml).unwrap();
        assert_eq!(back, values, "{yaml}");
    }

    #[test]
    fn every_component_renders_in_every_form_as_valid_yaml() {
        for (component, _) in &files() {
            let guide = guide(component).unwrap_or_else(|e| panic!("{component}: {e}"));
            for text in &guide.formats {
                assert!(
                    !text.text.trim().is_empty(),
                    "{component} {:?}",
                    text.format
                );
                if text.format != InstallFormat::Helm {
                    for document in text.text.split("\n---\n") {
                        let parsed: Result<Value, _> = serde_saphyr::from_str(document);
                        assert!(
                            parsed.is_ok(),
                            "{component} {:?} does not parse: {:?}\n{document}",
                            text.format,
                            parsed.err()
                        );
                    }
                }
            }
        }
    }

    /// A value that the release's whole `settings` refuses, here a `not`, is a problem to set.
    #[test]
    fn values_that_the_settings_refuse_are_a_problem() {
        let file = file("seaweedfs-operator");
        let mut release = file.releases[0].clone();
        let component::Release::Helm(helm) = &mut release else {
            unreachable!()
        };
        let Value::Object(chosen) =
            json!({"watchNamespaces": ["apps"], "rbac": {"clusterWide": true}})
        else {
            unreachable!()
        };
        zeabur_catalog_format::values::merge(&mut helm.values, chosen);
        let release = Release::new(&release).unwrap();
        assert_ne!(Rendered::to_set(&release), Vec::<String>::new());
    }

    /// The `HelmChart` and Namespace objects of the k3s form are the ones Zeabur's installer
    /// writes, without the annotations of the catalog release it installs from.
    #[test]
    fn a_generated_value_is_a_placeholder_and_a_setting_in_every_form() {
        let guide = guide("zeabur-builder").unwrap();
        let note = "zot: service.clusterIP: a free address of the cluster's Service CIDR, which \
                    Zeabur picks on install";
        assert!(
            guide.settings.iter().any(|s| s == note),
            "{:?}",
            guide.settings
        );
        for form in &guide.formats {
            assert!(
                form.text
                    .contains("clusterIP: <a free address of the cluster's Service CIDR>"),
                "{:?}",
                form.format
            );
            assert!(
                form.text.contains("#   service.clusterIP: a free address"),
                "{:?}",
                form.format
            );
        }
    }

    #[test]
    fn the_k3s_form_holds_the_objects_the_installer_writes() {
        let key = |o: &Value| format!("{}/{}", o["kind"], o["metadata"]["name"]);
        for component in snapshot().components.into_values() {
            // A guide holds a placeholder where Zeabur makes a value; the test below checks it.
            let generates = component
                .declaration
                .releases
                .iter()
                .filter_map(component::Release::helm)
                .any(|r| !r.generated.is_empty());
            if !component.declaration.secrets.is_empty() || generates {
                continue;
            }
            let id = component.id.clone();
            // The files of manifest releases hold neither kind.
            let manifests: engine::steps::Manifests = engine::steps::downloads(&component)
                .unwrap()
                .into_iter()
                .map(|d| (d.url, "".into()))
                .collect();
            let mut written: Vec<Value> = engine::steps::steps_of(
                &component,
                "",
                &manifests,
                &engine::inputs::Resolved::default(),
                &zeabur_catalog_format::Contributions::default(),
                &zeabur::namespace_labels(),
                &[],
            )
            .unwrap()
            .into_iter()
            .flat_map(|step| step.objects)
            .map(|desired| {
                let mut object = desired.object;
                object.metadata.annotations = None;
                serde_json::to_value(object).unwrap()
            })
            .filter(|o| o["kind"] == "HelmChart" || o["kind"] == "Namespace")
            .collect();
            let k3s = guide(&id)
                .unwrap()
                .formats
                .into_iter()
                .find(|f| f.format == InstallFormat::K3s)
                .unwrap()
                .text;
            let mut exported: Vec<Value> = serde_saphyr::from_multiple::<Value>(&k3s)
                .unwrap()
                .into_iter()
                .filter(|o| o["kind"] == "HelmChart" || o["kind"] == "Namespace")
                .collect();
            written.sort_by_key(key);
            exported.sort_by_key(key);
            assert_eq!(exported, written, "{id}");
        }
    }

    #[test]
    fn a_privileged_component_gets_a_privileged_namespace() {
        let mut file = file("cloudnative-pg");
        file.security.pod_security = zeabur_catalog_format::common::PodSecurity::Privileged;
        let rendered = Rendered::new("x", &file).unwrap();
        let k3s = rendered.k3s();
        let namespace = k3s.find("kind: Namespace").unwrap();
        assert!(namespace < k3s.find("kind: HelmChart").unwrap());
        for (id, _) in &files() {
            let guide = guide(id).unwrap();
            if guide.security.pod_security != "privileged" {
                continue;
            }
            for text in &guide.formats {
                let level = if text.format == InstallFormat::Helm {
                    "pod-security.kubernetes.io/enforce=privileged"
                } else {
                    "pod-security.kubernetes.io/enforce: privileged"
                };
                assert!(text.text.contains(level), "{id} {:?}", text.format);
            }
        }
    }

    #[test]
    fn a_baseline_component_gets_a_baseline_namespace_in_every_form() {
        let guide = guide("k8up").unwrap();
        assert_eq!(guide.security.pod_security, "baseline");
        for text in &guide.formats {
            let label = if text.format == InstallFormat::Helm {
                "pod-security.kubernetes.io/enforce=baseline"
            } else {
                "pod-security.kubernetes.io/enforce: baseline"
            };
            assert!(text.text.contains(label), "{:?}", text.format);
        }
    }

    /// The Flux form's objects of `component`, parsed.
    fn flux_documents(component: &str) -> Vec<Value> {
        let text = guide(component)
            .unwrap()
            .formats
            .into_iter()
            .find(|t| t.format == InstallFormat::Flux)
            .unwrap()
            .text;
        serde_saphyr::from_multiple::<Value>(&text)
            .unwrap()
            .into_iter()
            .filter(|document| document.get("kind").is_some())
            .collect()
    }

    #[test]
    fn a_flux_helm_release_waits_for_the_chart_release_before_it() {
        let releases: Vec<(String, Option<Value>)> = flux_documents("cloudnative-pg")
            .into_iter()
            .filter(|d| d["kind"] == "HelmRelease")
            .map(|d| {
                (
                    d["metadata"]["name"].as_str().unwrap().to_owned(),
                    d["spec"].get("dependsOn").cloned(),
                )
            })
            .collect();
        assert_eq!(
            releases,
            [
                ("cnpg".to_owned(), None),
                (
                    "plugin-barman-cloud".to_owned(),
                    Some(json!([{"name": "cnpg"}]))
                ),
            ]
        );
    }

    /// Given a component with Secrets, when its export is applied again in any form, then nothing
    /// in it writes those Secrets: the YAML forms hold no such object, and every form makes each
    /// with `kubectl create`, which leaves one that exists.
    #[test]
    fn an_export_never_writes_a_secret_that_exists() {
        let mut checked = 0;
        for (id, file) in files().into_iter().filter(|(_, f)| !f.secrets.is_empty()) {
            for form in guide(&id).unwrap().formats {
                for name in file.secrets.iter().map(|s| &s.secret_ref.name) {
                    let command = format!("create secret generic {name} ");
                    let line = form.text.lines().find(|l| l.contains(&command));
                    assert!(
                        line.is_some_and(|l| !l.contains("apply") && !l.ends_with('\\')),
                        "{id} {:?} {name}",
                        form.format
                    );
                    checked += 1;
                    if form.format == InstallFormat::Helm {
                        continue;
                    }
                    let documents = serde_saphyr::from_multiple::<Value>(&form.text).unwrap();
                    assert!(
                        (documents.iter())
                            .all(|d| d["kind"] != "Secret" || d["metadata"]["name"] != **name),
                        "{id} {:?} {name}",
                        form.format
                    );
                }
            }
        }
        assert!(checked > 0, "no component has a Secret");
    }

    #[test]
    fn flux_keeps_the_namespaces_when_it_prunes() {
        let kept: Vec<(String, bool)> = flux_documents("crowdsec")
            .into_iter()
            .filter(|d| d["kind"] == "Namespace")
            .map(|d| {
                (
                    d["kind"].as_str().unwrap().to_owned(),
                    d["metadata"]["annotations"][FLUX_PRUNE] == "disabled",
                )
            })
            .collect();
        assert!(kept.iter().any(|(kind, _)| kind == "Namespace"));
        assert!(kept.iter().all(|(_, pruned_never)| *pruned_never));
    }

    #[test]
    fn a_flux_oci_source_pins_the_catalogs_chart_digest() {
        let source = flux_documents("crowdsec")
            .into_iter()
            .find(|d| d["kind"] == "OCIRepository")
            .unwrap();
        let crowdsec = file("crowdsec");
        let chart = crowdsec
            .releases
            .iter()
            .find_map(component::Release::helm)
            .unwrap();
        assert_eq!(
            source["spec"]["ref"]["digest"].as_str(),
            Some(chart.chart_digest.as_str())
        );
    }

    #[test]
    fn an_install_is_found_in_every_form_by_its_chart_label() {
        // Argo CD leaves no Helm release Secret, and a release named otherwise than its chart
        // (`cnpg`) hides the Secret k3s or Flux leaves: the chart label is what every form leaves.
        let components = crate::catalogue(&snapshot());
        for (id, file) in files() {
            let Some(charts) = file
                .releases
                .iter()
                .map(component::Release::helm)
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let mut facts = zeabur_catalog_engine::facts::ClusterFacts::default();
            for release in charts {
                let chart = release.chart.rsplit('/').next().unwrap_or(&release.chart);
                let version = &release.version;
                facts.workload_labels.push((
                    "Deployment".to_owned(),
                    std::collections::BTreeMap::from([(
                        "helm.sh/chart".to_owned(),
                        format!("{chart}-{version}"),
                    )]),
                ));
            }
            let found = crate::detect(&snapshot(), &components, &facts);
            assert!(
                found
                    .iter()
                    .any(|c| c.installations.iter().any(|i| i.component == id)),
                "{id}"
            );
        }
    }

    #[test]
    fn components_k3s_also_packages_say_to_disable_its_copy_first() {
        for (component, _) in &files() {
            let guide = guide(component).unwrap();
            let expected: &[&str] = match component.as_str() {
                "traefik" => &["traefik"],
                "metrics-server" => &["metrics-server"],
                _ => &[],
            };
            assert_eq!(guide.replaces_k3s_packaged, expected, "{component}");
            for text in &guide.formats {
                assert_eq!(
                    text.text
                        .starts_with("# On K3s, first turn off the packaged "),
                    !expected.is_empty(),
                    "{component} {:?}",
                    text.format
                );
            }
        }
    }

    /// Representative cases: an OCI chart (cert-manager), an HTTP repository with settings that
    /// need a value and Secret keys (velero), generated Secret keys (crowdsec), a manifest
    /// release before a chart (traefik), and the k3s packaged notes (traefik, metrics-server).
    const GOLDEN: [&str; 6] = [
        "cert-manager",
        "velero",
        "crowdsec",
        "traefik",
        "metrics-server",
        "victoria-logs",
    ];

    #[test]
    fn install_texts_match_their_golden_files() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
        let update = std::env::var_os("ZEABUR_UPDATE_GOLDEN").is_some();
        let mut stale = Vec::new();
        for component in GOLDEN {
            for text in guide(component).unwrap().formats {
                let format = match text.format {
                    InstallFormat::Helm => "helm.sh",
                    InstallFormat::K3s => "k3s.yaml",
                    InstallFormat::Flux => "flux.yaml",
                    InstallFormat::ArgoCd => "argocd.yaml",
                };
                let path = dir.join(format!("{component}-{format}"));
                if update {
                    std::fs::create_dir_all(&dir).unwrap();
                    std::fs::write(&path, &text.text).unwrap();
                } else if std::fs::read_to_string(&path).ok().as_deref() != Some(&text.text) {
                    stale.push(path.display().to_string());
                }
            }
        }
        assert!(
            stale.is_empty(),
            "stale golden files (regenerate with ZEABUR_UPDATE_GOLDEN=1): {stale:?}"
        );
    }
}
