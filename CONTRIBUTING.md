# Contributing

## Developer Certificate of Origin

This project uses the [Developer Certificate of Origin 1.1](DCO), not a CLA. Sign off every
commit to certify that you wrote it or otherwise have the right to submit it under the project
licence:

```sh
git commit -s
```

CI rejects pull requests whose commits lack a `Signed-off-by` line matching the author. Commit
messages follow [Conventional Commits](https://www.conventionalcommits.org/).

## Before you open a pull request

Run what CI runs (the jobs in `.github/workflows/ci.yml` that need no cluster), inside `nix develop`:

```sh
cargo fmt --all --check && nixfmt --check flake.nix && shellcheck scripts/*.sh scripts/ci/*.sh && arbitre
bun install --frozen-lockfile && bun fmt --check scripts/*.ts && bun check scripts/ && bun test scripts/
cargo lint                                   # clippy, all targets and features, -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --document-private-items --locked
cargo nextest run --workspace --all-features --locked
cargo deny --locked check
node_modules/.bin/zeabur-oss-unsafe-report zeabur zeaburctl
node_modules/.bin/zeabur-oss-levels          # crate levels, modules, pure and isolated crates
./scripts/check-chart.sh                     # the Helm chart: lint, renderings, refused values
./scripts/build-without-ui.sh                # the API-only build, without bun
(cd web && bun ci && bun run fmt:check)
./scripts/build-ui.sh   # build-ui.sh type-checks too (tsc -b)
(cd web && bun run lint && bun run fallow dead-code --baseline fallow-baseline.json && bun run fallow audit --base main && bun run test && bun run check:deprecated)
(cd scripts/shots && bun run typecheck)
./scripts/ui-budget.sh
ZEABUR_UI_DIST="$PWD/web/dist" cargo build --release --locked -p zeabur -p zeaburctl
```

The desktop app (`desktop/`) is a Cargo workspace of its own with the same rules
([crates](docs/internal/crates.md#apps-outside-the-workspace)): `nix develop .#desktop -c scripts/ci/desktop.sh`
checks it and `nix develop .#desktop -c scripts/build-desktop.sh` builds the app.

`bun run fallow` runs [fallow](https://github.com/fallow-rs/fallow) at the version pinned in
`web/package.json`. `fallow dead-code` finds unused files, exports and dependencies in `web/` and
imports that cross the layers in `web/.fallowrc.json`; `fallow-baseline.json` lists the findings
that predate it. `fallow audit` fails on new findings in the files a change touches, complexity and
duplication included. `bun run test` runs the interface's unit tests with `bun test`.

The term chosen for each concept and how each interface element reads are in
[docs/internal/wording.md](docs/internal/wording.md).

Zeabur reads Zeabur Catalog only from its API at run time; the binaries carry no catalog data,
and `scripts/ci/patterns.sh` fails if an embedded copy comes back. Three flake inputs bring in
one Zeabur Catalog release, the tag of `zeabur-catalog-format` in `Cargo.toml`: its source
(`catalog`, for the conformance tests and the chart corpus), its API (`catalog-api`, the catalog
the tests read) and its bundle (`catalog-bundle`, for `crosscheck.json`). To move the pin, change
the tag in all three in `flake.nix` and run `nix flake lock`; to try an unpushed catalog, add
`--override-input catalog git+file://$PWD/../catalog` to `nix develop`. Moving it goes in a pull
request of its own, with no change in behaviour: `flake.nix`, `flake.lock`, the format crate's
tag, the `fixtures/charts` corpus (`scripts/render-chart-corpus.sh`) and the files
generated from the catalog (`ZEABUR_UPDATE_GOLDEN=1 cargo nextest run`, then `cargo xtask openapi`). The files vendored for
the interface's styles are checked in
[zeabur-oss/design-system](https://github.com/zeabur-oss/design-system), which publishes
`@zeabur-oss/design-system` to npm; Renovate moves its version.

Each CI job in `.github/workflows/ci.yml` runs `nix develop -c scripts/ci/<job>.sh` (`.#desktop` for
`desktop`); the workflow only checks out, installs Nix and restores caches. So a job runs the same
on any Linux machine with Nix, and Docker for the cluster jobs: `nix develop -c scripts/ci/lint.sh`.
A pull request runs `lint` (format, clippy, docs, cargo-deny, unsafe-report, levels and chart in a
row), `test`, `ui`, `demo` and `desktop`. The merge queue, the nightly run and a manual run add
`no-ui`, `cluster`, `cluster-ui` (the browser tests in local mode, on a cluster) and `e2e`. The Nightly workflow (`.github/workflows/nightly.yml`) calls CI on a schedule or by hand and adds `canary` (project history
with VictoriaLogs, VictoriaMetrics and Prometheus) and `e2e-full` (the browser specs that need Zeabur Builder and the database
operators). A nightly-only job (`canary`, `e2e-full`) that fails opens or updates the issue
"Nightly <job> failing" and closes it when the job passes again.
The dev shell installs a git pre-commit hook (`scripts/hooks/pre-commit`) that runs `scripts/ci/lint.sh fmt`.
`scripts/ci-local.sh [job…]` runs several (all by default), each in its own copy of the checkout,
and prints one result line per job; use a disposable machine or VM for the cluster jobs.

A comment says only what the code cannot: a constraint that is not visible, a quirk and its
cause, a workaround, or the specification section, RFC or issue behind behaviour that must not
change (rustdoc cites it as the crates do). Usually one line; no design rationale, history,
measurements or restatements of the code. Decisions and their reasons go in `docs/internal/`.
Cite only what you have read; a source you have not read is not cited at all, and if it matters
it goes in `docs/internal/` or an issue. Every claim that Zeabur OSS does something better or safer
is backed by a test, not only by documentation. Comments and rustdoc are written in English. The docs and interface strings come in en, zh-TW and zh-CN: write
first in any of them, and change all three in the same pull request.

## Releases

`.github/workflows/release.yml` releases Zeabur OSS. Zeabur OSS's own steps are the `scripts/release-*.sh`
scripts; the steps every zeabur-oss release shares call `zeabur-oss-release` from
[zeabur-oss/.github](https://github.com/zeabur-oss/.github) directly.
[docs/internal/releasing.md](docs/internal/releasing.md) has the steps.

A pull request that changes what users of Zeabur OSS, `zeaburctl` or the chart see adds a
change file. `nix develop -c knope document-change` asks for its level and summary and writes it
to `.changeset/`; add paragraphs under the summary when it needs them:

```md
---
default: patch
---

# The usage chart shows when a replica restarted
```

Choose the level by the effect on users: `major` when they have to change something, `minor` for
something new, `patch` for a fix (before 1.0, a `major` change makes the next minor
version, such as 0.2.0 after 0.1.2, and a `minor` change the next patch), `security` for a fixed vulnerability (listed under
`### Security`, which the update check looks for, and released as a patch). A change only to CI or tooling needs
none; label the pull request `changelog: none` when its title is `feat`, `fix` or `perf` and users
see no difference. The Changeset check enforces this. Keep each paragraph on one line: the section
becomes the release body as it is.

The bot updates `release/next` from changesets on main. Review its dependency table and
wait for the required checks. Edit the source changesets on main to change the notes.
Run **Release pull request** manually for a version override or `prerelease: rc`.
knope turns the change files into the next `CHANGELOG.md` section and sets the version in every
file that `knope.toml` lists, and zeabur-oss-bot opens `chore(release): vX.Y.Z`. A new crate goes
into that list, or CI on the release pull request stops at its lock file. Merging it tags the merge
commit and starts the release. If a draft's verify job fails because of the check itself, fix the
check and run `verify` again from a checkout, as [Fix the check and
verify again](docs/internal/releasing.md#fix-the-check-and-verify-again) shows.

## Toolchain

- `rust-toolchain.toml` sets the compiler: the nightly (by date), components and targets. `nix develop`
  builds exactly that toolchain, and rustup, which reads the same file, installs it outside Nix.
- The pinned nightly enables the parallel front end (`-Zthreads`), current clippy lints and
  rustfmt's import ordering. No `#![feature]` is used. Moving to stable is a configuration
  change: set `channel = "stable"` in `rust-toolchain.toml`, drop `-Zthreads` from `.cargo/config.toml`
  and the nightly-only `rustfmt.toml` options.
- Renovate proposes the new nightly date in `rust-toolchain.toml` (its `rust-toolchain` manager, after the preset's seven-day wait). On that pull request, check that `nix flake update rust-overlay` resolves the date and fix any new clippy lints or nightly-only setting changes.
  The date is the same in every zeabur-oss Rust repository, so the four bump pull requests merge together.

Release binaries are built with `trim-paths = "all"`, so they carry no build-host paths.

## Compiler cache (optional)

The repository sets up no compiler cache. To share compiled crates between checkouts and
worktrees on your machine, install [kache](https://ninja.kunobi.com/docs/kache/getting-started/c-cpp)
and set `RUSTC_WRAPPER=kache` in your shell profile; `nix develop` keeps it. The C code that build
scripts compile (aws-lc-sys) goes through kache too, with no further setup.
The release build scripts unset `RUSTC_WRAPPER`, so release binaries are always compiled.

## Lints and formatting

Lints are set once for the workspace in `Cargo.toml`. All are `warn`, so unfinished work still
compiles locally, and `cargo lint` turns every warning into an error in CI.

- `unsafe_code` and `non_ascii_idents` are forbidden. `desktop/` denies `unsafe_code` and opts
  out in two listed modules only (`scripts/check-desktop.sh`).
- clippy `pedantic`, `cargo` and `nursery` are on.
- A selection of `restriction` lints targets what matters in a server that handles other
  people's credentials: no panics on input (`unwrap_used`, `expect_used`, `indexing_slicing`, …;
  tests may unwrap), exhaustive matches in security logic (`wildcard_enum_match_arm`), no silently dropped
  errors (`map_err_ignore`, `let_underscore_must_use`, …), and no unexplained suppressions:
  use `#[expect(lint, reason = "…")]`, which also fails once it is no longer needed.
- Only the binaries' `output` modules write to stdout or stderr;
  everything else logs through `tracing`.

`rustfmt.toml` groups and orders imports, wraps comments at 100 columns and fails on code it
cannot format.

## Dependencies

`cargo deny check` enforces the policy in `deny.toml`:

- Licences must be OSI-approved ([SPDX list](https://spdx.org/licenses/),
  [OSI](https://opensource.org/licenses)); crates come from crates.io only; no `*` versions.
- TLS uses rustls with [aws-lc-rs](https://aws.github.io/aws-lc-rs/) as the only cryptographic
  backend. `ring`, OpenSSL, `native-tls`, the FIPS build of aws-lc and `webpki-roots` (whose
  CDLA licence is not OSI-approved; the image ships a CA bundle instead) are banned.
- [RustSec](https://rustsec.org/) advisories and yanked versions fail the check. Every ignored
  advisory carries its reason in `deny.toml`.

`k8s-openapi` is built for Kubernetes 1.34 (`v1_34`), the oldest version Zeabur OSS supports.

Web packages follow the same licence rule, with one exception: `caniuse-lite`, the browser
support data that Babel's `browserslist` reads while svgr builds the icons, is CC-BY-4.0 (a data
licence, not OSI-approved). It is a development dependency only and never ships in the interface.

Cargo does not pick a release younger than seven days unless it is already in the lock file
(`registry.global-min-publish-age` in `.cargo/config.toml`), which gives the community time to
catch a compromised release. An urgent security update overrides it for one command:
`CARGO_REGISTRY_GLOBAL_MIN_PUBLISH_AGE="0 days" cargo update -p <crate>`.

[Renovate](https://docs.renovatebot.com/) (`renovate.json`) opens the crate, web package and
action digest updates under the same seven-day delay; compatible crate updates share one pull
request. Our own releases (`@zeabur-oss/design-system`, the Zeabur Identity tag) and K3s, which
follows its stable channel, move without the delay.
A crate update that brings in new `unsafe` or native code fails `unsafe-report` until the
allowlist entry below is added and reviewed, so those pull requests are never merged unread.

### Web interface

The JavaScript packages are one Bun workspace: `web`, `desktop/web`, `scripts/shots` (the
screenshots) and the release scripts at the root. Each `package.json` pins exact versions; a version that more than one package uses is in the
root `package.json`'s `catalog` and the package names it as `catalog:`. The root `bun.lock` is
committed, and CI installs with `bun ci`, which fails if a `package.json` and the lock file
disagree. The root `bunfig.toml` sets `minimumReleaseAge` to seven days, the same delay as Cargo's,
and exempts `@zeabur-oss/design-system`, our own package; its isolated linker lets a package import
only what its own `package.json` lists. No package is listed in `trustedDependencies`, so no
install script runs. Add a package with `bun add` from the package's directory.

Icons are Phosphor's, from `@iconify-json/ph`, built in by unplugin-icons with svgr. Each app's
`scripts/icons.ts` imports svgr itself: under the isolated linker a tool cannot load a package by
name that only the app lists. Components
come from the shadcn registry (`bunx --bun shadcn@latest add <component>`), on Base UI. After
adding a runtime package, check the first-load size: `./scripts/build-ui.sh &&
./scripts/ui-budget.sh`.

### Shipped `unsafe` and native code

A dependency that reaches the shipped binaries and contains `unsafe` code or builds native code
needs an entry in `supply-chain/unsafe-allowlist.toml` with a reason and the date a maintainer
approved it. `zeabur-oss-unsafe-report` (from zeabur-oss/.github, run by
`scripts/ci/lint.sh`) scans the shipped dependency graph (normal and build dependencies of `zeabur` and
`zeaburctl` for the image target), lists every such crate and
fails on one that is not approved; an entry marked `pending` is a proposal awaiting review. The
count is a review signal, not an audit.

## Tests

What to test, at which level, and what not to test: [docs/internal/testing.md](docs/internal/testing.md).

- **Unit and integration tests** run anywhere: `cargo nextest run --workspace`. They include the
  language-neutral cases in [`fixtures/`](fixtures/README.md).
- **Cluster tests** and **end-to-end tests** are `#[ignore]`d and require a disposable cluster
  where you are cluster admin: the development cluster below, which CI's `cluster`,
  `cluster-ui` and `e2e` jobs use too.

### Development cluster

Three commands give a k3d cluster with Zeabur Identity and Zeabur OSS, installed from their
manifests and chart, at <https://zeabur.localhost>. Run them from the Zeabur OSS checkout on a Linux
machine or VM with Docker running, Nix with flakes, and permission to use Docker; the cluster
uses port 443. Do not point anything at a production cluster: the tests create and delete
namespaces, service accounts and RBAC.

On macOS with a local Docker runtime, only `up --profile bare` and the Rust cluster tests
(`binary(kubernetes)`) are supported. Run the other profiles, whose images are built on Linux, and the
browser tests on Linux or GitHub.

```sh
git clone https://github.com/zeabur-oss/zeabur && cd zeabur
nix run .#dev-cluster -- up       # prints the URL, a one-time setup link and the CA
nix run .#dev-cluster -- down     # deletes the cluster, its volume and its images
```

`up` builds Zeabur OSS from the checkout (cargo profile `ci`, which compiles faster
than `release`) and installs the Zeabur Identity release that the chart's `identity` dependency names, then
prints the setup link that enrols the first admin's passkey. Your browser accepts the site once it trusts the printed CA
(`target/dev-cluster/tls/ca.crt`). On a VM, forward port 443 from your machine
(`sudo ssh -L 443:127.0.0.1:443 <vm>`); `*.localhost` resolves to your own machine. Run `up` again
after a change: it rebuilds and redeploys what changed. Options:

- `--profile full`: also CloudNativePG with the Barman Cloud plugin, the Percona Operator for
  MongoDB, MOCO, mariadb-operator, Keel, cert-manager, zot, a test S3 and Zeabur Builder (from `xtask/pins/zeabur-builder`).
- `--identity-src ../identity`: Zeabur Identity from that working tree, as it is. To move to a newer
  Zeabur Identity, change the `identity` dependency's version in `deploy/chart/zeabur/Chart.yaml`
  and the `zeabur-identity-api` tag in `Cargo.toml` together.
- `ZEABUR_REGISTRY_MIRRORS=docker.io=http://mirror:5001,ghcr.io=http://mirror:5002`: the node pulls
  through these registry mirrors (each `registry=endpoint`), for a machine behind a slow or
  rate-limited link. `K3S_IMAGE` picks the K3s release.

- `--profile bare`: only the cluster. The cluster tests and local mode run there: their people
  are no admins, and Zeabur OSS's admission policy would stop them changing a namespace's labels.

The tests (`nix develop` first):

```sh
export KUBECONFIG=$PWD/target/dev-cluster/kubeconfig
# on `up --profile bare`
cargo nextest run --locked --run-ignored only -E 'binary(kubernetes)'
./scripts/build-ui.sh && ./scripts/e2e-ui.sh     # zeaburctl ui in local mode (Playwright)
# on `up` or `up --profile full`
./scripts/e2e-browser.sh                      # Zeabur in the cluster (Playwright)
```

Each cluster test works in a namespace of its own with a person in it, from
`zeabur-test-support`'s `sandbox`, and deletes it when it ends. A release `zeaburctl` embeds the
interface: `./scripts/build-ui.sh && ZEABUR_UI_DIST=$PWD/web/dist cargo build --release -p zeaburctl`.

`scripts/e2e.sh` (the `e2e` job) is `up`, the browser tests, then checks from outside
(the server has only the [permissions in the guide](docs/cluster/server-permissions.mdx), the idle pod's memory, removing Zeabur OSS leaves the
cluster as it was) and `down`. It takes `up`'s options; `ZEABUR_E2E_KEEP=1` keeps the cluster and
skips the removal check. On a cluster of `--profile full`, a browser test that would skip for want
of a component fails instead.

## Web interface

After changing API handlers, run `cargo xtask openapi` and commit the updated
`crates/zeabur-api/openapi.yaml`. The web scripts run `bun run gen:api` to generate
`web/src/api/zeabur.ts` and `web/src/api/rules.ts` locally. Both files are ignored by Git.

Sources are in `web/`. For development, run the demo server (the API over an in-memory cluster
with a few example projects, on `127.0.0.1:8080`) and Vite's dev server, which forwards `/api`
to it:

```sh
cargo run -p zeabur-api --example demo
(cd web && bun ci && bun run dev)
```

The example's documentation (`crates/zeabur-api/examples/demo.rs`) lists the variables that
refuse reads or offer admin rights, to see those states.

Components, tokens and fonts come from `@zeabur-oss/design-system` on npm, at the exact version
in `web/package.json`, published from
[zeabur-oss/design-system](https://github.com/zeabur-oss/design-system)'s version tags. It ships
its sources, which Vite compiles like the interface's own (`web/vite.config.ts`). To change a
component, change it there; Renovate moves the version once it is released. To try an unreleased
change here, point the dependency at a tarball of it (the design system's `design-system-change`
skill) and never commit that `package.json` or `bun.lock`.

A page does not import from another page's folder in `web/src/routes`. Code that one page uses
stays with it. Code that several pages use goes to `web/src/components` (screens and hooks),
`web/src/model` (decisions without React) or `web/src/modules`, and nothing below `routes` imports
from it. `web/.fallowrc.json` makes each page folder its own zone, a new one too. The pages that are
files directly in `routes` share one zone.

A release binary embeds the built interface; see the `zeabur-ui` crate documentation.

Motion work follows the `zeabur-ui` skill and the transitions.dev skills that `skills-lock.json`
pins; install those with `npx skills experimental_install` (they are not kept in this repository).

