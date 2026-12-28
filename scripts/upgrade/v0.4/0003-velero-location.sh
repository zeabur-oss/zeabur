#!/usr/bin/env bash
# Moves Velero's storage location out of its settings to where the Backups page keeps it. Run it
# after the upgrade of Zeabur OSS and before the update of Velero. The backups stay in the bucket.
# Without an argument, it only reports. `apply` makes the change, and goes on where it stopped.
set -euo pipefail
[[ "${1-apply}" == apply ]] || { echo "Usage: $0 [apply]" >&2; exit 2; }
docs=https://oss.zeabur.com/docs/zeabur/upgrade/catalog-v4#velero

stop() { echo "Velero: $1" >&2; echo "See $docs" >&2; exit 1; }
velero() { kubectl -n velero "$@"; }
location() { velero get backupstoragelocation default --ignore-not-found -o jsonpath="$1"; }
in_settings() {
  kubectl -n kube-system get helmchartconfig velero --ignore-not-found -o jsonpath='{range .spec.values.configuration.backupStorageLocation[*]}{.name} {.bucket}{"\n"}{end}'
}
in_helm() {
  helm get all velero -n velero --template '{{with .Release.Config.configuration}}{{range .backupStorageLocation}}{{.name}} {{.bucket}}{{"\n"}}{{end}}{{end}}'
}
helm_status() { helm get all velero -n velero --template '{{.Release.Info.Status}}'; }
health() { location '{.status.phase} {.status.message}'; }
old_keys() { [[ -n "$exists" && ( -z "$secret" || "$secret" == velero-credentials ) ]]; }

chart=$(kubectl get crd helmcharts.helm.cattle.io --ignore-not-found -o name)
[[ -z "$chart" ]] || chart=$(kubectl -n kube-system get helmchart velero --ignore-not-found -o name)
if [[ -z "$chart" ]]; then
  echo "Velero: nothing to do. Zeabur OSS didn't install it here."
  exit
fi

version=$(kubectl -n zeabur get deployment zeabur --ignore-not-found -o jsonpath='{.metadata.labels.app\.kubernetes\.io/version}')
settings=$(in_settings)
release=$(in_helm)
exists=$(location '{.metadata.name}')
secret=$(location '{.spec.credential.name}')
if [[ -z "$settings$release" ]] && ! old_keys; then
  state=$(health)
  [[ -z "$exists" || "$state" == Available* ]] || stop "the location is moved, but Velero can't use it: $state"
  echo "Velero: nothing to do."
  exit
fi

[[ -n "$exists" ]] || stop "the settings name a storage location, but the cluster has none."
if [[ -n "$settings" ]]; then
  [[ "$settings" == "$release" && "$settings" == "default "* && "$settings" != *$'\n'* ]] ||
    stop "the location in the settings isn't the one that Helm installed."
elif [[ -n "$release" ]]; then
  # An earlier run emptied the settings, or an early v0.3 kept them on the HelmChart.
  early=$(kubectl -n kube-system get helmchart velero -o jsonpath='{.metadata.annotations.catalog\.zeabur\.com/inputs}')
  config=$(kubectl -n kube-system get helmchartconfig velero --ignore-not-found -o jsonpath='{.metadata.name}{.spec.valuesContent}')
  if [[ -n "$early" && "$version" == 0.[0-3].* ]]; then
    echo "Velero: not yet. Before you upgrade Zeabur OSS, update Velero once first in Cluster > Components."
    exit
  fi
  [[ -z "$early" && "$config" == velero ]] || stop "the location comes from outside the settings."
fi
if [[ "$version" == 0.[0-3].* ]]; then
  echo "Velero: not yet. Upgrade Zeabur OSS to v0.4.0 first (now $version), and don't update Velero before this script."
  exit
fi

echo "Velero: the storage location is still in the settings or uses the old Secrets."
echo "This saves the location and its Secrets in the folder velero-before, takes the location out of"
echo "the settings, copies its keys and points it to the copies."
if [[ $# -eq 0 ]]; then
  echo "To change it, run: bash $0 apply"
  exit
fi

if [[ "$(location '{.spec.config.customerKeyEncryptionSecret}')" == velero-backup-key/key ]]; then
  length=$(velero get secret velero-backup-key --ignore-not-found -o go-template='{{len (index .data "key")}}')
  [[ "$length" == 44 ]] || stop "velero-backup-key isn't the key that the backups need."
fi
backups=$(velero get backups.velero.io -o jsonpath='{range .items[*]}{.metadata.name} {.status.phase}{"\n"}{end}')
running=$(grep -vE '^$| (Completed|PartiallyFailed|Failed|FailedValidation)$' <<<"$backups" || true)
if [[ -n "$running" ]]; then
  echo "Not yet. Run this again when these backups have ended:"
  echo "$running"
  exit
fi
read -r -p "Move the location? [y/N] " answer
[[ "$answer" == [yY]* ]] || { echo "Nothing changed."; exit; }

umask 077
mkdir -p velero-before
# Keeps the file of an earlier run, from before any change.
save() {
  local file=velero-before/$1
  [[ ! -e "$file" ]] || return 0
  kubectl "${@:2}" --ignore-not-found -o yaml >"$file.part"
  mv "$file.part" "$file"
}
save location.yaml -n velero get backupstoragelocation default
save settings.yaml -n kube-system get helmchartconfig velero
save secrets.yaml -n velero get secret velero-backup-key velero-credentials velero-ca

if [[ -n "$settings" ]]; then
  # Without failurePolicy, the cluster uninstalls Velero before it tries a failed run again.
  kubectl -n kube-system patch helmchartconfig velero --type=merge --field-manager=zeabur-settings \
    -p '{"spec":{"failurePolicy":"retry","values":{"configuration":{"backupStorageLocation":[]}}}}'
fi
echo "Waiting for Helm, up to 5 minutes."
for _ in $(seq 60); do
  [[ -z "$(in_helm)" && "$(helm_status)" == deployed ]] && break
  sleep 5
done
[[ -z "$(in_helm)" && "$(helm_status)" == deployed ]] ||
  stop "Helm hasn't finished. See why with: kubectl -n kube-system logs job/helm-install-velero --tail=30"
[[ -n "$(location '{.metadata.name}')" ]] ||
  stop "the location is gone. The backups are still in the bucket. Create it again from velero-before/location.yaml."

# The value of a key, still encoded, so that nothing prints it.
encoded() {
  velero get secret "$1" --ignore-not-found -o go-template="{{with .data}}{{with index . \"$2\"}}{{.}}{{end}}{{end}}"
}
# Writes a Secret with one key. The value goes through stdin and in no argument.
write() {
  kubectl apply --server-side --field-manager=zeabur -f - <<EOF
{"apiVersion":"v1","kind":"Secret","type":"Opaque","metadata":{"name":"$1","namespace":"velero"},"data":{"$2":"$3"}}
EOF
}
if old_keys; then
  keys=$(encoded velero-credentials cloud)
  [[ -n "$keys" ]] || stop "the Secret velero-credentials has no S3 keys."
  write zeabur-backup-credentials cloud "$keys"
  ca=null
  certificate=$(encoded velero-ca ca.crt)
  if [[ -n "$certificate" ]]; then
    write zeabur-backup-ca ca.crt "$certificate"
    ca='{"name":"zeabur-backup-ca","key":"ca.crt"}'
  fi
  checked=$(location '{.status.lastValidationTime}')
  velero patch backupstoragelocation default --type=merge -p '{"spec":{
    "credential":{"name":"zeabur-backup-credentials","key":"cloud"},
    "objectStorage":{"caCertRef":'"$ca"'}}}'
  echo "Waiting for Velero to look at the bucket, about a minute."
  for _ in $(seq 40); do
    [[ "$(location '{.status.lastValidationTime}')" != "$checked" ]] && break
    sleep 5
  done
  [[ "$(location '{.status.lastValidationTime}')" != "$checked" ]] ||
    stop "Velero hasn't looked at the bucket yet. Run this again in a minute."
fi
state=$(health)
[[ "$state" == Available* ]] || stop "Velero can't use the bucket: $state"
echo "The location is moved. Now update Velero, make a backup and delete the old Secrets: $docs"
echo "velero-before/secrets.yaml holds the key of every backup. Keep a copy outside the cluster."
