<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/cover-en-dark.avif">
  <img alt="Zeabur OSS: let AI deploy, no DevOps team required. Below, the dashboard lists a service's deployments, each with a button to roll back to it." src="docs/images/cover-en-light.avif">
</picture>

**English** · [繁體中文](README.zh-TW.md) · [简体中文](README.zh-CN.md)

# Zeabur OSS

**Let AI deploy. No DevOps team required.** Deploy to your own server with Claude Code or Codex,
and see every change in the Zeabur OSS dashboard. When a service fails, the dashboard shows the
cause and the fix, and you can roll back to an earlier deployment. Start with one server, no
Kubernetes experience needed.

## Install with AI

Paste this prompt into Claude Code or Codex. It shows the install plan first and waits for your
approval.

```text
Read https://oss.zeabur.com/prompts/vps-cluster.md and install Zeabur OSS on my server.
If I don't have a server yet, follow https://oss.zeabur.com/prompts/create-hosts.md and quote me a price first. If the server already runs Kubernetes, follow https://oss.zeabur.com/docs/zeabur/install/existing-cluster.md instead.
Before each change, tell me what you will do and wait for my OK. Give me the link that creates the admin account, and don't open it yourself.
```

[Let an agent install for you](https://oss.zeabur.com/docs/zeabur/install/agent/) says what the agent
does and what stays with you.

## Install it yourself

- On a new Linux server: [Install with Zeatend](https://oss.zeabur.com/docs/zeabur/install/one-command/)
- On a Kubernetes cluster you already run: [Install Zeabur OSS in an existing cluster](https://oss.zeabur.com/docs/zeabur/install/existing-cluster/)
- On your own computer, with nothing to install in the cluster: [Zeabur Desktop](https://oss.zeabur.com/docs/zeabur/install/desktop/)

The server is yours: you pay its provider directly, and you or your team upgrade it and back up
your data. Zeabur OSS runs on Kubernetes, open-source software that runs containers on one or more
servers, and Zeatend sets it up on a new server.

## What it does

**Deploy**

- **From where your code is.** [Push to GitHub](https://oss.zeabur.com/docs/zeabur/deploy/git/), import [Docker Compose](https://oss.zeabur.com/docs/zeabur/deploy/compose/), run an [image](https://oss.zeabur.com/docs/zeabur/deploy/image/), or [upload a folder](https://oss.zeabur.com/docs/zeabur/deploy/upload/).
- **Apps and databases.** Deploy apps such as n8n from a [template](https://oss.zeabur.com/docs/zeabur/deploy/templates/), and create [databases](https://oss.zeabur.com/docs/zeabur/deploy/databases/) such as PostgreSQL and MySQL.
- **Domains with HTTPS.** Add a [domain](https://oss.zeabur.com/docs/zeabur/configure/domains/), and Zeabur OSS issues and renews its certificate.

**Operate**

- **See why a service failed.** Its page says [what went wrong and how to fix it](https://oss.zeabur.com/docs/zeabur/cluster/diagnosis/). Copy the diagnosis into an AI chat to ask more.
- **Look closer.** Read [logs and open a terminal](https://oss.zeabur.com/docs/zeabur/configure/logs-terminal/) in the browser, and compare CPU and memory use with their limits.
- **Work as a team.** [Invite members](https://oss.zeabur.com/docs/zeabur/cluster/members/) by link, and choose what each person can do in each project.

**Recover**

- **Roll back a bad release.** Pick an [earlier deployment](https://oss.zeabur.com/docs/zeabur/configure/restart-rollback/), and see what changes before you apply it.
- **Restore your data.** [Back up databases and files](https://oss.zeabur.com/docs/zeabur/cluster/backups/) to S3 on a schedule.
- **Survive a failed server.** With [three servers in one cluster](https://oss.zeabur.com/docs/zeabur/cluster/nodes/), a service that keeps no data on the failed server's disk moves to the other two.

<table>
<tr>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-home-dark.avif"><img src="docs/images/readme-home-light.avif" alt="Home: what needs your attention across the cluster, grouped by where each problem comes from"></picture><br><b>What needs your attention</b>, across every project, grouped by where each problem comes from.</td>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-project-dark.avif"><img src="docs/images/readme-project-light.avif" alt="A project as a map of its services, databases and the connections between them"></picture><br><b>One page per project</b>: a map or a list, with what needs attention and what changed recently.</td>
</tr>
<tr>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-diagnosis-dark.avif"><img src="docs/images/readme-diagnosis-light.avif" alt="A service that keeps crashing: why, in plain words, and what to do"></picture><br><b>Diagnoses in plain words</b>, with what to do and the evidence.</td>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-rollout-dark.avif"><img src="docs/images/readme-rollout-light.avif" alt="A service rolling out, with its usage and a domain that the browser can't reach"></picture><br><b>Updates, usage, and domains</b>: how far an update has gone, CPU and memory against the limits, and whether each domain opens.</td>
</tr>
<tr>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-database-dark.avif"><img src="docs/images/readme-database-light.avif" alt="A PostgreSQL database: its state, private address, password, backups, space used and recent history"></picture><br><b>Databases</b> with their connection details, and a warning when no standby would take over.</td>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/readme-cluster-dark.avif"><img src="docs/images/readme-cluster-light.avif" alt="The cluster: an end-of-life Kubernetes version and nodes running out of memory and disk"></picture><br><b>The cluster</b>: Kubernetes support dates, servers low on memory or disk, backups, notifications, and components.</td>
</tr>
</table>

<sub>Screenshots of the built-in demo data (`cargo run -p zeabur-api --example demo`), taken by `scripts/docs-shots.sh readme`.</sub>

## More ways to use it

`zeaburctl ui` opens Zeabur OSS in your browser with your kubeconfig, the file `kubectl` uses to
reach a cluster. See [zeaburctl](https://oss.zeabur.com/docs/zeabur/reference/zeaburctl/).

To let a coding agent use a Zeabur OSS you already have, add the `zeabur-oss` skill, the only skill
this repository has:

```sh
npx skills add zeabur-oss/zeabur
```

[Releases](https://oss.zeabur.com/docs/zeabur/reference/releases/) lists what a release contains
and how to verify it.

## Build from source

These commands download the source, enter the [Nix](https://nixos.org) dev shell, which has every
tool, and build and start Zeabur OSS:

```sh
git clone https://github.com/zeabur-oss/zeabur && cd zeabur
nix develop
./scripts/build-ui.sh
ZEABUR_UI_DIST="$PWD/web/dist" cargo build --release --locked -p zeaburctl
./target/release/zeaburctl ui                  # --context <name> for another context
```

`zeaburctl ui` listens on a random loopback port, opens the browser, and makes every request
with your current kubeconfig context.

## Contributing

- [Contributing](CONTRIBUTING.md): environment, checks, dependency policy, tests.
- [Developer docs](docs/internal/): crates, testing, wording, releasing.
- [`docs/`](docs/) holds the sources of the documentation, which are published to [oss.zeabur.com](https://oss.zeabur.com/docs/zeabur/).

## License and credits

Apache-2.0. Contributions are accepted under the [Developer Certificate of Origin](DCO).

Third-party content in this repository:

- [Zeabur Catalog](https://github.com/zeabur-oss/catalog), embedded from its release bundle at the
  commit in `flake.lock` (Apache-2.0).
- Kubernetes' release schedule in `crates/zeabur-catalog/src/versions.rs`, from
  [kubernetes/website](https://github.com/kubernetes/website) `data/releases` (CC BY 4.0, The
  Kubernetes Authors).
- Rendered manifests of upstream Helm charts in `fixtures/charts`, and the CRDs of some of them
  in `fixtures/crds`, test input only, each under its chart's license (Apache-2.0 or MIT; listed
  in `fixtures/charts/README.md` and `fixtures/crds/README.md`).

The web interface is built with [@zeabur-oss/design-system](https://github.com/zeabur-oss/design-system)
(Apache-2.0), which contains shadcn/ui's components, theme and base styles (MIT), the Inter and
JetBrains Mono fonts (SIL Open Font License 1.1) and the Zeabur logo; its README lists their
notices. The built interface, embedded in the binary and the image, includes those fonts and
the logo.

The container image includes Mozilla's CA certificate bundle as packaged by nixpkgs (MPL-2.0).
