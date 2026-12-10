# What route writes cost on each route backend

Every write on a domain's route goes through one route backend: a Traefik Ingress or a Gateway API
`HTTPRoute`. This page measures one fixed workload on both, at a baseline size and at ten times
that size. The numbers describe the run. No check compares them, and no pull request runs it.

## The workload

The test is `crates/zeabur-api/tests/route_cost.rs`; its header is the exact definition.

- A project of 6 web services (the six routes of the overview cost run's baseline), each a
  Deployment of one busybox `httpd` pod and a Service. The 10x layout has 60.
- Nine steps. Each step is one plan and one apply per service, sent one after another through the
  API as a person with a namespace role, as the domain page sends them:
  add a domain, add a second domain (it joins the route), redirect the second to the first, rename
  the first, basic auth on, basic auth off, an address limit on, remove the second domain, remove
  the last domain.
- A Gateway API route cannot take basic auth or an address limit. Those three steps are refused at
  the plan with `422` (the planner's `feature_unsupported`), and only the plan is timed.

## What it reports

For each backend, layout and step:

- **Plan** and **Apply**: the median time of one request.
- **Step wall time**: all the step's plans and applies, one after another.
- **Served after**: the time from the step's last apply until Traefik answers every hostname of
  the step as expected (200, a redirect, 401, 403 or 404), polled every 100 ms at Traefik's `web`
  entry point.
- **Cluster calls**: the semantic calls the API made (`Recording`). These are not HTTP requests:
  one call can send several.
- **Bytes allocated**, **Peak bytes** and **Allocations**: what the thread that drives the API
  allocated during the step. The API runs on a current-thread runtime, so its kube client runs on
  that thread too. kube-apiserver and Traefik are not counted.

## Run it

On a disposable Linux machine or VM (`zeabur-cluster-tests`), inside `nix develop`:

```sh
nix run .#dev-cluster -- up --profile bare
scripts/route-cost.sh
```

The script turns on Traefik's Gateway API provider with a `HelmChartConfig`, waits until Traefik
accepts the `traefik` GatewayClass, and prints one markdown table. The test runs in the test
profile: a release build must embed the web interface. Most of the time is kube-apiserver and
Traefik, not the API's own code.

## Results

Run on 2026-12-10 from commit `758f7d2da` plus this test, on a Parallels VM with 4 CPUs and
10 GB: the bare dev cluster (k3s v1.37.3-k3s1 in k3d, one node) with Traefik 3.7.19 and its Gateway
API provider, the test profile (not optimized). In a second run most medians were within a few milliseconds of
these; the 10x "add a domain" plan median was 95 ms there and 187 ms here.

| Backend | Layout | Step | Plans | Plan (median) | Apply (median) | Step wall time | Served after | Cluster calls | Bytes allocated | Peak bytes | Allocations |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Traefik Ingress | baseline (1x) | add a domain | 6 | 109 ms | 9 ms | 0.8 s | 1.6 s | 54 | 40420859 | 4997504 | 179697 |
| Traefik Ingress | baseline (1x) | add a second domain | 6 | 91 ms | 9 ms | 0.5 s | 1.4 s | 48 | 16850211 | 633611 | 108244 |
| Traefik Ingress | baseline (1x) | redirect | 6 | 87 ms | 13 ms | 0.6 s | 1.4 s | 72 | 22976128 | 826294 | 159801 |
| Traefik Ingress | baseline (1x) | rename a domain | 6 | 92 ms | 10 ms | 0.5 s | 1.4 s | 42 | 17292404 | 701534 | 113996 |
| Traefik Ingress | baseline (1x) | basic auth on | 6 | 214 ms | 18 ms | 1.4 s | 0.9 s | 90 | 25282668 | 802552 | 178113 |
| Traefik Ingress | baseline (1x) | basic auth off | 6 | 84 ms | 16 ms | 0.5 s | 1.1 s | 90 | 23791705 | 862657 | 162442 |
| Traefik Ingress | baseline (1x) | address limit on | 6 | 86 ms | 14 ms | 0.5 s | 1.9 s | 72 | 22931690 | 673499 | 159966 |
| Traefik Ingress | baseline (1x) | remove a domain | 6 | 91 ms | 9 ms | 0.5 s | 1.0 s | 42 | 17354391 | 639474 | 110981 |
| Traefik Ingress | baseline (1x) | remove the last domain | 6 | 91 ms | 8 ms | 0.5 s | 1.5 s | 42 | 13864849 | 590563 | 74823 |
| Traefik Ingress | baseline (1x) | all steps | 54 | | | 18.4 s | | | | | |
| Traefik Ingress | 10x | add a domain | 60 | 187 ms | 8 ms | 9.4 s | 1.0 s | 540 | 1131192125 | 12165063 | 5000084 |
| Traefik Ingress | 10x | add a second domain | 60 | 91 ms | 9 ms | 6.0 s | 2.1 s | 480 | 699359737 | 6015460 | 3686487 |
| Traefik Ingress | 10x | redirect | 60 | 88 ms | 13 ms | 6.1 s | 2.0 s | 720 | 770636240 | 6286059 | 4272063 |
| Traefik Ingress | 10x | rename a domain | 60 | 92 ms | 9 ms | 6.0 s | 1.8 s | 420 | 721334275 | 6071600 | 3833599 |
| Traefik Ingress | 10x | basic auth on | 60 | 248 ms | 17 ms | 15.9 s | 2.1 s | 900 | 823890109 | 6562895 | 4580372 |
| Traefik Ingress | 10x | basic auth off | 60 | 83 ms | 17 ms | 6.0 s | 1.9 s | 900 | 871426549 | 6751306 | 4951395 |
| Traefik Ingress | 10x | address limit on | 60 | 88 ms | 12 ms | 6.0 s | 2.0 s | 720 | 783026431 | 5970211 | 4295711 |
| Traefik Ingress | 10x | remove a domain | 60 | 92 ms | 8 ms | 6.0 s | 2.1 s | 420 | 730850124 | 6482618 | 3754798 |
| Traefik Ingress | 10x | remove the last domain | 60 | 93 ms | 8 ms | 6.0 s | 0.1 s | 420 | 664487289 | 6524618 | 3324062 |
| Traefik Ingress | 10x | all steps | 540 | | | 82.6 s | | | | | |
| Gateway API | baseline (1x) | add a domain | 6 | 107 ms | 9 ms | 0.8 s | 1.6 s | 54 | 41517201 | 5054331 | 192950 |
| Gateway API | baseline (1x) | add a second domain | 6 | 91 ms | 10 ms | 0.5 s | 1.4 s | 48 | 17622668 | 671619 | 126143 |
| Gateway API | baseline (1x) | redirect | 6 | 84 ms | 16 ms | 0.6 s | 1.5 s | 66 | 31925473 | 1082185 | 217422 |
| Gateway API | baseline (1x) | rename a domain | 6 | 90 ms | 10 ms | 0.5 s | 1.4 s | 42 | 20205417 | 969061 | 146664 |
| Gateway API | baseline (1x) | basic auth on | 6 | 11 ms | - | 0.1 s | refused | 12 | 12480837 | 920689 | 72435 |
| Gateway API | baseline (1x) | basic auth off | 6 | 10 ms | - | 0.1 s | refused | 12 | 12599491 | 911173 | 72262 |
| Gateway API | baseline (1x) | address limit on | 6 | 11 ms | - | 0.1 s | refused | 12 | 12571585 | 977427 | 72393 |
| Gateway API | baseline (1x) | remove a domain | 6 | 92 ms | 8 ms | 0.4 s | 1.3 s | 42 | 17345002 | 894747 | 108638 |
| Gateway API | baseline (1x) | remove the last domain | 6 | 93 ms | 7 ms | 0.5 s | 1.5 s | 42 | 14368675 | 675830 | 85586 |
| Gateway API | baseline (1x) | all steps | 54 | | | 12.3 s | | | | | |
| Gateway API | 10x | add a domain | 60 | 131 ms | 9 ms | 9.0 s | 1.4 s | 540 | 1277817308 | 12320042 | 6318833 |
| Gateway API | 10x | add a second domain | 60 | 92 ms | 9 ms | 6.0 s | 2.1 s | 480 | 853248201 | 6824462 | 5292843 |
| Gateway API | 10x | redirect | 60 | 135 ms | 14 ms | 8.9 s | 1.1 s | 660 | 1739157502 | 8978528 | 10188024 |
| Gateway API | 10x | rename a domain | 60 | 91 ms | 9 ms | 6.0 s | 2.0 s | 420 | 1118959962 | 9336081 | 7353840 |
| Gateway API | 10x | basic auth on | 60 | 54 ms | - | 3.3 s | refused | 120 | 1051731562 | 9902206 | 6607809 |
| Gateway API | 10x | basic auth off | 60 | 54 ms | - | 3.3 s | refused | 120 | 1053351526 | 9034285 | 6605738 |
| Gateway API | 10x | address limit on | 60 | 56 ms | - | 3.4 s | refused | 120 | 1051200346 | 8951389 | 6606754 |
| Gateway API | 10x | remove a domain | 60 | 94 ms | 7 ms | 6.0 s | 0.1 s | 420 | 1000297854 | 8768357 | 6234065 |
| Gateway API | 10x | remove the last domain | 60 | 93 ms | 7 ms | 6.0 s | 2.1 s | 420 | 727164188 | 6529882 | 4084623 |
| Gateway API | 10x | all steps | 540 | | | 60.9 s | | | | | |

What it shows:

- **Time per change does not grow with the project.** A plan takes about 90 ms and an apply about
  10 ms at both sizes and on both backends, so a step of 60 changes takes ten times as long as a
  step of 6. Basic auth plans take longer on Traefik (about 215 to 250 ms): the plan computes a
  bcrypt hash of the password, here in an unoptimized build.
- **Traefik serves every change within about 2 s** on both backends, at both sizes.
- **Memory per change grows with the project.** Each plan reads the whole project, so bytes
  allocated per change rise about 3 to 5 times on Traefik Ingress and 3 to 8 times on Gateway API from
  1x to 10x; a step of 60 changes allocates about 0.7 to 1.7 GB in total. Peak bytes stay at or
  below about 12 MB.
- **A refused change on Gateway API** costs a plan read (about 55 ms at 10x) and no apply.
- Cluster calls per change are the same at both sizes: 9 for an added domain, 15 for basic auth on
  Traefik, 2 for a refusal.
