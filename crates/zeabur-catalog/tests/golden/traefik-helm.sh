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
  kubectl apply --server-side -f https://github.com/kubernetes-sigs/gateway-api/releases/download/v1.7.0/standard-install.yaml
fi

# traefik-crds
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_accesscontrolpolicies.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_aiservices.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_apiauths.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_apibundles.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_apicatalogitems.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_apiplans.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_apiportalauths.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_apiportals.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_apiratelimits.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_apis.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_apiversions.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_contentitems.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_managedapplications.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_managedsubscriptions.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/hub.traefik.io_uplinks.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/traefik.io_ingressroutes.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/traefik.io_ingressroutetcps.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/traefik.io_ingressrouteudps.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/traefik.io_middlewares.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/traefik.io_middlewaretcps.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/traefik.io_serverstransports.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/traefik.io_serverstransporttcps.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/traefik.io_tlsoptions.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/traefik.io_tlsstores.yaml
kubectl apply --server-side -f https://raw.githubusercontent.com/traefik/traefik-helm-chart/v43.3.0/traefik/crds/traefik.io_traefikservices.yaml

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
      KubernetesServiceName: keep
      KubernetesServiceNamespace: keep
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
  tag: v3.8.1@sha256:e7db1d52872c35deece0a5094549bd49ff8f63f940b88b92b9fc6a48a80c729a
ports:
  web:
    forwardedHeaders:
      trustedIPs: []
    transport:
      respondingTimeouts:
        readTimeout: 1h
  websecure:
    forwardedHeaders:
      trustedIPs: []
    transport:
      respondingTimeouts:
        readTimeout: 1h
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
  --version 43.3.0 \
  --namespace traefik --create-namespace \
  --values traefik-values.yaml
