# Fixtures

Language-neutral test cases for the projection (`zeabur-graph`), the projected fields
(`zeabur-model`), change planning (`zeabur-plan`), diagnoses and gap rules (`zeabur-gaps`), and
the integrations (`zeabur-modules`). Each case is plain data: Kubernetes objects in, the expected
result out. Any implementation, in any language, can run them.

## Layout

Each crate keeps the cases it is tested with, so a packaged crate carries them:
`crates/zeabur-graph/fixtures/{graph,projection}`, `crates/zeabur-plan/fixtures/mutation`,
`crates/zeabur-gaps/fixtures/gaps` and `crates/zeabur-modules/fixtures/modules`. This directory
keeps the format, the operations, the chart corpus (`charts/`), the CRDs of the kinds that
`zeabur-modules` reads and writes (`crds/`) and the scenes (`scenes/`).

`source-trees.json` and `yaml.json` hold cases that both the Rust crates and `web/` run, so the
two cannot drift apart: what a folder uploads, and what YAML means.

A scene is not a case: `scenes/<scene>/objects.yaml` holds the objects of one namespace as a real
cluster wrote them, read by `zeabur_test_support::scene` for the API tests, the demo and the
browser tests. `make.sh` makes the state on a VM's cluster; `cargo xtask capture-scene <scene>
--description <text>` writes it, with every time as an offset from the capture, and `scene.yaml`.

```
crates/<crate>/fixtures/<area>/<case>/
  case.yaml       what is tested
  input.yaml      Kubernetes objects, one YAML document each (optional)
  expected.json   the expected result
```

`<area>` is `graph`, `projection`, `mutation`, `gaps` or `modules`. `<case>` is a short kebab-case
name, unique in its area.

### `case.yaml`

```yaml
description: A Secret referenced by two Deployments is shared, not owned.
operation: graph.attribution     # one of the operations below
params:                          # optional: inputs that are not Kubernetes objects
  namespace: shop
```

### `input.yaml`

Complete Kubernetes objects (`apiVersion`, `kind`, `metadata.name`, and `metadata.namespace` for
namespaced kinds), separated by `---`. Only the fields a case depends on are filled in.

### `expected.json`

The result, in the JSON shape documented for the operation. A case that must fail expects
`{"error": "<code>"}`. Codes are stable identifiers, never message text, so implementations
may word their errors freely.

Comparison rules:

- A field present in `expected.json` is asserted; a field left out is not.
- A field set to `null` asserts that the field is absent from the result (or false for a
  boolean). An empty object `{}` asserts that the result is empty too.
- Arrays are compared in order, element by element, with the same rules. Where order carries no
  meaning, the operation defines one (below) so results are deterministic.
- Objects keyed by name compare as maps; key order is irrelevant.

## Operations

| Operation | Input | Params | Result |
|---|---|---|---|
| `graph.classify` | one workload | — | `{group}`; a workload whose controller is a database object, and an operator's Deployment, go to the groups `databases` and `operators` unless they carry an explicit group |
| `graph.resolveGroup` | — | `labels` (a string map; `{}` for none) | the group name, a string; `default` when nothing names one |
| `graph.attribution` | objects of one namespace | `namespace` | `{objects, workloads}`: `objects` maps every object other than workloads and pods, keyed `<Kind>/<name>` for the core group and `<Kind>.<group>/<name>` otherwise, to `{ownership, owners}`; an object belongs to the workloads that reference it, whose pods a Service or PodDisruptionBudget selects, that a HorizontalPodAutoscaler's `scaleTargetRef` names, or that its controller owner references reach first; `workloads: [{kind, name}]` sorted by kind then name |
| `graph.deploymentStage` | one Deployment | — | one of `Running`, `Progressing`, `Degraded`, `Paused`, `Suspended`, `Completed`, `Failed`, `Unknown` |
| `graph.isMachinerySecret` | one Secret | — | a boolean |
| `graph.ownership` | objects of one namespace | — | `[{root: {namespace, group, kind, name, uid}, read, database: engine \| null, members: [{namespace, group, kind, name, uid}]}]`, roots and members sorted by namespace, group, kind, name, then UID; each object follows its controller owner reference, a claim without one follows the only StatefulSet whose claim template named it; an owner named but not read is a root with `read: false`; a cycle ends at its least object; `database` is the root's engine (`PostgreSQL`) when its kind is a database's |
| `projection.env` | one workload | `container` | `[EnvVar]`; a Secret-sourced value is masked and never present |
| `projection.envFrom` | a workload and the ConfigMaps/Secrets it imports | `container` | `[ImportedEnv]`; `keyCount` counts the imported object's keys |
| `projection.portProtocol` | one Service | `port` (the port's name) | `{protocol: HTTP \| HTTPS \| gRPC \| TCP \| UDP, inferredFrom: appProtocol \| name \| protocol}` |
| `projection.mounts` | a workload and its PVCs (for a StatefulSet, the PVCs created from its claim templates) | `container` | `[Mount]`, `category` one of `persistent`, `config`, `ephemeral` |
| `projection.provenance` | one object | — | `{tool: "Helm" \| "Argo CD" \| "Flux" \| null, managedBy, warnBeforeEdit}`; `managedBy` is the `app.kubernetes.io/managed-by` label verbatim |
| `projection.connections` | objects of one namespace | `namespace` | `[{from: {kind, name}, to: {kind, name}, inferred, evidence}]` sorted by `from` then `to`; `evidence` sorted, each `{basis: "sharedObject", object: {kind, name}}` (a non-data-store service and a data store read the same Secret or ConfigMap) or `{basis: "envValue", container, variable, service}` (a literal value names a Service of the namespace by short name or `<name>.<namespace>[.svc[.cluster.local]]`); `inferred` is true when every piece of evidence is `envValue` |
| `projection.pods` | one workload and its pods | — | `[PodSummary]` sorted by name; `reason` is the first waiting reason, else why a not-ready container last stopped; absent for a running, ready pod |
| `projection.containerResources` | one workload | `container` | `{requests: {cpu?, memory?}, limits: {cpu?, memory?}}` as written, an empty side left out; `null` when neither is set |
| `projection.selectorAndPorts` | one workload | — | `{selector: {matchLabels, expressions?} \| null, ports: {<container>: [{name?, port, protocol?}]}}`; `expressions` is true when the selector also has `matchExpressions`; `protocol` is left out for `TCP`; `selector` is `null` for a Job or CronJob |
| `projection.routes` | one workload, its Services and Ingresses | — | `[Route]`; `tlsHosts` lists the hosts of `spec.tls`, sorted, absent when none |
| `modules.networkReachability` | Deployments (their pod template labels) and `NetworkPolicy` objects of one namespace | `namespace`; `connections: [[from, to]]` (Deployment names) | `{policies, services: [{service, selectedBy, ingressIsolated, egressIsolated, fromServices: [{service, access}], fromIngressController, fromOtherNamespaces, toDns, toOutside}], connections: [{from, to, access, blockedAt}]}`; services in input order, ids `projects/<namespace>/services/deployment/<name>`; `access` is `allowed`, `limited` (some ports, or labels zeabur cannot read) or `blocked`; `blockedAt` lists `egress` and/or `ingress` |
| `modules.backups` | PersistentVolumeClaims, StatefulSets, CloudNativePG `Cluster`s, and K8up, Velero and CloudNativePG schedule and backup objects | `namespace` | `[Coverage]`: one row per claim (by name) that is not a database's (its `graph.ownership` root is not a database), then per database (`Cluster`, by name), then the namespace; each `{target: {kind: volume \| database \| namespace, name}, scheduledBy: ["<provider>:<namespace>/<name>"], lastRun?: {name, provider, outcome: succeeded \| partiallyFailed \| failed \| running \| unknown, startedAt?, finishedAt?, message?}}`; paused schedules do not count |
| `modules.backupGaps` | as `modules.backups` | `namespace`; `installed: {k8up, velero}` (bools, both required) | `[{gap, object?}]`: one finding per claim and database no active schedule covers, in coverage order; a claim is `volume-without-backup` (advice) whose fix is a K8up `Schedule` (K8up installed), else a Velero `Schedule` (Velero installed), else installing K8up (`volume-backup/k8up`, no `object`); a database is `database-without-backup` (warning) with a CloudNativePG `ScheduledBackup` as `object` |
| `modules.longhornGaps` | Longhorn `Volume`s and `Replica`s (`longhorn.io/v1beta2`), PersistentVolumes, and the PersistentVolumeClaims, Deployments and StatefulSets of one namespace | `namespace` | `[Gap]`: for each claim bound to a PersistentVolume of `driver.longhorn.io` whose volume (`spec.csi.volumeHandle`) is `degraded` (advice) or `faulted` (warning), one `degraded-volume` gap per workload that mounts it (one without `service` when none does), in claim order; message params `claim`, `ready` (replicas with `healthyAt`, no `failedAt`, `active`, labelled `longhornvolume: <volume>`) and `replicas` (`spec.numberOfReplicas`); the fix is `seeVolumeHealth` with the claim and the workload |
| `modules.networkGaps` | as `modules.networkReachability` | as `modules.networkReachability` | `[Gap]`: one `blocked-connection` warning per blocked connection, about the callee; the fix is `allowConnection` with `from`, `to` and the NetworkPolicy to create as `policy`. Blocked only at the callee's ingress, it lets the callee accept the caller, and `workload` is the callee; blocked at the caller's egress, it lets the caller's pods connect to the callee's, and `workload` is the caller |
| `modules.databaseChanges` | a database object, backed up by Zeabur, then what backs it up | `namespace`; `regionSaved?` (bool: the keys Secret has the region); `restoreFrom?` (what the operator restores) | what its operator's provider makes, a key left out when the operator has no such operation: `setUp` (backups of the database without any), `move` (its backups to another folder and time), `stop`, `now`, `resize` (each `[zeabur_plan::Change]`, an edit's `yaml` parsed, or `{refused}`), `restore: {objects, kept: {<new Secret>: <original>}}`, `upgrade: {from, changes}` |
| `mutation.validateEnv` | — | `changes: [{op: "set" \| "remove", name, value?, valueFrom?: {secretName?, configMapName?, key?, fieldPath?}}]` | `{ok: true}` or `{error}`: `no_changes`, `invalid_env_op`, `invalid_env_name`, `duplicate_env_name`, `ambiguous_env_source`, `missing_env_source_key` |
| `mutation.validateStorage` | the workload (its sole or named container) | `request: {name, size, mountPath, claimName?, accessMode?, container?}` | `{ok: true}` or `{error}`: `missing_volume_name`, `invalid_volume_name`, `invalid_claim_name`, `relative_mount_path`, `invalid_quantity`, `mount_path_in_use`, `mount_path_overlap` |
| `mutation.probeConfig` | the workload | `container`, `probe: {handler?: "HTTPGet" \| "TCPSocket" \| "GRPC" \| "Exec", port?, path?, scheme?, command?}` | the new Kubernetes `Probe`, or `{error}`: `missing_probe_handler`, `probe_field_mismatch`, `missing_probe_port`, `invalid_probe_port`, `undeclared_probe_port`, `invalid_probe_path`, `invalid_probe_scheme`, `missing_probe_command`, `invalid_probe_timing` |
| `mutation.resourceAllowed` | — | `group`, `version`, `resource` | `{allowed: true}` or `{allowed: false, reason}`; reasons: `controller_managed`, `shared_infrastructure`, `tenant_level`, `privilege` |
| `mutation.reconcileIdentity` | — | `resource: {group, version, resource}`, `kind`, `namespace`, `name`, `body` (the raw apply document) | `{ok: true}` or `{error}`: `missing_api_version_or_kind`, `api_version_mismatch`, `kind_mismatch`, `name_mismatch`, `namespace_mismatch` |
| `mutation.validateHostname` | — | `hostname` | `{ok: true}` or `{error}`: `hostname_required`, `invalid_hostname` |
| `mutation.routeName` | — | `workload`, `hostname` | the HTTPRoute name, a string |
| `mutation.diff` | before and after, in that order; a single object is a creation | — | `[{path, before?, after?}]` sorted by path; server-maintained fields and `status` omitted; Secret `data`/`stringData` values shown as `(hidden)` |
| `mutation.plan` | objects of one namespace (workloads, Pods, ReplicaSets, Services, ConfigMaps, Secrets without values, PersistentVolumeClaims, Ingresses, `HTTPRoute`s, and any object a YAML edit or a deletion names) | `request: {changes}` (`zeabur_plan::PlanRequest`); `reloader?` (bool: whether Stakater Reloader runs; absent: it could not be read); `gateways?: [Gateway]` (Gateway objects of every namespace, of which the plan sees the listeners that accept an `HTTPRoute` from the namespace; `null`: they could not be listed; absent: none); `namespaceLabels?` (the namespace's labels, for listeners that select namespaces); `now?` (RFC 3339, default `2026-10-15T00:00:00Z`); `releases?: [[{kind, name}, [Release]]]` (for `rollback`); `storageClasses?: [{name, allowVolumeExpansion?, default?}]` (`null`: they could not be listed); `secretValues?: {name: {key: plain text}}` (the values the person could read, for a Secret's YAML edit); `reclaimPolicies?: {volume: policy}` (the PersistentVolumes the person could read, for `delete`); `kinds?: [{group, kind, plural, namespaced}]` (what discovery serves, for `create`; absent: only `CREATABLE`); `unlisted?: [{group, version, resource}]` (the resources that could not be listed for what Zeabur made for a database; the input's objects labelled `zeabur.com/database` are what it made, and its objects of a database kind are the project's databases) | `{objects: [{target: {apiVersion, kind, plural, name}, before?, after? (absent for a deletion), changes: [{path, before?, after?}], owners: [{path, managers}], resourceVersion?, write}], impact: [{kind, name}], warnings: [{code, …}]}`; `write` is `{type: "patch", operations}` (RFC 6902, first testing `/metadata/generation`, or `/metadata/resourceVersion` for an object without one; a form's change then tests every value it replaces or removes, a YAML edit tests each metadata field it changes (labels, annotations, finalizers) when the generation pins the object, and a Secret's key changes and YAML edits set values as `stringData`) for an existing object, or `{type: "mergePatch", body}` (RFC 7386, `{stringData}` the apply fills in, no precondition) for a copy of S3 keys, or `{type: "create", body}` (`POST`) for a new one, or `{type: "delete", uid?, resourceVersion}` (`DELETE`, background propagation, those preconditions); or `{error}`: `no_changes`, `unknown_workload`, `unknown_container`, `container_required`, `unknown_env_var`, `not_restartable`, `managed_by_helm`, `managed_by_argo_cd`, `managed_by_flux`, `field_managed_by_tool`, `unknown_object`, `secret_not_read`, `secret_changed_twice`, `invalid_key`, `key_in_binary_data`, `unknown_key`, `no_service`, `domain_exists`, `route_matches_every_host`, `feature_unsupported`, `gateway_refuses_route`, `listener_hostname_mismatch`, `in_maintenance`, `not_in_maintenance`, `weighted_backends`, `redirecting`, `too_many_rules`, `unknown_route`, `unknown_host`, `last_hostname`, `not_rollbackable`, `unknown_revision`, `already_current`, `unknown_claim`, `invalid_quantity`, `size_not_larger`, `expansion_not_allowed`, `stateful_set_volumes_fixed`, `volume_name_in_use`, `duplicate_object`, `unknown_storage_class`, `unknown_mount`, `unknown_probe`, `not_scalable`, `invalid_replicas`, `not_reloadable`, `not_updatable`, `invalid_window`, `policy_not_allowed`, `unchanged`, `unknown_build`, `invalid_path`, `unsupported_env_source`, `too_many_variables`, `unknown_resource`, `invalid_yaml`, `string_data`, `other_namespace`, `owned_by_controller`, `changed_since`, `deleted_and_changed`, the reasons of `mutation.resourceAllowed`, and the codes of `mutation.validateEnv`, `mutation.validateHostname`, `mutation.validateStorage`, `mutation.probeConfig`, `mutation.reconcileIdentity` and `validate_resources` (`request_above_limit`) |
| `gaps.diagnose` | one workload, its pods (and a CronJob's Jobs), its Services, `HTTPRoutes` and Ingresses, `events.k8s.io/v1` Events, and other workloads that name it | `now` (RFC 3339; failures older than 10 minutes on a ready container do not count); `service?` (the workload diagnosed, when the input has several); `namespace?` (the input's namespace, default `demo`); `servicesReadable?` (bool, default `true`; `false`: the namespace's Services could not be listed, so the input has none); `workloadsReadable?` (bool, default `true`; `false`: a kind of workload or the pods could not be listed) | `[Diagnosis]` sorted by kind then container: `{kind: crashLoop \| runFailed \| outOfMemory \| imagePull \| probeFailure \| unreachable \| quotaBlocked \| unschedulable \| configMissing \| unexplained, container?, pods, cause: {key, params}, why: {key, params}, fix: {key, params}, evidence: [Origin], lastSeenAt?, fault: {layer: code \| configuration \| cluster \| component \| upstream \| zeabur \| unknown, component?, fixer: you \| clusterAdmin \| componentOwner}, remedy: readLogs \| readEvents \| setMemory \| setRequests \| setReplicas \| setHealthChecks \| setNetworking \| setVariables \| setStorage \| setSecurity \| editObject, consequence?}`; `consequence` is `true` when it only follows from another failure of the service; `container` is absent for what is about the service as a whole; an evidence `Origin` may carry the `value` read at its field; keys are stable sentence ids, never prose |
| `gaps.rules` | objects of one namespace, `HTTPRoute`s among them | `rules` (ids to run), `retiredIngressClasses?` (strings), `gateways?: [{namespace, name}]` (the Gateways of every namespace; `null`: they could not be listed; absent: none), `servicesReadable?` (bool, default `true`; `false`: the namespace's Services could not be listed, so the input has none) | `[Gap]`, warnings first, then by rule and subject: `{rule, severity: warning \| advice, subject: Origin, service?, message: {key, params}, fix: {kind: plan \| install \| snippet, id, params}, citations: [{title, url}]}` |
| `gaps.snippets` | objects of one namespace | `gateways?: [{namespace, name}]` | every built-in rule's finding as `[{rule, fix, snippet}]`: the YAML fragment that fixes it, or `null` |

The value shapes (`EnvVar`, `ImportedEnv`, `Mount`, …) are those of `zeabur-model`. `EnvVar.source.kind`
is one of `Literal`, `Secret`, `ConfigMap`, `PodField`, `ResourceField`, `File` (`valueFrom.fileKeyRef`).
`ImportedEnv.keyCount` is absent when the count is unknown (a missing object, or a Secret whose
count was not read). Every projected item also has an `origin`: the object and field path where
it is declared, with keyed lists addressed by key
(`spec.template.spec.containers[name=app].env[name=X]`) and atomic lists by index (`envFrom[0]`).

Mutation operations use the field manager `zeabur`. A `mutation.diff` shows Secret values as
`(hidden)`.

One input cannot exist in a real cluster: `projection/mounts-dangling-mount-kept` has a
volumeMount without a volume, which kube-apiserver rejects. It stays because the projection must
never drop a mount silently, whatever it is given.

zeabur writes with one method, JSON Patch with `test` preconditions (and `POST` for a new
object), so the operator's server-side-apply rules (`mutation.ownedFields`,
`mutation.applyBody`) are not carried over.

## Running them

`zeabur-test-support` loads a crate's cases (`load!("<area>")`) and compares results with them. The
crates under test run the cases of their area; `zeabur-test-support`'s test checks that every
case parses and names a known operation.

`zeabur-plan`, `zeabur-graph`, `zeabur-gaps` and `zeabur-modules` run each case as a test of its
own (`datatest-stable`), so a failing or slow case is named in the test run. Each of their
operations reads `params` as a typed value: a misspelt, extra or wrongly typed parameter, nested
ones included, fails when the case loads. A parameter documented as optional has its documented
default, and every other parameter is required. `gateways` and `storageClasses` tell absent (none)
from `null` (could not be listed). The operations live in each crate's `tests/ops`, shared by the
case runner and the crate's tests of rejected parameters.
