#!/usr/bin/env bash
# Keeps the AI builder. Zeabur Builder 0.4 no longer makes it from its settings, and Helm would
# delete the one you have. Run it before the update of Zeabur Builder. Helm's marks go too:
# with them, Zeabur OSS leaves the AI builder's settings to Helm.
# Without an argument, it only reports. `apply` makes the change.
set -euo pipefail
[[ "${1-apply}" == apply ]] || { echo "Usage: $0 [apply]" >&2; exit 2; }

kinds=$(kubectl get crd clusterbuilders.builder.zeabur.com helmchartconfigs.helm.cattle.io --ignore-not-found -o name)
helm_deletes=
in_settings=
if [[ "$kinds" == *clusterbuilders* ]]; then
  helm_deletes=$(kubectl get clusterbuilder agent --ignore-not-found -o go-template='
{{- with .metadata.annotations}}{{if index . "meta.helm.sh/release-name"}}yes{{end}}{{end}}')
fi
if [[ "$kinds" == *helmchartconfigs* ]]; then
  in_settings=$(kubectl -n kube-system get helmchartconfig builder --ignore-not-found -o jsonpath='{.spec.values.agent}')
fi
if [[ -z "$helm_deletes$in_settings" ]]; then
  echo "AI builder: nothing to do."
  exit
fi

[[ -z "$helm_deletes" ]] || echo "AI builder: Helm deletes it when Zeabur Builder is updated. This takes it away from Helm, so you can change it in Zeabur OSS."
[[ -z "$in_settings" ]] || echo "AI builder: the settings of Zeabur Builder still have agent. This removes it from there."
echo "The AI builder keeps its model and its API key."
if [[ $# -eq 0 ]]; then
  echo "To change it, run: bash $0 apply"
  exit
fi
read -r -p "Keep the AI builder and clean the settings? [y/N] " answer
[[ "$answer" == [yY]* ]] || { echo "Nothing changed."; exit; }
if [[ -n "$helm_deletes" ]]; then
  kubectl label clusterbuilder agent app.kubernetes.io/managed-by-
  kubectl annotate clusterbuilder agent --overwrite helm.sh/resource-policy=keep \
    meta.helm.sh/release-name- meta.helm.sh/release-namespace-
fi
if [[ -n "$in_settings" ]]; then
  kubectl -n kube-system patch helmchartconfig builder --type=merge --field-manager=zeabur-settings \
    -p '{"spec":{"failurePolicy":"retry","values":{"agent":null}}}'
else
  echo "If Flux, Argo CD or your own helm install runs Zeabur Builder, remove agent from its values there."
fi
