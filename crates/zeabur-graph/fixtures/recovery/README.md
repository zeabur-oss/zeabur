# Service recovery corpus

Synthetic namespaces with hand-written answers: which objects make up each service, how each
workload is related to each object, which objects are shared or orphans, and which workloads call
which. The `recovery-bench` example scores the projection and two simpler methods against them:

```sh
cargo run -p zeabur-graph --example recovery-bench
```

`tests/coverage.rs` asks whether an object is placed under some service. This corpus asks whether
it is placed under the right one.

## A case

One file per case; the file name is the case ID.

- `objects`: the objects of one namespace, as a reader with the person's rights would list them.
  An object the person may not read is left out.
- `expected.services`: every workload, with the objects that belong to it alone.
- `expected.shared`: objects that belong to two or more workloads, with those workloads.
- `expected.orphans`: objects that belong to no workload.
- `expected.unknown`: objects whose answer the snapshot cannot decide. They are not scored.
- `expected.edges`: `<workload> <type> <object>`, one per relation Kubernetes declares.
- `expected.connections`: `<caller> <declared|inferred> <callee>`.

Every object other than a workload is in exactly one of `services`, `shared`, `orphans` and
`unknown`. An object belongs to a workload when an edge joins them.

## Labelling

Write the answer from the objects and the Kubernetes documentation, before you run the benchmark.
Never copy the projection's output. When the benchmark then disagrees with a label, change the
label only if the label is wrong by Kubernetes semantics, and say why in the case's `description`.

Edge types:

| Type | Kubernetes declares it with |
|---|---|
| `env` | `env[].valueFrom` or `envFrom` of a container |
| `volume` | a pod volume, also a projected volume source |
| `claim` | a StatefulSet claim template: the claim `<template>-<set>-<ordinal>`, ordinal a number |
| `pull-secret` | `imagePullSecrets` |
| `selector` | the selector of a Service or a `PodDisruptionBudget` matches the pod template's labels |
| `route` | an Ingress or `HTTPRoute` sends to a Service that selects the workload; an Ingress's TLS Secret |
| `scale` | a `HorizontalPodAutoscaler`'s `scaleTargetRef` |
| `owner` | the workload is the object's controller, directly or up the chain |
| `through-owner` | the object is controlled by one the workload uses through a type above, not by the workload's own controller |
| `controller` | the object is the workload's controller, such as a database custom resource |

A reference counts even when the object it names is not in the snapshot: the workload declares
it. Labels and names alone are not relations.

A connection is labelled where a person reading the manifests would conclude that one workload
calls another. It is `declared` when a reference field supports it (the caller reads the
credentials Secret the callee reads), and `inferred` when only text supports it (a URL in a
variable).

## Ambiguous and unreadable input

- An object whose controller is not in the snapshot, and that no workload references: `unknown`.
  The unread controller may belong to a workload.
- A Service or `PodDisruptionBudget` whose selector matches no readable workload, while the person
  may not list some workload kinds: `unknown`. When every workload kind is readable: `orphans`.
- An object the person may not read is not in `objects` and has no membership label. The edges to
  it are still labelled, since the workload declares them.
- A label or a name that suggests a workload is not evidence. Label by what the fields say.
- When two readings of the Kubernetes documentation give different answers, use `unknown` and
  write both readings in the `description`.
