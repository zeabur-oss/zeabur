#!/usr/bin/env bash
# What route writes cost on each route backend (docs/internal/route-cost.md). Run inside
# `nix develop` on Linux, on the bare dev cluster:
#   nix run .#dev-cluster -- up --profile bare && scripts/route-cost.sh
# It turns on Traefik's Gateway API provider, then prints one markdown table.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
export KUBECONFIG="${KUBECONFIG:-$root/target/dev-cluster/kubeconfig}"

# k3s installs Traefik from its bundled chart and merges a HelmChartConfig into the values
# (https://docs.k3s.io/networking/networking-services#traefik-ingress-controller).
kubectl apply -f - >/dev/null <<'EOF'
apiVersion: helm.cattle.io/v1
kind: HelmChartConfig
metadata:
  name: traefik
  namespace: kube-system
spec:
  valuesContent: |-
    providers:
      kubernetesGateway:
        enabled: true
EOF
# Traefik accepts its GatewayClass once it runs with the provider.
kubectl wait --for=create gatewayclass/traefik --timeout=300s >/dev/null
kubectl wait --for=condition=Accepted gatewayclass/traefik --timeout=300s >/dev/null
kubectl -n kube-system rollout status deployment/traefik --timeout=300s >/dev/null

# servicelb gives Traefik's Service the node's address, which this machine reaches.
address="$(kubectl -n kube-system get service traefik \
  -o jsonpath='{.status.loadBalancer.ingress[0].ip}')"
export ROUTE_COST_TRAEFIK="$address:80"

cargo test -p zeabur-api --release --test route_cost -- --ignored --nocapture 2>&1 | grep '^|'
