#!/usr/bin/env bash
# Makes the scene `crashloop` on the current kubeconfig context (a VM's disposable cluster):
# `web` is released three times and rolled back to its first image, and `worker` exits at start,
# so it crash-loops. Then: cargo xtask capture-scene crashloop --description "...".
set -euo pipefail
ns=crashloop

kubectl create namespace "$ns" --dry-run=client -o yaml |
  kubectl label --local -f - zeabur.com/project=true -o yaml | kubectl apply -f - >/dev/null
kubectl -n "$ns" apply -f - >/dev/null <<'YAML'
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
spec:
  replicas: 2
  selector:
    matchLabels: {app: web}
  template:
    metadata:
      labels: {app: web}
    spec:
      containers:
        - name: web
          image: nginx:1.27-alpine
          ports: [{containerPort: 80}]
---
apiVersion: v1
kind: Service
metadata:
  name: web
spec:
  selector: {app: web}
  ports: [{port: 80, targetPort: 80}]
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: worker
spec:
  replicas: 1
  selector:
    matchLabels: {app: worker}
  template:
    metadata:
      labels: {app: worker}
    spec:
      containers:
        - name: worker
          image: busybox:1.37
          command: ["sh", "-c", "echo connecting to queue; echo queue unreachable >&2; exit 1"]
YAML
kubectl -n "$ns" rollout status deployment/web --timeout=180s
kubectl -n "$ns" set image deployment/web web=nginx:1.28-alpine >/dev/null
kubectl -n "$ns" rollout status deployment/web --timeout=180s
kubectl -n "$ns" set image deployment/web web=nginx:1.29-alpine >/dev/null
kubectl -n "$ns" rollout status deployment/web --timeout=180s
kubectl -n "$ns" rollout undo deployment/web --to-revision=1 >/dev/null
kubectl -n "$ns" rollout status deployment/web --timeout=180s
# The worker must have restarted a few times, so the kubelet reports a back-off.
for _ in $(seq 60); do
  restarts=$(kubectl -n "$ns" get pods -l app=worker \
    -o jsonpath='{.items[0].status.containerStatuses[0].restartCount}')
  [ "${restarts:-0}" -ge 3 ] && exit 0
  sleep 5
done
echo "error: worker restarted ${restarts:-0} times in 5 minutes" >&2
exit 1
