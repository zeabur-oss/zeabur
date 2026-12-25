# xtask

Development tasks for this repository, in the [cargo xtask](https://github.com/matklad/cargo-xtask)
convention: `cargo xtask <task>` (an alias in `.cargo/config.toml`) builds and runs this crate.
Nothing ships it. Git, Docker, k3d, kubectl, Helm, crane, openssl, curl, tar, cosign and Nix run as subprocesses;
`cargo xtask --help` prints every task, and `cargo xtask <task> --help` its options.

```sh
# The development cluster (scripts/dev-cluster.sh, `nix run .#dev-cluster`): a k3d cluster with
# Zeabur Identity and Zeabur at https://zeabur.localhost. A second `up` brings a running cluster
# in line with the checkout. State is in target/dev-cluster.
cargo xtask dev-cluster up [--profile bare|default|full] [--identity-src <dir>]
                           [--builder-src <dir>] [--zeabur-image <image>] [--zeabur-chart <chart>]
cargo xtask dev-cluster down
cargo xtask dev-cluster snapshot      # cluster-scoped objects and namespace metadata, for e2e
cargo xtask dev-cluster idle-memory   # the anonymous memory in bytes of Zeabur's idle pod

# Zeabur in the cluster, end to end: `up`, the browser tests, the tests from outside
# (src/e2e/installed), the idle memory, the removal, then `down`. ZEABUR_E2E_KEEP=1 keeps the
# cluster.
cargo xtask e2e [the options of dev-cluster up]

# Zeabur Proxy's canary on the cluster KUBECONFIG points at, which scripts/ci/canary.sh prepares:
# no person reads another namespace's log lines, requests or series. Removes what it made, however
# it ends, unless ZEABUR_PROXY_E2E_KEEP=1.
cargo xtask e2e-proxy

# crates/zeabur-api/openapi.yaml from the handlers, then web/src/api/zeabur.ts from it.
cargo xtask openapi

# A checkout of a pinned commit or release tag (vX.Y.Z) from <url> in <dir>, kept between runs
# for its build cache; untracked files other than target/ are removed.
cargo xtask dev-cluster checkout <dir> <pin> <url>
```
