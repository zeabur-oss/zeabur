
kubectl create namespace cert-manager --dry-run=client -o yaml | kubectl apply -f -
kubectl label namespace cert-manager --overwrite \
  zeabur.com/platform=true

# cert-manager
cat > cert-manager-values.yaml <<'ZEABUR_VALUES'
cainjector:
  image:
    repository: quay.io/jetstack/cert-manager-cainjector
    tag: v1.22.0@sha256:bdadc8b553f396f148ad62586b573f8faf47a1e4fc4891114374e1ac387aa7ca
  resources:
    limits:
      memory: 128Mi
    requests:
      cpu: 10m
      memory: 48Mi
config:
  apiVersion: controller.config.cert-manager.io/v1alpha1
  enableGatewayAPI: true
  kind: ControllerConfiguration
crds:
  enabled: true
  keep: true
enableCertificateOwnerRef: true
image:
  repository: quay.io/jetstack/cert-manager-controller
  tag: v1.22.0@sha256:cf1702d844d598bb53e8a4dd4effe4f841b3794859283f82fb8f450dd0e46802
prometheus:
  enabled: true
  servicemonitor:
    enabled: false
resources:
  limits:
    memory: 128Mi
  requests:
    cpu: 10m
    memory: 56Mi
startupapicheck:
  image:
    repository: quay.io/jetstack/cert-manager-startupapicheck
    tag: v1.22.0@sha256:311055fc234654f6a1fa2d2ab3056e4e50c78bd5bad8874122da53ff19cb151b
  resources:
    limits:
      memory: 64Mi
    requests:
      cpu: 10m
      memory: 16Mi
webhook:
  image:
    repository: quay.io/jetstack/cert-manager-webhook
    tag: v1.22.0@sha256:22153db422d5069ee492b77d62891e4b8b9ab9dd11f18eaee0ff24d4af89ee5b
  resources:
    limits:
      memory: 64Mi
    requests:
      cpu: 10m
      memory: 24Mi
ZEABUR_VALUES
helm upgrade --install cert-manager oci://quay.io/jetstack/charts/cert-manager \
  --version v1.22.0 \
  --namespace cert-manager --create-namespace \
  --values cert-manager-values.yaml

# issuers
kubectl create namespace cert-manager --dry-run=client -o yaml | kubectl apply -f -
kubectl -n cert-manager apply --server-side -f - <<'ZEABUR_MANIFESTS'
# Try here first; production rate limits are far lower. Staging
# certificates are not trusted by browsers.
apiVersion: cert-manager.io/v1
kind: ClusterIssuer
metadata:
  name: letsencrypt-staging
spec:
  acme:
    server: https://acme-staging-v02.api.letsencrypt.org/directory
    # No email: ACME accounts need no contact, and Let's Encrypt sends
    # no expiry emails since 2025. Setting spec.acme.email later updates
    # the registered account.
    # Account key, created by cert-manager in its own namespace.
    privateKeySecretRef:
      name: letsencrypt-staging-account-key
    solvers:
      # HTTP-01 through Traefik's Ingress support; needs no Gateway, and
      # also answers for names served by Gateway listeners. The name
      # must reach port 80 of the cluster from the internet.
      - http01:
          ingress:
            ingressClassName: traefik
---
# Trusted certificates; same settings as staging.
apiVersion: cert-manager.io/v1
kind: ClusterIssuer
metadata:
  name: letsencrypt
spec:
  acme:
    server: https://acme-v02.api.letsencrypt.org/directory
    privateKeySecretRef:
      name: letsencrypt-account-key
    solvers:
      - http01:
          ingress:
            ingressClassName: traefik
ZEABUR_MANIFESTS
