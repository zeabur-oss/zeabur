#!/usr/bin/env bash
# Lists the Secrets of your own certificates that no Ingress uses and that Zeabur OSS made without
# a label, so it doesn't delete them with the domain. It changes nothing.
set -euo pipefail

# shellcheck disable=SC2016 # Go templates have variables of their own.
used=$(kubectl get ingresses -A -o go-template='
{{- range .items}}{{$namespace := .metadata.namespace}}{{range .spec.tls}}{{$namespace}} {{.secretName}}{{"\n"}}{{end}}{{end}}')
# Each line: namespace, Secret, the programs that wrote it.
secrets=$(kubectl get secrets -A --field-selector type=kubernetes.io/tls -l '!zeabur.com/service' -o go-template='
{{- range .items}}{{if not .metadata.ownerReferences}}
{{- .metadata.namespace}} {{.metadata.name}} {{range .metadata.managedFields}},{{.manager}}{{end}},{{"\n"}}
{{- end}}{{end}}')

found=
while read -r namespace secret managers; do
  [[ "$secret" == *-cert && "$managers" == *,zeabur,* ]] || continue
  ! grep -qxF "$namespace $secret" <<<"$used" || continue
  [[ -n "$found" ]] || echo "Old certificates: no Ingress uses these. To delete one, run its command:"
  found=yes
  echo "kubectl -n $namespace delete secret $secret"
done <<<"$secrets"
[[ -n "$found" ]] || echo "Old certificates: nothing to do."
