# On K3s, first turn off the packaged metrics-server: add it to `disable` in
# /etc/rancher/k3s/config.yaml on every server, then restart k3s.
# On RKE2, add rke2-metrics-server to `disable` in /etc/rancher/rke2/config.yaml on
# every server, then restart rke2-server.
# The metrics API is unavailable until this one runs.
# https://docs.k3s.io/installation/packaged-components
# https://docs.rke2.io/advanced

# network-policies
kubectl create namespace kube-system --dry-run=client -o yaml | kubectl apply -f -
kubectl -n kube-system apply --server-side -f - <<'ZEABUR_MANIFESTS'
apiVersion: networking.k8s.io/v1
kind: NetworkPolicy
metadata:
  name: metrics-server-apiserver
  namespace: kube-system
spec:
  podSelector:
    matchLabels: {app.kubernetes.io/name: metrics-server}
  policyTypes: [Ingress]
  ingress:
    - ports: [{protocol: TCP, port: 10250}]
ZEABUR_MANIFESTS

# metrics-server
cat > metrics-server-values.yaml <<'ZEABUR_VALUES'
args:
- --metric-resolution=15s
image:
  repository: registry.k8s.io/metrics-server/metrics-server
  tag: v0.9.2@sha256:4d9d1c00911c693b5c17f5306c76955822a9c4b822ae6e8d37ff6829b5eadbd1
resources:
  limits:
    memory: 128Mi
  requests:
    cpu: 20m
    memory: 32Mi
ZEABUR_VALUES
helm upgrade --install metrics-server metrics-server \
  --repo https://kubernetes-sigs.github.io/metrics-server \
  --version 3.14.0 \
  --namespace kube-system --create-namespace \
  --values metrics-server-values.yaml
