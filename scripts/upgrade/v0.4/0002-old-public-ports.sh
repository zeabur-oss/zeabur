#!/usr/bin/env bash
# Brings back "Close" for the ports opened to the internet before v0.3.14. Their Services name the
# workload in `app.kubernetes.io/name`, and Zeabur OSS now reads `zeabur.com/service`.
# Without an argument, it only reports. `apply` makes the change.
set -euo pipefail
[[ "${1-apply}" == apply ]] || { echo "Usage: $0 [apply]" >&2; exit 2; }

# Each line: namespace, Service, workload.
services=$(kubectl get services -A -l 'app.kubernetes.io/name,!zeabur.com/service' -o go-template='
{{- range .items}}{{if and (eq .spec.type "LoadBalancer") (eq (len .spec.ports) 1)}}
{{- .metadata.namespace}} {{.metadata.name}} {{index .metadata.labels "app.kubernetes.io/name"}}{{"\n"}}
{{- end}}{{end}}')
ports=$(grep -E '^[^ ]+ [^ ]+-public-[1-9][0-9]*(-udp|-sctp)? ' <<<"$services" || true)
if [[ -z "$ports" ]]; then
  echo "Old public ports: nothing to do."
  exit
fi

echo "Old public ports: these stay open and have no Close button (project, Service, workload):"
echo "$ports"
echo "This adds the label zeabur.com/service, which brings Close back. The ports stay open."
if [[ $# -eq 0 ]]; then
  echo "To change it, run: bash $0 apply"
  exit
fi
read -r -p "Add the label to all of them? [y/N] " answer
[[ "$answer" == [yY]* ]] || { echo "Nothing changed."; exit; }
while read -r namespace service workload; do
  kubectl -n "$namespace" label service "$service" "zeabur.com/service=$workload"
done <<<"$ports"
