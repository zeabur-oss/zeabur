#!/usr/bin/env bash
# Lists `proxy.*` in the Helm values of Zeabur OSS, which v0.4.0 no longer has. It changes nothing.
set -euo pipefail

release=$(helm list -n zeabur --filter '^zeabur$' --short)
if [[ -z "$release" ]]; then
  echo "Proxy values: Helm has no release zeabur here. If Flux or Argo CD runs it, look for proxy in its values."
  exit
fi
proxy=$(helm get values zeabur -n zeabur -o yaml | sed -n '/^proxy:/,/^[^ ]/{/^proxy:/p;/^ /p;}')
if [[ -z "$proxy" ]]; then
  echo "Proxy values: nothing to do."
  exit
fi
echo "Proxy values: these are no longer used:"
echo "$proxy"
echo "Remove proxy from your values file, or add --set proxy=null to the helm upgrade command."
if grep -qE '^ +url: .' <<<"$proxy"; then
  echo "If the url is your own VictoriaLogs, set logsStore.service to namespace/name:port."
fi
