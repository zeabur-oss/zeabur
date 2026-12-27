#!/usr/bin/env bash
# What an object in a project may not ask for (the chart's templates/project-rules.yaml), on a
# cluster with the chart: a Developer sends each object as a server-side dry run. An object that
# an administrator made keeps what it has, and the Developer can still change the rest.
# Run by scripts/e2e.sh; KUBECONFIG names the cluster.
#   scripts/e2e-project-rules.sh
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
project=zeabur-e2e-rules
developer=(--as=zeabur-e2e-developer --as-group=system:authenticated -n "$project")
trap 'kubectl delete namespace "$project" "$project-b" --wait=false --ignore-not-found >/dev/null' EXIT

kubectl create namespace "$project" >/dev/null
# Traefik reads `b-x` of the project like `x` of this one.
kubectl create namespace "$project-b" >/dev/null
kubectl label namespace "$project" zeabur.com/project=true >/dev/null
kubectl -n "$project" create rolebinding developer --clusterrole=zeabur-project-developer \
  --user=zeabur-e2e-developer >/dev/null

served() { kubectl get crd "$1" >/dev/null 2>&1; }

send() { # $1 = the object without its metadata, or with annotations in it
  jq --arg ns "$project" '.metadata = {name: "rule", namespace: $ns} + (.metadata // {})' <<<"$1" |
    kubectl "${developer[@]}" create --dry-run=server -f - 2>&1
}
refused() { # $1 = policy, $2 = object
  local out
  if out=$(send "$2"); then
    echo "error: the cluster accepted $2" >&2
    exit 1
  fi
  [[ "$out" == *"'$1'"* ]] || { echo "error: unexpected refusal of $2: $out" >&2; exit 1; }
}
accepted() { # $1 = object
  local out
  out=$(send "$1") || { echo "error: the cluster refused $1: $out" >&2; exit 1; }
}

service() { # $1 = spec, $2 = annotations
  jq -cn --argjson spec "$1" --argjson notes "${2:-null}" '{apiVersion: "v1", kind: "Service",
    metadata: {annotations: $notes}, spec: ({ports: [{port: 80}]} + $spec)}'
}
middleware() { jq -cn --argjson spec "$1" '{apiVersion: "traefik.io/v1alpha1", kind: "Middleware", spec: $spec}'; }
ingress() { # $1 = path, $2 = annotations
  jq -cn --arg path "$1" --argjson notes "${2:-null}" '{apiVersion: "networking.k8s.io/v1",
    kind: "Ingress", metadata: {annotations: $notes}, spec: {rules: [{host: "rules.localhost",
    http: {paths: [{path: $path, pathType: "ImplementationSpecific",
      backend: {service: {name: "web", port: {number: 80}}}}]}}]}}'
}
route() { # $1 = the rule
  jq -cn --argjson rule "$1" '{apiVersion: "gateway.networking.k8s.io/v1", kind: "HTTPRoute",
    spec: {hostnames: ["rules.localhost"], rules: [$rule]}}'
}
pod() { # $1 = priority class
  jq -cn --arg class "$1" '{securityContext: {}, priorityClassName: $class,
    containers: [{name: "app", image: "docker.io/traefik/whoami:v1.10"}]}'
}

# A new policy takes a moment to reach the API server's admission.
for _ in $(seq 1 60); do
  out=$(send "$(service '{"externalIPs": ["192.0.2.1"]}')") || break
  sleep 1
done

rule=zeabur-project-services
refused $rule "$(service '{"externalIPs": ["192.0.2.1"]}')"
for port in 22 2379 6443 9345 10250; do
  refused $rule "$(service "{\"type\": \"LoadBalancer\", \"ports\": [{\"port\": $port}]}")"
done
refused $rule "$(service '{}' '{"svccontroller.k3s.cattle.io/tolerations": "[]"}')"
refused $rule "$(service '{}' '{"traefik.ingress.kubernetes.io/service.serversTransport": "other-x@kubernetescrd"}')"
accepted "$(service '{"type": "LoadBalancer", "ports": [{"port": 5432}]}')"
accepted "$(service '{"ports": [{"port": 6443}]}')"
accepted "$(service '{}' "{\"traefik.ingress.kubernetes.io/service.serverstransport\": \"$project-x@kubernetescrd\"}")"

if served middlewares.traefik.io; then
  rule=zeabur-project-middlewares
  refused $rule "$(middleware '{"plugin": {"any": {"key": "value"}}}')"
  refused $rule "$(middleware '{"forwardAuth": {"address": "http://web.other.svc"}}')"
  refused $rule "$(middleware '{"rateLimit": {"average": 1, "redis": {"endpoints": ["web.other.svc:80"]}}}')"
  refused $rule "$(middleware '{"chain": {"middlewares": [{"name": "other-x@kubernetescrd"}]}}')"
  refused $rule "$(middleware '{"chain": {"middlewares": [{"name": "x", "namespace": "other"}]}}')"
  refused $rule "$(middleware '{"errors": {"status": ["500"], "query": "/", "service": {"name": "api@internal", "kind": "TraefikService"}}}')"
  refused $rule "$(middleware '{"errors": {"status": ["500"], "query": "/", "service": {"name": "web", "namespace": "other", "port": 80}}}')"
  refused $rule "$(middleware '{"errors": {"status": ["500"], "query": "/", "service": {"name": "web", "port": 80, "middlewares": [{"name": "other-x@kubernetescrd"}]}}}')"
  accepted "$(middleware '{"redirectRegex": {"regex": "^http://a", "replacement": "http://b"}}')"
  accepted "$(middleware '{"basicAuth": {"secret": "users"}}')"
  accepted "$(middleware '{"ipAllowList": {"sourceRange": ["192.0.2.0/24"]}}')"
  accepted "$(middleware '{"rateLimit": {"average": 100}}')"
  accepted "$(middleware '{"chain": {"middlewares": [{"name": "x"}]}}')"
  accepted "$(middleware '{"errors": {"status": ["500"], "query": "/", "service": {"name": "web", "port": 80}}}')"
fi

traefik=traefik.ingress.kubernetes.io
refused zeabur-project-routes "$(ingress / "{\"$traefik/router.middlewares\": \"$project-x@kubernetescrd, other-x@kubernetescrd\"}")"
refused zeabur-project-routes "$(ingress / "{\"$traefik/router.Middlewares\": \"other-x@kubernetescrd\"}")"
refused zeabur-project-routes "$(ingress / "{\"$traefik/router.tls.options\": \"other-x@kubernetescrd\"}")"
refused zeabur-system-hosts "$(ingress '/a`b')"
refused zeabur-system-hosts "$(ingress '/a"b')"
refused zeabur-system-hosts "$(ingress / "{\"$traefik/router.pathmatcher\": \"Host\"}")"
refused zeabur-system-hosts "$(ingress / '{"cert-manager.io/alt-names": "rules.localhost, zeabur.localhost"}')"
refused zeabur-system-hosts "$(ingress / '{"cert-manager.io/common-name": "zeabur.localhost"}')"
accepted "$(ingress /api "{\"$traefik/router.middlewares\": \"$project-x@kubernetescrd,$project-y@kubernetescrd\",
  \"$traefik/router.pathmatcher\": \"Path\", \"cert-manager.io/alt-names\": \"www.rules.localhost\"}")"
if served httproutes.gateway.networking.k8s.io; then
  refused zeabur-project-routes "$(route '{"backendRefs": [{"group": "traefik.io", "kind": "TraefikService", "name": "api@internal"}]}')"
  refused zeabur-system-hosts "$(route '{"matches": [{"headers": [{"name": "a", "value": "b`c"}]}]}')"
  accepted "$(route '{"matches": [{"path": {"value": "/api"}}], "backendRefs": [{"name": "web", "port": 80}]}')"
fi

rule=zeabur-project-names
named() { jq -c --arg name "$1" '.metadata.name = $name' <<<"$2"; }
to() { jq -c --arg name "$1" '.spec.rules[0].http.paths[0].backend.service.name = $name' <<<"$(ingress /)"; }
refused $rule "$(ingress / "{\"$traefik/router.middlewares\": \"$project-x@kubernetescrd, $project-b-x@kubernetescrd\"}")"
refused $rule "$(service '{}' "{\"$traefik/service.serverstransport\": \"$project-b-x@kubernetescrd\"}")"
refused $rule "$(to b-web)"
accepted "$(to bweb)"
if served middlewares.traefik.io; then
  refused $rule "$(named b-x "$(middleware '{"compress": {}}')")"
  refused $rule "$(named b.x "$(middleware '{"compress": {}}')")"
  accepted "$(named bx "$(middleware '{"compress": {}}')")"
fi
if served httproutes.gateway.networking.k8s.io; then
  refused $rule "$(route '{"backendRefs": [{"name": "b-web", "port": 80}]}')"
fi

rule=zeabur-project-pods
template="{\"template\": {\"metadata\": {\"labels\": {\"app\": \"rule\"}}, \"spec\": $(pod system-node-critical)}}"
refused $rule "{\"apiVersion\": \"v1\", \"kind\": \"Pod\", \"spec\": $(pod system-cluster-critical)}"
refused $rule "$(jq -c '{apiVersion: "apps/v1", kind: "Deployment", spec: (. + {selector: {matchLabels: {app: "rule"}}})}' <<<"$template")"
refused $rule "$(jq -c '{apiVersion: "batch/v1", kind: "CronJob", spec: {schedule: "@daily", jobTemplate: {spec: {
  template: {spec: (.template.spec + {restartPolicy: "Never"})}}}}}' <<<"$template")"
accepted "{\"apiVersion\": \"v1\", \"kind\": \"Pod\", \"spec\": $(jq -c 'del(.priorityClassName)' <<<"$(pod x)")}"

if served buckets.seaweed.seaweedfs.com; then
  bucket() { jq -cn --argjson ref "$1" '{apiVersion: "seaweed.seaweedfs.com/v1", kind: "Bucket", spec: ({name: "files"} + $ref)}'; }
  refused zeabur-project-object-storage "$(bucket '{"seaweedRef": {"name": "files", "namespace": "other"}}')"
  accepted "$(bucket '{"seaweedRef": {"name": "files"}}')"
fi

# An administrator may, and what is there already stays.
jq --arg ns "$project" '.metadata = {name: "old", namespace: $ns}' \
  <<<"$(service '{"externalIPs": ["192.0.2.1"]}')" | kubectl apply -f - >/dev/null
jq --arg ns "$project" '.metadata = {name: "old", namespace: $ns}' <<<"$(to b-web)" | kubectl apply -f - >/dev/null
keys=$(mktemp -d)
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=e2e -addext subjectAltName=DNS:zeabur.localhost \
  -keyout "$keys/tls.key" -out "$keys/tls.crt" 2>/dev/null
kubectl -n "$project" create secret tls old --cert="$keys/tls.crt" --key="$keys/tls.key" >/dev/null
rm -r "$keys"
"$root/target/debug/zeaburctl" doctor --output json >"${TMPDIR:-/tmp}/project-rules.json" || true
jq -e --arg service "Service $project/old has externalIPs" --arg ingress "Ingress $project/old leads to the Service b-web" \
  --arg secret "Secret $project/old has a certificate" \
  '.checks[] | select(.name == "project-rules") | .status == "warning"
    and (.findings | index($service) and any(startswith($ingress)) and any(startswith($secret)) and all(contains("could not read") | not))' \
  "${TMPDIR:-/tmp}/project-rules.json" >/dev/null || {
  echo "error: zeaburctl doctor doesn't name the older Service, Ingress and certificate" >&2
  cat "${TMPDIR:-/tmp}/project-rules.json" >&2
  exit 1
}
kubectl "${developer[@]}" label service,ingress old zeabur.com/e2e=kept >/dev/null
kubectl "${developer[@]}" patch service old --type=merge -p '{"spec": {"ports": [{"port": 81}]}}' >/dev/null
if out=$(kubectl "${developer[@]}" patch service old --type=merge \
  -p '{"spec": {"externalIPs": ["192.0.2.1", "192.0.2.2"]}}' 2>&1); then
  echo "error: a Developer added an external IP to a Service that has one" >&2
  exit 1
fi
[[ "$out" == *zeabur-project-services* ]] || { echo "error: unexpected refusal: $out" >&2; exit 1; }
kubectl "${developer[@]}" patch service old --type=merge -p '{"spec": {"externalIPs": null}}' >/dev/null

echo "project rules: an object in a project reaches only its project"
