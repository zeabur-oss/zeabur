
kubectl create namespace crowdsec --dry-run=client -o yaml | kubectl apply -f -
kubectl label namespace crowdsec --overwrite \
  zeabur.com/platform=true \
  pod-security.kubernetes.io/enforce=privileged \
  pod-security.kubernetes.io/audit=privileged \
  pod-security.kubernetes.io/warn=privileged
# The Traefik bouncer uses this key to call the CrowdSec local API.
kubectl -n crowdsec create secret generic crowdsec-bouncer-key \
  --from-literal=key="$(openssl rand -hex 64)" \
  --dry-run=client -o yaml | kubectl apply -f -
# The local API (LAPI) signs agent sessions with this shared secret.
# The chart's LAPI reads this token. Auto-registration is off, so nothing uses it.
kubectl -n crowdsec create secret generic crowdsec-lapi \
  --from-literal=csLapiSecret="$(openssl rand -hex 64)" \
  --from-literal=registrationToken="$(openssl rand -hex 64)" \
  --dry-run=client -o yaml | kubectl apply -f -

# ca
kubectl create namespace crowdsec --dry-run=client -o yaml | kubectl apply -f -
kubectl -n crowdsec apply --server-side -f - <<'ZEABUR_MANIFESTS'
apiVersion: cert-manager.io/v1
kind: Issuer
metadata: {name: crowdsec-selfsigned, namespace: crowdsec}
spec: {selfSigned: {}}
---
apiVersion: cert-manager.io/v1
kind: Certificate
metadata: {name: crowdsec-ca, namespace: crowdsec}
spec:
  isCA: true
  commonName: crowdsec-ca
  secretName: crowdsec-ca
  # Ten years, like the certificates it signs.
  duration: 87600h
  renewBefore: 720h
  privateKey: {algorithm: ECDSA, size: 256}
  issuerRef: {name: crowdsec-selfsigned, kind: Issuer}
---
apiVersion: cert-manager.io/v1
kind: Issuer
metadata: {name: crowdsec-ca, namespace: crowdsec}
spec:
  ca: {secretName: crowdsec-ca}
ZEABUR_MANIFESTS

# crowdsec
cat > crowdsec-values.yaml <<'ZEABUR_VALUES'
agent:
  acquisition:
  - namespace: traefik
    podName: traefik-*
    program: traefik
  - namespace: kube-system
    podName: traefik-*
    program: traefik
  - namespace: kube-system
    podName: rke2-traefik-*
    program: traefik
  env:
  - name: COLLECTIONS
    value: crowdsecurity/traefik
  resources:
    limits:
      memory: 192Mi
    requests:
      cpu: 20m
      memory: 48Mi
  wait_for_lapi:
    image:
      repository: crowdsecurity/crowdsec
      tag: v1.8.3@sha256:37c8e8120838a18e1e27e1cd175764018143121972f3934ae801129fcc3c3c42
config:
  config.yaml.local: |
    db_config:
      flush:
        agents_autodelete:
          # Deletes the machine a restarted agent leaves behind.
          cert: 7d
  parsers:
    s02-enrich:
      shared-address-space.yaml: |
        name: zeabur/shared-address-space
        description: Never ban RFC 6598 shared address space (100.64.0.0/10).
        whitelist:
          reason: node, tailnet or source-NAT address
          cidr: ["100.64.0.0/10"]
container_runtime: containerd
image:
  repository: crowdsecurity/crowdsec
  tag: v1.8.3@sha256:37c8e8120838a18e1e27e1cd175764018143121972f3934ae801129fcc3c3c42
lapi:
  env:
  - name: DISABLE_ONLINE_API
    value: "true"
  - name: BOUNCER_KEY_traefik
    valueFrom:
      secretKeyRef:
        key: key
        name: crowdsec-bouncer-key
  persistentVolume:
    config:
      enabled: false
    data:
      enabled: true
  resources:
    limits:
      memory: 256Mi
    requests:
      cpu: 20m
      memory: 64Mi
secrets:
  externalSecret:
    name: crowdsec-lapi
tls:
  certManager:
    duration: 87600h
    issuerRef:
      kind: Issuer
      name: crowdsec-ca
    renewBefore: 720h
    secretTemplate:
      labels:
        app.kubernetes.io/part-of: crowdsec
  enabled: true
ZEABUR_VALUES
helm upgrade --install crowdsec oci://ghcr.io/crowdsecurity/helm-charts/crowdsec \
  --version 0.24.3 \
  --namespace crowdsec --create-namespace \
  --values crowdsec-values.yaml

# bouncer-middleware
kubectl create namespace crowdsec --dry-run=client -o yaml | kubectl apply -f -
kubectl -n crowdsec apply --server-side -f - <<'ZEABUR_MANIFESTS'
# Referenced from Traefik's entrypoints as crowdsec-bouncer@kubernetescrd.
apiVersion: traefik.io/v1alpha1
kind: Middleware
metadata:
  name: bouncer
  namespace: crowdsec
spec:
  plugin:
    crowdsec-bouncer:
      # Off, requests pass and CrowdSec still records its decisions.
      enabled: true
      clientTrustedIPs: []
      # Local copy of decisions; requests never wait on LAPI.
      crowdsecMode: stream
      crowdsecLapiScheme: https
      crowdsecLapiHost: crowdsec-service.crowdsec.svc.cluster.local:8080
      # The CA from the ca release, which signs the LAPI certificate.
      crowdsecLapiTlsCertificateAuthority: urn:k8s:secret:crowdsec-lapi-tls:ca.crt
      # Read from the Secret in the Middleware's namespace.
      crowdsecLapiKey: urn:k8s:secret:crowdsec-bouncer-key:key
      # Fail open: if LAPI is unreachable, keep serving traffic.
      updateMaxFailure: -1
ZEABUR_MANIFESTS
