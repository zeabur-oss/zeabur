# zeabur-catalog

Reads Zeabur Catalog and tells, for each capability (ingress, certificates,
backups, …), whether the cluster already has it; for a missing one it lists what could be
installed, and writes the install as a `helm` command, a Flux `HelmRelease`, an Argo CD
`Application` or a K3s/RKE2 `HelmChart` (`tests/golden/` holds each form for a few components), with
the objects of each form that a plan can create. It
also says how long the cluster's Kubernetes version is supported and whether it should be upgraded
(`versions`).

## Hides

The catalogue format and the detection rules. It renders texts and objects; it writes nothing to the cluster.

## Place in the workspace

Level 3: may depend on `zeabur-core`, `zeabur-model` and `zeabur-kube` (for the facts it reads).

## Design

- **The catalogue comes only from the API.** zeabur-api reads `catalog.json` of
  [Zeabur Catalog's API](https://github.com/zeabur-oss/catalog/blob/main/docs/reference/releases.mdx)
  (Apache-2.0) and the `components/<id>.json` and `templates/<id>.json` whose `sourceDigest`
  changed, into one `api::Snapshot`, and caches it in the cluster. Components and their detection
  (`catalogue`), install guides (`install::guide`), templates (`Catalog::new`) and measurements
  all come from that snapshot. The binary carries no catalog data; a CI rule
  (`scripts/ci/patterns.sh`) fails if it comes back. `Catalog::new` drops a template that does not
  read or requires a component the snapshot does not have.
- **Tests read a fixture.** `ZEABUR_CATALOG_API` is the API of the Zeabur Catalog release in
  `flake.lock` (until catalog v0.7.0 is tagged, the catalog's flake builds it from the pinned commit), and `ZEABUR_CATALOG_BUNDLE` its bundle, whose `crosscheck.json` is the
  catalogue's own render of each template. `api::fixture` reads the API; the `fixture` feature
  gives it to the tests of other crates.
  A test checks that Cargo.lock pins `zeabur-catalog-format` to the fixture's commit.
- **Templates are rendered here.** `Catalog::render` fills its `manifests.yaml` for a namespace, a domain, the cluster's
  issuer and the inputs, as the catalogue's own Go renderer (`tools/internal/templates/render.go`)
  does: the same checks. A manifest allows field substitution only, and any other action is
  refused. A test renders every template with the values the catalogue recorded in
  `crosscheck.json` and compares the objects. The
  generated inputs are not given to the renderer: the browser generates them and creates their
  Secrets. A template needs a domain and an issuer when a service lists `domains`.
- **Idle use is measured.** `idle` reads the `measurements` of a template's or a component's
  file, which Zeabur Catalog's nightly run records, and takes its newest passed single-node kind
  amd64 run. A template without a passed run has no measurement, and the interface then says
  nothing about room.
- **The description is the catalogue's own words.** It is English and written for operators
  (licence, sizing, packaging); the interface shows it as the install sheet's notes, and on each
  card a one-sentence summary per locale (`web/src/i18n/component-summaries.ts`), keyed by a hash
  of the description so that a changed description fails the web tests until the summary is
  checked.
- **Exists or missing.** A capability *exists* when any of its components' detection rules
  matches something in the cluster; otherwise it is missing and its components are what could be
  installed. Zeabur OSS does not judge an existing installation against the catalogue's settings.
- **Recommended or optional.** A missing capability carries the catalogue's own default for a
  cluster of this shape: `recommended` (installed by default), `optional` (heavier or for
  specific needs) or `unsupported` (no component supports the distribution). The profile is
  `single-node` for one node, `multi-node` otherwise; the distribution comes from kube-apiserver's
  version string.
- **Evidence, not a verdict.** Every match is reported as a line of evidence (a CRD, an
  IngressClass controller, a K3s add-on, …), so a person can see why Zeabur OSS thinks something is
  installed.
- **Secrets stay closed.** Helm charts are recognised by release name or by the `helm.sh/chart`
  label on workloads; release Secrets are listed by metadata only, never decoded.
- **Only for people who can see the whole cluster.** Detection runs with the person's rights,
  and a probe they may not run would find nothing, making an installed component look missing.
  So when any probe is refused, the API does not answer with capabilities at all (`403`), and the
  interface does not offer component management to that person.
