# Pins for the development cluster

The Zeabur Builder release that `nix run .#dev-cluster` (`full` profile) and the cluster tests
build. A Zeabur OSS release does not ship or name it: people install Zeabur Builder on their own.
Zeabur Identity has no pin here: the chart installs it, so the development cluster, the cluster
tests and the release smoke install the release of the `identity` dependency in
`deploy/chart/zeabur/Chart.yaml`.

| File | Holds | Used for |
|---|---|---|
| `zeabur-builder` | a release tag of zeabur-oss/builder, or a commit until the release that has it | the source the `full` profile builds Zeabur Builder from, unless `--builder-src` is given, and the tag or commit of `zeabur-builder-api` in `Cargo.toml` |

Renovate moves it to newer release tags. Move it by hand in a pull request, then run the
cluster tests on it.

After moving `zeabur-builder`, move `zeabur-builder-api` in `Cargo.toml` to the same release or commit and run `scripts/builder-crds.sh` in the same pull request. It copies that
release's CRDs, which the `Build` Zeabur plans is checked against
(`crates/zeabur-plan/tests/built_service.rs`); the test fails until the copy matches the pin.
