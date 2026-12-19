# zeabur-graph

Turns a snapshot of Kubernetes objects into projects, services and the relations between them.

## Hides

The projection rules: how ownerReferences, selectors, env and volume references, backendRefs,
operator conventions and GitOps labels become "this Deployment, this Service and this Secret are
one service". Pure functions from a snapshot to a projection, tested entirely with the fixtures in
`fixtures/`.

## Place in the workspace

Level 2: may depend on `zeabur-model`. No I/O.

## Design

- **Pure functions of a [`Snapshot`].** Whoever reads the cluster builds the snapshot with the
  person's credential; everything here is computed from it and nothing else, so the same
  snapshot always gives the same projection and every rule is tested with fixtures.
- **Secret values are never read.** A snapshot's Secrets carry metadata and `type` only; a
  Secret's key count comes from `Snapshot::secret_key_counts`. The projection does not read
  `data` or `stringData` even when present (`tests/fixtures.rs` checks it).
- **Attribution: which workloads an object belongs to, for any kind.** One answer, from
  [`relations`]: the workloads that reference the object (`env` and `envFrom` of every
  container, volumes and projected volume sources, `imagePullSecrets`, the PVCs a StatefulSet's
  claim templates created, named `<template>-<set>-<ordinal>`), the workloads whose pod labels a
  Service's or `PodDisruptionBudget`'s selector matches, those of the Services an Ingress routes
  to, the workload a `HorizontalPodAutoscaler`'s `scaleTargetRef` names, and the first workload
  up the object's controller owner references ([`OwnerGraph`]). References count because a
  ConfigMap two Deployments import has no owner reference to either. One owner: `owned`;
  several: `shared`; none: `orphan`. Owners are sorted by kind then name. The project page
  reads this answer.
- **Plans read [`Evidence`].** The relations above and what live pods use, each with the field it
  is read from and where the pod's controller chain leads (`Unresolved` when an object of the
  chain was not read). Change impact and the objects a deletion offers come from it; the policy
  of each operation stays in `zeabur-plan`. A connection read from a variable's value is not
  evidence, so it cannot make an object a deletion candidate.
- **Who manages an object comes from controller owner references.** [`OwnerGraph`] walks them
  by UID to a root, with a StatefulSet's claims joined by their claim template's name, and an
  owner that was not read kept as a node. Its root says which database operator, if any, runs
  the object, so a database's claims are not taken for volumes of their own.
- **What is not a resource.** Service account token and Helm release Secrets, and the
  `kube-root-ca.crt` ConfigMap, are machinery.
- **Operator conventions decide grouping only through `zeabur-model`'s `adapters`.** A workload a
  database operator controls goes to `databases`, an operator's Deployment to `operators`, and
  the explicit group label wins over both.
- **Nothing is dropped.** A mount with no matching volume is shown as `Unknown`; a dangling
  reference still counts.
