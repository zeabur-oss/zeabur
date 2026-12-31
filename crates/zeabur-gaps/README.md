# zeabur-gaps

Finds what a project is missing (gaps) and explains why a workload is unhealthy (diagnoses), as
stable sentence keys with their values, so every client words them in its own language.

## Diagnoses

`diagnose` reads one projected service (its pods' container statuses and its containers), the
namespace's snapshot (workload conditions, pod templates and scheduling, the time of the read),
the project's events and its `HTTPRoutes`, and returns what fails: a crash loop, a failed Job
run, out of memory, an image that cannot be pulled, a failing probe, traffic that cannot reach
it, a Service that selects no pod, replicas without DNS names, a quota that blocks its pods, no
node with room, a missing Secret or ConfigMap, and, for a failing service nothing else explains,
the reason the cluster gave. Each has a cause, why (the
rule that applies), a fix and the evidence (status fields and events) it rests on, and a fault:
where the cause lies (the code, the configuration, the cluster, a component, an upstream
registry) and who can remove it (you, a cluster administrator, the component's owner). See the
`diagnose` module for the rules and their sources.

## Problems

`Causes` and `service_problems` turn those diagnoses, the cluster's components (an ingress controller, cert-manager,
cluster DNS, metrics-server, recognised by their labels) and its nodes into one list of what is
wrong: each cause once, with the services and domains it reaches. A diagnosis that a cause in the
cluster explains is not listed again, and services of a project that fail the same way are one
line. `rank` puts what stops a service first. See the `problem` module for what each cause reaches.

## Route traces

`trace` follows every way to a service, hop by hop: for each domain, DNS (answers the caller looked
up, which `Unresolved::conclude` adds last), the ingress controller's address and readiness, the certificate, the route's status; for
every address, the Service, its target port and the pods' readiness. Each hop is `ok`, `failed`
or `unknown` with what was expected and what was seen; `diagnoses` turns the first failed hop of
each address into a diagnosis. See the `trace` module for each hop's rule.

## Gap rules

A rule implements `Rule`: an id, the guidance it cites, and a check over the project and a few
facts about the cluster (`ClusterTraits`). `BUILTIN` holds the rules Zeabur OSS always runs. A
module finds its gaps from its own reads and passes them to `evaluate`, which sorts them with the
rest, so this crate never depends on a module.

A rule is about something that a person loses or that does not work. A setting that is only missing
is on the page of that setting, and what `diagnose` says about a service is not said here again. A
fix names where the gap is closed and holds no value.

| Rule | Finds |
|---|---|
| `ephemeral-data` | an official database image whose data directory is on no persistent volume |
| `dangling-route` | an Ingress or HTTPRoute without its Service, port, Gateway or parent, or that its Gateway refuses while no service has that as a problem |
| `service-selector` | a Service whose selector matches no workload of the project, when no workload has its name |
| `hpa-metric` | an autoscaler that cannot read what it scales by |
| `paused-rollout` | a paused Deployment with a change that is not rolled out |
| `claim-lost` | a claim whose volume is gone |

Each rule names its sources in `citations`. Missing-object checks depend on read access. A missing
Pod alone does not prove a selector wrong: a matching template still counts at zero replicas.

## Words

The sentences carry a key and parameters only; the web writes them, in `web/src/i18n/server/`.
`docs/internal/wording.md` describes how to change them.

## Hides

The rule set and the sentences. Each rule cites the guidance it rests on and has a test; the
cases in this crate's `fixtures/gaps/` run against both.

## Place in the workspace

Level 3: may depend on `zeabur-model` and `zeabur-graph`.
