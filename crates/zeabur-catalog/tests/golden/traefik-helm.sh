# On K3s, first turn off the packaged traefik: add it to `disable` in
# /etc/rancher/k3s/config.yaml on every server, then restart k3s.
# On RKE2, set `ingress-controller: none` in /etc/rancher/rke2/config.yaml on
# every server, then restart rke2-server.
# That deletes the Traefik CRDs and any IngressRoute or Middleware objects;
# Ingress traffic stops until this one runs.
# https://docs.k3s.io/installation/packaged-components
# https://docs.rke2.io/advanced

kubectl create namespace traefik --dry-run=client -o yaml | kubectl apply -f -
kubectl label namespace traefik --overwrite \
  zeabur.com/platform=true

# gateway-api-crds
if ! kubectl get crd httproutes.gateway.networking.k8s.io >/dev/null 2>&1; then
  kubectl apply --server-side -f https://github.com/kubernetes-sigs/gateway-api/releases/download/v1.6.3/standard-install.yaml
fi

# traefik
cat > traefik-values.yaml <<'ZEABUR_VALUES'
accessLog:
  enabled: true
  fields:
    defaultMode: drop
    headers:
      defaultMode: drop
    names:
      ClientHost: keep
      DownstreamContentSize: keep
      DownstreamStatus: keep
      Duration: keep
      RequestContentSize: keep
      RequestHost: keep
      RequestMethod: keep
      RequestPath: keep
      RequestProtocol: keep
      RouterName: keep
      StartUTC: keep
    queryParameters:
      defaultMode: drop
  format: json
api:
  dashboard: false
deployment:
  replicas: 1
gateway:
  enabled: false
gatewayClass:
  enabled: true
  name: traefik
image:
  repository: traefik
  tag: v3.7.19@sha256:a6c0194dda77bcb804824580f36fa7edc56e315b1acfe933366c8b52844a78a4
providers:
  kubernetesCRD:
    allowCrossNamespace: false
    defaultTLSResourcesNamespace: traefik
    enabled: true
  kubernetesGateway:
    enabled: true
  kubernetesIngress:
    enabled: true
resources:
  limits:
    memory: 256Mi
  requests:
    cpu: 50m
    memory: 64Mi
service:
  spec:
    externalTrafficPolicy: Local
ZEABUR_VALUES
helm upgrade --install traefik oci://ghcr.io/traefik/helm/traefik \
  --version 42.1.3 \
  --namespace traefik --create-namespace \
  --values traefik-values.yaml
