# zeabur-proxy

Zeabur Proxy: lets a person read a shared backend's data for one namespace, as far as their own
Kubernetes RBAC rights reach. The backends are VictoriaLogs (log history, `/logs/`, and the requests
Traefik logged, `/requests/`) and VictoriaMetrics (usage history, `/metrics/`). Zeabur OSS calls it with the person's token; browsers
never reach it.

## A request

1. Only `Authorization: Bearer` is read; no cookie, no other header.
2. The path prefix picks the backend module (`/logs/`, `/requests/`, `/metrics/`); none: 404.
3. The module parses the request once into a fixed query: method, path and parameters must be on
   its lists, `namespace` exactly once and a DNS label; otherwise 400.
4. A `SelfSubjectAccessReview` with the person's token asks for `get` on the resource (`logs`,
   `metrics`) in the group `proxy.zeabur.com` in that namespace. No: 403. kube-apiserver failing
   or slow: 503, never let through. Answers are reused for 10 s, keyed by a hash of the token, the
   namespace and the resource.
5. The backend's request is rebuilt from the parsed query alone, with the namespace filter
   (VictoriaLogs' `extra_stream_filters`, VictoriaMetrics' `extra_label=namespace=<namespace>`)
   and the module's limits. The original query string and headers are never sent on. A filter
   parameter in the request is refused, not merged.
6. The answer is streamed back within a size and one deadline for the whole exchange, the access
   review included, with only `Content-Type` of its headers.
7. One audit line: user, namespace, backend, path, decision, duration and bytes; never the token,
   the query or the data.

Types hold this order: a `Namespace` only comes from its validator, a `Grant` only from the
access review, and a backend module builds its request only from an `Authorized` query, which only
a query and a grant for the same namespace and resource make. The rules (`rules`, `logs`,
`requests`, `metrics`) do no I/O.

The requests module lists the requests to Services of the namespace and counts them by status code.
They are lines of Traefik's Pods, which log every project's requests in one stream. A person's
LogsQL could leave the namespace there: `stream_context` returns the lines around a match, and
`extra_filters` does not hold it back. So the module takes values (`services`, `status`, `search`,
`slowerThan`) and writes the LogsQL itself, with the search text quoted. It asks for the right on
`logs`: who may read a project's logs may read its requests.

The metrics module serves the Prometheus query, range query, series, label names and label values
APIs, the ones VictoriaMetrics applies `extra_label` to. Export, federate, TSDB status, metadata
and the vmalert APIs are refused.

The namespace's name is the boundary, as in Kubernetes RBAC: a namespace recreated under the same
name shows the earlier one's logs and usage until the backends' retention drops them.

## Deployment

The Zeabur OSS chart installs it with `proxy.enabled` (`deploy/chart/zeabur`). Its pod mounts no
service account token: the proxy can only ask as the person. Zeabur OSS reaches it over TLS; the
chart makes a CA and a certificate, or takes a Secret (for example from cert-manager), and the
proxy reads a renewed certificate without a restart.

## Place in the workspace

Level 1. It runs as its own component, so it may depend on no workspace crate
(`[workspace.metadata.isolated]`, checked by `zeabur-oss-levels`), and it
talks to kube-apiserver with kube-rs directly rather than through `zeabur-kube`, keeping what it
trusts small. `zeabur-api` depends on it for the query of the request list, which it sends to
VictoriaLogs itself when there is no proxy. The parser has a fuzz target in `fuzz/` (`cargo fuzz run parse`).

## References

- VictoriaLogs, "Querying": extra filters.
  <https://docs.victoriametrics.com/victorialogs/querying/#extra-filters>
- VictoriaMetrics, "Prometheus querying API enhancements": `extra_label`.
  <https://docs.victoriametrics.com/victoriametrics/single-server-victoriametrics/#prometheus-querying-api-enhancements>
- Kubernetes, "Authorization": checking API access.
  <https://kubernetes.io/docs/reference/access-authn-authz/authorization/#checking-api-access>
- Kubernetes, "Using RBAC Authorization": aggregated ClusterRoles.
  <https://kubernetes.io/docs/reference/access-authn-authz/rbac/#aggregated-clusterroles>
- observatorium/opa-openshift: LokiStack's authorization with `loki.grafana.com`.
  <https://github.com/observatorium/opa-openshift>
- prometheus-community/prom-label-proxy: `--error-on-replace`.
  <https://github.com/prometheus-community/prom-label-proxy>
