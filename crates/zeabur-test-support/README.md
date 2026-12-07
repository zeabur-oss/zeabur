# zeabur-test-support

Helpers shared by Zeabur OSS's tests. Only ever a dev-dependency: nothing here reaches a binary.

- `fixtures`: loads Zeabur OSS's language-neutral test cases and compares results with them. A case
  is a directory holding `case.yaml`, an optional `input.yaml` with Kubernetes objects and
  `expected.json`. Each crate keeps its cases in its own `fixtures/<area>/`; `load!("<area>")`
  reads them. Objects stay `serde_json::Value`s: the crate under test decides how to type them.
  The format is in the repository's `fixtures/README.md`.
- `sandbox` (feature `sandbox`): a namespace on a disposable cluster with a
  person in it, deleted when the test ends, for the cluster tests (`crates/*/tests/kubernetes.rs`).
- `scene` (feature `scene`): scenes, objects of one namespace captured from a real cluster on a
  VM (`fixtures/scenes/<scene>/objects.yaml`), typed for the in-memory cluster with their times
  relative to a clock. The API tests, the demo and through it the web tests load them; the demo's
  own `demo-data/` is read the same way.
- `tls` (feature `tls`): two CAs and a leaf for `localhost` and `127.0.0.1` that the first signed,
  made once per test run and valid for a day, and a loopback HTTPS server that presents the leaf,
  to test which certificates a client trusts.
- `allocations` (feature `allocations`): bytes and allocations a body makes on the calling thread,
  for the manual cost run (`crates/zeabur-kube/tests/overview_cost.rs`). Linking it replaces the
  test binary's allocator.

Its own test checks every crate's `fixtures/` against `fixtures/README.md`; the cases are loaded
with `fixtures`.
