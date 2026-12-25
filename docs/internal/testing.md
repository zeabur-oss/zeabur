# Testing

A test is worth keeping when it fails because a promise Zeabur OSS makes broke, and only then. It
calls the code the way a caller does (the HTTP API, a crate's public functions, the rendered
page), so a refactor that keeps the behavior keeps the test green [swe-unit].

## Levels

Each behavior is tested at the lowest level that can see it, and repeated higher only for what
that level cannot see: wiring, a real kube-apiserver, a real browser [pyramid].

| Level | Where | For |
|---|---|---|
| Unit, property and fixture tests | the pure crates (`zeabur-graph`, `-plan`, `-gaps`, `-modules`, `-recommend`, …) and [`fixtures/`](../../fixtures/README.md) | the rules: projection, plans, diagnoses, gaps. Properties where an invariant exists (a planned change projects back to exactly what was asked) [quickcheck]; examples for known edges and past bugs, which random inputs rarely reach [proptest-limits] |
| API tests over the in-memory cluster | `crates/zeabur-api/tests/it`, one test binary (helpers shared with the cluster tests in `tests/common`) | the HTTP API end to end: routes, status codes, problems, what leaves the server |
| Cluster tests on k3s | `crates/*/tests/kubernetes.rs`, `#[ignore]`d ([CONTRIBUTING](../../CONTRIBUTING.md#tests)); each test's namespace and person come from `zeabur-test-support`'s `sandbox` | what only kube-apiserver decides: acting as the person, RBAC refusals, `test` preconditions, field managers, concurrent writes. The in-memory cluster is a fake; what it claims about kube-apiserver is checked here, by one suite of write behaviors run against both (`crates/zeabur-kube/tests/contract`) [swe-doubles] |
| Scenes | [`fixtures/scenes`](../../fixtures/scenes), objects of one namespace captured from a real cluster on a VM (`make.sh` makes the state, `cargo xtask capture-scene` reads it). The API tests (`tests/it/scenes.rs`), the demo (`ZEABUR_DEMO_SCENES`) and `web/e2e/demo` load the same scene | that the API and the pages read what a real cluster writes: a crash loop as kubelet reports it, a rollback as the Deployment controller records it. Times are offsets from the capture, so a test fixes its clock and asserts the conclusion, not how many objects there are |
| Browser tests (Playwright) | `web/e2e` (local mode, `scripts/e2e-ui.sh`, on every pull request) and `web/e2e/full` (in a cluster with Zeabur Identity, `scripts/e2e.sh`; the specs that need Zeabur Builder or the database operators run in the nightly `e2e-full` job) | user journeys and what only a browser shows: the CSP, masked values on screen, keyboard use, passkey sign-in. Logic in the interface is tested with `bun test` [e2e-good] |
| Zeabur Proxy's canary | `scripts/e2e-proxy.sh` (`cargo xtask e2e-proxy`), in a cluster with VictoriaLogs and `proxy.enabled` (and VictoriaMetrics for the metrics part) | that a person reads no other namespace's log lines, requests or series, however the request is put. A check that fails for a known reason outside Zeabur OSS prints `skip` with the reason and the run goes on. The proxy's attack table, property and fuzz target cover its parser in `cargo test` and the `fuzz` job (nightly). It runs in the `canary` job, nightly; a failure opens or updates the issue "Nightly canary failing" |

### Browser test files

Each file says why it exists, so a deletion can name the coverage it keeps. In `web/e2e` (local
mode, one cluster-admin person):

| File | Why |
|---|---|
| `ui.spec.ts` | the journeys through the pages: reading, writing through a plan, masked values, keyboard use |
| `layout.spec.ts` | the page's frame and edges: nothing but the sidebar and main scrolls, at a phone and a desktop width, also with 40 services when `ZEABUR_E2E_CROWDED` names such a project (no job sets it yet) |
| `motion.spec.ts` | the promised motion: the design system's timings, reduced motion, no layout shift on Home, the system's theme from the first frame |
| `dock.spec.ts` | the terminal dock under every page |
| `files.spec.ts` | a replica's files, also of an image with no shell |

In `web/e2e/demo` (the demo server with the scenes, `scripts/e2e-demo.sh`, in the `demo` job of
every pull request; each test starts a server of its own, so no test sees what another changed):

| File | Why |
|---|---|
| `click-feedback.spec.ts` | a click answers before its data or code arrives |
| `log-history.spec.ts` | the states of log history, with Zeabur Proxy stubbed |
| `problems.spec.ts`, `usage-states.spec.ts` | states the demo does not reach on its own, stubbed |
| `terminal-idle.spec.ts` | a terminal the server closed keeps its tab and reopens |
| `account-card.spec.ts` | long names stay readable and aligned in the account card |
| `page-states.spec.ts` | states a project seldom has read right on the page: an address of something that does not exist, a database that starts, a copy the browser refuses |
| `database-backups.spec.ts` | a restore over a volume waits until nothing uses it and the person confirms that its files go, a copy whose restore is not confirmed offers no move, a list of backups that could not be read never reads as no backup, and each engine offers only what its operator can do |
| `after-apply.spec.ts` | an edit made while an apply runs stays, a change whose answer was lost is said to be unknown until a new plan tells, and a folder goes up when its plan is confirmed after the person left the form |
| `account.spec.ts` | a member reads what they can do in each project, a right that could not be read never reads as no access, and one way to sign in is named with the step to add another |
| `api-tokens.spec.ts` | an expired token is renewed from its row and its kubeconfig takes the address, a token needs a project and is not lost by closing before a copy, a change of access says what its programs lose, rights given outside Zeabur are told apart, and the tab opens for a person who may not read the members |
| `members.spec.ts` | a person who has not joined is on the page once with the state of their link, a role changes without choosing the project first, a reset names what it removes, and a link not yet copied is not lost by closing |
| `project-members.spec.ts` | a project's settings open its members and API tokens, adding a member leaves their other projects as another admin just changed them, an invitation starts with the project, and a person who may not read the members sees no way to them |
| `scene.spec.ts` | the pages show the scene `crashloop` as the API reads it: the worker that keeps crashing needs attention, the rolled-back service runs its first image |

In `web/e2e/full` (a cluster with Zeabur Identity, real people and roles):

| File | Why |
|---|---|
| `signin.spec.ts` | the first admin enrols a passkey and signs in; a terminal asks for the passkey again |
| `roles.spec.ts` | an admin invites a Developer and a Viewer, who each see what their role allows |
| `account.spec.ts` | a member manages their passkeys |
| `terminal.spec.ts` | a person cannot reach another person's tools pod |
| `usage.spec.ts` | a Viewer who may not list every pod is told it needs more rights |
| `image.spec.ts` | deploying an image and deleting it leaves none of what it made |
| `databases.spec.ts` | a Developer creates and backs up a database; a Viewer cannot back it up or read its password |
| `git.spec.ts`, `upload.spec.ts` | deploying from Git and from an uploaded folder reach a running service |
| `git-private.spec.ts` | a deploy key opens a private repository and taking it off is reported (needs `E2E_PRIVATE_GIT_REPO`) |

A case that needs a variable the run does not set skips; `scripts/e2e-ui.sh` sets every variable
the local specs read except `ZEABUR_E2E_SHOTS`, which saves screenshots rather than checking
anything.

## What we do not test

- **Trivial code**: getters, constants, `Display` strings, serde derives of plain structs [khorikov].
- **Restatements of the code**: a table or `match` copied into a test, the absence of a removed
  route, the size of a catalog. They break on every change and catch nothing; such
  change-detector tests are rewritten or deleted [change-detector].
- **Third-party code**: kube-rs, aws-lc, React. We test our use of them at our seam.
- **Coverage for its own sake.** Coverage finds untested code; it is not a target, and it is no
  reason to keep a test [coverage].

## Promises that always have a test

Removing or weakening one of these tests needs another test of the same promise first.

- Secret values leave the server only for one Secret the person may `get` (its YAML, a reveal):
  never in lists, `last-applied-configuration` or plans.
- Every read and write acts as the person, with their credential; nothing is impersonated.
- A write never takes over a field Helm, Argo CD or Flux owns.
- A plan's JSON Patch `test` operations refuse a stale write (`409`); of concurrent applies of one
  plan, exactly one wins.
- An apply refuses a write outside its project before it sends any write.
- A refusal by RBAC is told apart from a component that is not installed.
- Data-loss bugs found before stay fixed (editing one key of a Secret the person cannot read
  keeps the other keys).
- The interface keeps its size budget and its Content Security Policy.

## Tests that can fail

- **A test about a write ends after the write** and reads the result from the server, not from the
  screen. It stubs an answer only for a state the demo cannot reach.
- **Before a test expects nothing, it proves that something would have arrived**, such as a later
  line of the same log.

## Waiting and isolation

- **Poll with a deadline, never sleep.** Wait for a condition, give up at a deadline, and say what
  was last seen; cluster tests do it with `zeabur_test_support::wait::until`. Waiting on
  asynchronous work, often with a fixed sleep, is the most common cause
  of flaky tests [flaky] [nondeterminism]; Playwright's `waitForTimeout` is not used [playwright].
- **Everything has a limit.** `Cmd` in `xtask` needs one, `kubectl delete` gets a `--timeout`, and
  nextest and Playwright stop a test, and a run, that takes too long. A job's own limit is the last
  one: it ends the job without saying what hung.
- **No shared state.** Each API test builds its own in-memory cluster. Each cluster test works in
  a namespace of its own with a random name and deletes it, and any cluster-scoped object, from a
  drop guard, so a failed run leaves nothing behind; tests assume they share the cluster [sig-e2e].
- **No real clock where the answer depends on the date**: tests fix it (`zeabur_api::Options::clock`).
- **A flaky test is broken.** It is fixed or removed, not retried until green [nondeterminism].

## JSON in tests

- **`json!`, not raw strings.** Tests build JSON with `serde_json::json!`. They compare whole
  objects (`assert_eq!(serde_json::to_value(&typed)?, json!({ … }))`) or deserialize one
  (`serde_json::from_value::<Typed>(json!({ … }))`), and never index into a `Value`.
- **A raw string only where the exact bytes are the subject**: malformed or byte-exact parser
  input, a signature over a body, a golden file, NDJSON. A one-line comment says why.
- **Production code** reads and writes a known shape through a typed struct, not `json!`.

## Cost runs

What a read costs is measured by hand, never asserted. The `zeabur-overview-cost` skill says how
to measure the project overview read; a change that claims to save work measures before and after
and puts both in the pull request.
[route-cost.md](route-cost.md) measures route writes on both route backends at 10x, with its last
results.

[swe-unit]: https://abseil.io/resources/swe-book/html/ch12.html
[swe-doubles]: https://abseil.io/resources/swe-book/html/ch13.html
[pyramid]: https://martinfowler.com/articles/practical-test-pyramid.html
[quickcheck]: https://www.cs.tufts.edu/comp/150FP/archive/john-hughes/quick.pdf
[proptest-limits]: https://proptest-rs.github.io/proptest/proptest/limitations.html
[e2e-good]: https://testing.googleblog.com/2016/09/testing-on-toilet-what-makes-good-end.html
[khorikov]: https://www.manning.com/books/unit-testing
[change-detector]: https://testing.googleblog.com/2015/01/testing-on-toilet-change-detector-tests.html
[coverage]: https://cs.ubc.ca/~rtholmes/papers/icse_2014_inozemtseva.pdf
[flaky]: https://doi.org/10.1145/2635868.2635920
[nondeterminism]: https://martinfowler.com/articles/nonDeterminism.html
[playwright]: https://playwright.dev/docs/api/class-page#page-wait-for-timeout
[sig-e2e]: https://github.com/kubernetes/community/blob/master/contributors/devel/sig-testing/writing-good-e2e-tests.md
