#!/usr/bin/env bash
# Runs the upgrade scripts on a K3s cluster with objects as v0.3 left them: a report changes nothing,
# `apply` changes them, and a second run finds nothing to do. A small chart stands in for Velero and
# Zeabur Builder. The caller sets KUBECONFIG to an empty cluster that is thrown away.
set -euo pipefail
cd "$(dirname "$0")"
scripts=$PWD
work=$(mktemp -d)
watcher=
trap '[[ -z "$watcher" ]] || kill "$watcher"; rm -rf "$work"' EXIT
cd "$work"

fail() { echo "FAIL: $1" >&2; exit 1; }
# says <text> <script> [apply]: the script succeeds and prints the text.
says() {
  local output
  output=$(bash "$scripts/$2" "${@:3}" <<<y) || fail "$2 stopped: $output"
  [[ "$output" == *"$1"* ]] || fail "$2 did not say \"$1\": $output"
}
is() { [[ "$1" == "$2" ]] || fail "expected \"$2\", got \"$1\""; }
changes() {
  says "run: bash" "$1"
  says "$2" "$1" apply
  says "nothing to do" "$1"
}

for script in "$scripts"/0*.sh; do
  [[ "$script" == */0005-* ]] || says "nothing to do" "${script##*/}"
done
says "Helm has no release" 0005-proxy-values.sh

kubectl create namespace zeabur-identity
kubectl -n zeabur-identity create configmap zeabur-identity-settings --from-literal=admin-aal3=true --from-literal=teams=single
changes 0001-admin-sign-in.sh patched
is "$(kubectl -n zeabur-identity get configmap zeabur-identity-settings -o jsonpath='{.data}')" \
  '{"admin-sign-in":"device-bound-passkey","teams":"single"}'

kubectl create namespace shop
for name in api-public-8080 api-public-53-udp api-public-web; do
  kubectl -n shop create service loadbalancer "$name" --tcp=18080:80
  kubectl -n shop label service "$name" app.kubernetes.io/name=store --overwrite
done
changes 0002-old-public-ports.sh labeled
is "$(kubectl get services -A -l zeabur.com/service=store -o jsonpath='{.items[*].metadata.name}')" \
  "api-public-53-udp api-public-8080"

kubectl create namespace builder-system
kubectl -n builder-system create configmap github-app-installations \
  --from-literal=11='shop, deleted' --from-literal=12='shop/some-uid' --from-literal=13='*'
says "11: shop" 0006-github-projects.sh
[[ "$(bash "$scripts/0006-github-projects.sh")" != *deleted* ]] || fail "a deleted project is listed"
kubectl -n builder-system patch configmap github-app-installations --type=merge -p '{"data":{"11":"shop/some-uid"}}'
says "nothing to do" 0006-github-projects.sh

openssl req -x509 -newkey rsa:2048 -nodes -keyout key.pem -out cert.pem -subj /CN=shop.test 2>/dev/null
for name in old-cert used-cert; do
  kubectl -n shop create secret tls "$name" --cert=cert.pem --key=key.pem --dry-run=client -o yaml |
    kubectl apply --server-side --field-manager=zeabur -f -
done
kubectl -n shop create secret tls by-hand-cert --cert=cert.pem --key=key.pem
kubectl -n shop create ingress web --rule='shop.test/*=api:80,tls=used-cert'
says "kubectl -n shop delete secret old-cert" 0007-old-certificates.sh
[[ "$(bash "$scripts/0007-old-certificates.sh")" != *@(used|by-hand)-cert* ]] || fail "a certificate to keep is listed"
kubectl -n shop delete secret old-cert
says "nothing to do" 0007-old-certificates.sh

mkdir -p chart/templates
printf 'apiVersion: v2\nname: stand-in\nversion: 0.1.0\n' >chart/Chart.yaml
cat >chart/templates/objects.yaml <<'EOF'
{{- range (.Values.configuration | default dict).backupStorageLocation }}
apiVersion: velero.io/v1
kind: BackupStorageLocation
metadata:
  name: {{ .name }}
  annotations: {helm.sh/resource-policy: keep}
spec:
  provider: aws
  objectStorage: {bucket: {{ .bucket }}, caCertRef: {name: velero-ca, key: ca.crt}}
  config: {customerKeyEncryptionSecret: velero-backup-key/key}
{{- end }}
{{- with .Values.agent }}
apiVersion: builder.zeabur.com/v1alpha1
kind: ClusterBuilder
metadata: {name: agent}
spec: {type: agent, model: {{ .model }}}
{{- end }}
EOF
crd() {
  kubectl apply -f - <<EOF
apiVersion: apiextensions.k8s.io/v1
kind: CustomResourceDefinition
metadata: {name: $2.$1}
spec:
  group: $1
  scope: $5
  names: {plural: $2, singular: $3, kind: $4}
  versions:
    - name: $6
      served: true
      storage: true
      schema: {openAPIV3Schema: {type: object, x-kubernetes-preserve-unknown-fields: true}}
EOF
  kubectl wait --for=condition=Established "crd/$2.$1" --timeout=60s
}
crd velero.io backupstoragelocations backupstoragelocation BackupStorageLocation Namespaced v1
crd velero.io backups backup Backup Namespaced v1
crd builder.zeabur.com clusterbuilders clusterbuilder ClusterBuilder Cluster v1alpha1
crd postgresql.cnpg.io clusters cluster Cluster Namespaced v1
# deployed <project> <install>: a template with edited YAML, as v0.3.15 deployed it.
deployed() {
  local manager
  kubectl create namespace "$1"
  for manager in zeabur-catalog zeabur; do
    jq --arg project "$1" --arg install "$2" --arg manager "$manager" '{apiVersion: "v1", kind: "List",
      items: [.[$install][$manager][] | .metadata.namespace = $project]}' \
      "$scripts/../../../crates/zeabur-api/tests/kubernetes/v0.3.15-templates.json" |
      kubectl apply --server-side --field-manager="$manager" -f -
  done
}
specs() { kubectl -n "$1" get deployments,clusters.postgresql.cnpg.io,ingresses,services -o json | jq -cS '[.items[].spec]'; }
histories() { kubectl get configmaps,secrets -A -l templates.zeabur.com/release-index -o jsonpath='{.items[*].metadata.namespace}'; }
deployed news fields
deployed feeds list
# A policy that quotes a value stops the edits of one of them.
kubectl apply -f - <<'EOF_POLICY'
apiVersion: admissionregistration.k8s.io/v1
kind: ValidatingAdmissionPolicy
metadata: {name: no-edits}
spec:
  matchConstraints:
    resourceRules: [{apiGroups: [apps], apiVersions: [v1], resources: [deployments], operations: [UPDATE]}]
  validations: [{expression: "false", message: "no edits, such as made-up-value"}]
---
apiVersion: admissionregistration.k8s.io/v1
kind: ValidatingAdmissionPolicyBinding
metadata: {name: no-edits}
spec:
  policyName: no-edits
  validationActions: [Deny]
  matchResources: {namespaceSelector: {matchLabels: {kubernetes.io/metadata.name: feeds}}}
EOF_POLICY
# labels <wanted>: waits until the policy lets a change of the Deployment through, or not.
labels() {
  for _ in $(seq 60); do
    if kubectl -n feeds label deployment miniflux tried=yes --dry-run=server >/dev/null 2>&1; then
      [[ "$1" == no ]] || return 0
    else
      [[ "$1" == yes ]] || return 0
    fi
    sleep 1
  done
  fail "the policy does not answer $1"
}
labels no
news=$(specs news) feeds=$(specs feeds)
says "news miniflux: Deployment miniflux, Cluster miniflux-db" 0008-template-edits.sh
is "$(histories)" "feeds news feeds news"
! output=$(bash "$scripts/0008-template-edits.sh" apply <<<y 2>&1) || fail "a refused edit is not an error"
[[ "$output" == *"news miniflux: Deployment miniflux, Cluster miniflux-db. The history is deleted."* ]] || fail "$output"
[[ "$output" == *"couldn't keep the edits, so its history stays"* ]] || fail "$output"
[[ "$output" != *@(anna|made-up)* ]] || fail "a value is printed: $output"
is "$(histories)" "feeds feeds"
kubectl delete validatingadmissionpolicybinding,validatingadmissionpolicy no-edits
labels yes
# A deleted object with edits is named, and the others are kept all the same.
deployed gone fields
kubectl -n gone delete clusters.postgresql.cnpg.io miniflux-db
says "gone miniflux: Deployment miniflux (can't keep the edits of Cluster miniflux-db, which no longer exists)" 0008-template-edits.sh
# As if an earlier run stopped while it deleted the history.
kubectl -n feeds delete configmap -l templates.zeabur.com/release-index
changes 0008-template-edits.sh "feeds miniflux: Deployment miniflux. The history is deleted."
is "$(histories)" ""
is "$(kubectl -n gone get deployment miniflux -o jsonpath='{.metadata.annotations.example\.com/team}')" news
is "$(specs news)" "$news"
is "$(specs feeds)" "$feeds"
is "$(kubectl get deployments -A -o json | jq '[.items[] | select(.metadata.annotations["templates.zeabur.com/release"])] | length')" 0

helm package chart >/dev/null
content=$(base64 <stand-in-0.1.0.tgz | tr -d '\n')
# install <name> <namespace> <values>: as Zeabur OSS installs a component and keeps its settings.
install() {
  kubectl apply -f - <<EOF
apiVersion: helm.cattle.io/v1
kind: HelmChartConfig
metadata: {name: $1, namespace: kube-system}
spec: {values: $3}
---
apiVersion: helm.cattle.io/v1
kind: HelmChart
metadata: {name: $1, namespace: kube-system}
spec: {chartContent: $content, targetNamespace: $2}
EOF
}
# revision <name> <namespace> <number>: waits until Helm has deployed at least that revision.
revision() {
  for _ in $(seq 60); do
    [[ "$(timeout 20 helm list -n "$2" --filter "^$1$" -o json | jq -r '.[] | select(.status == "deployed") | .revision')" -ge "$3" ]] && return
    sleep 3
  done
  fail "Helm did not deploy revision $3 of $1"
}

install builder builder-system '{"agent":{"model":"some-model"},"other":"kept"}'
revision builder builder-system 1
changes 0004-ai-builder.sh annotated
revision builder builder-system 2
is "$(kubectl get clusterbuilder agent -o jsonpath='{.spec.model}')" some-model
# Helm's marks would keep Zeabur OSS from changing it.
is "$(kubectl get clusterbuilder agent -o jsonpath='{.metadata.labels}{.metadata.annotations}')" \
  '{"helm.sh/resource-policy":"keep"}'
is "$(kubectl -n kube-system get helmchartconfig builder -o jsonpath='{.spec.values}')" '{"other":"kept"}'

kubectl create namespace velero
kubectl -n velero create secret generic velero-credentials --from-literal=cloud=made-up-keys
kubectl -n velero create secret generic velero-ca --from-literal=ca.crt=made-up-ca
kubectl -n velero create secret generic velero-backup-key --from-literal=key=made-up-key-of-exactly-32-bytes!
install velero velero '{"configuration":{"backupStorageLocation":[{"name":"default","bucket":"backups"}]},"other":"kept"}'
revision velero velero 1
kubectl create namespace zeabur
kubectl -n zeabur create deployment zeabur --image=example.test/zeabur --replicas=0
kubectl -n zeabur label deployment zeabur app.kubernetes.io/version=0.3.15
says "not yet" 0003-velero-location.sh apply
kubectl -n kube-system annotate helmchart velero catalog.zeabur.com/inputs='{}'
kubectl -n kube-system patch helmchartconfig velero --type=merge -p '{"spec":{"values":{"configuration":null}}}'
says "update Velero once first" 0003-velero-location.sh apply
kubectl -n kube-system annotate helmchart velero catalog.zeabur.com/inputs-
kubectl -n kube-system patch helmchartconfig velero --type=merge \
  -p '{"spec":{"values":{"configuration":{"backupStorageLocation":[{"name":"default","bucket":"backups"}]}}}}'
kubectl -n zeabur label deployment zeabur app.kubernetes.io/version=0.4.0 --overwrite
says "run: bash" 0003-velero-location.sh
# As if an earlier run stopped right after its first change.
kubectl -n kube-system patch helmchartconfig velero --type=merge \
  -p '{"spec":{"failurePolicy":"retry","values":{"configuration":{"backupStorageLocation":[]}}}}'
# Velero's part: it looks at the bucket again.
while sleep 2; do
  kubectl -n velero patch backupstoragelocation default --type=merge \
    -p '{"status":{"phase":"Available","lastValidationTime":"'"$(date -u +%FT%TZ)"'"}}' >/dev/null 2>&1 || true
done &
watcher=$!
changes 0003-velero-location.sh "The location is moved"
is "$(kubectl -n velero get backupstoragelocation default -o jsonpath='{.spec.credential.name} {.spec.objectStorage.caCertRef.name} {.spec.objectStorage.bucket}')" \
  "zeabur-backup-credentials zeabur-backup-ca backups"
is "$(kubectl -n velero get secret zeabur-backup-credentials -o jsonpath='{.data.cloud}' | base64 --decode)" made-up-keys
[[ -s velero-before/location.yaml && -s velero-before/secrets.yaml ]] || fail "the location was not saved"

helm install zeabur chart -n zeabur --set proxy.enabled=true --set proxy.logs.url=http://logs.test --set other=kept >/dev/null
says "url: http://logs.test" 0005-proxy-values.sh
helm upgrade zeabur chart -n zeabur --reset-then-reuse-values --set proxy=null >/dev/null
says "nothing to do" 0005-proxy-values.sh
echo "upgrade scripts passed"
