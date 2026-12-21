
kubectl create namespace velero --dry-run=client -o yaml | kubectl apply -f -
kubectl label namespace velero --overwrite \
  zeabur.com/platform=true
# Velero reads the bucket's credentials for the location in the settings from this AWS-style credentials file. Leave it empty when Zeabur's Backups page sets the location.
kubectl -n velero create secret generic velero-credentials \
  --from-literal=cloud='<cloud>' \
  --dry-run=client -o yaml | kubectl apply -f -
# The CA certificate, in PEM, that signs the S3 endpoint's certificate, such as a self-hosted MinIO's own CA. Leave it empty for a store with a public certificate.
kubectl -n velero create secret generic velero-ca \
  --from-literal=ca.crt='<ca.crt>' \
  --dry-run=client -o yaml | kubectl apply -f -
# The S3 server encrypts every backup object, Secrets included, with this SSE-C key. The AWS plugin needs exactly 32 bytes.
kubectl -n velero create secret generic velero-backup-key \
  --from-literal=key="$(openssl rand -base64 24 | tr '+/' '-_' | tr -d '=')" \
  --dry-run=client -o yaml | kubectl apply -f -

# velero
cat > velero-values.yaml <<'ZEABUR_VALUES'
configuration:
  backupStorageLocation: []
  defaultVolumesToFsBackup: false
containerSecurityContext:
  allowPrivilegeEscalation: false
  capabilities:
    drop:
    - ALL
credentials:
  existingSecret: velero-credentials
  useSecret: true
deployNodeAgent: false
image:
  repository: docker.io/velero/velero
  tag: v1.18.2@sha256:37396519f399536e5f01427d723565ae69294ec3fb5625cf1c87c09eaa9de16b
initContainers:
- image: >-
    velero/velero-plugin-for-aws:v1.14.5@sha256:10e721576fcdad8b3cf2824015f8bab859d86282bb70f4492be80bec00ff5d84
  name: velero-plugin-for-aws
  securityContext:
    allowPrivilegeEscalation: false
    capabilities:
      drop:
      - ALL
  volumeMounts:
  - mountPath: /target
    name: plugins
podSecurityContext:
  runAsGroup: 1000
  runAsNonRoot: true
  runAsUser: 1002
  seccompProfile:
    type: RuntimeDefault
resources:
  limits:
    memory: 512Mi
  requests:
    cpu: 20m
    memory: 64Mi
snapshotsEnabled: false
ZEABUR_VALUES
helm upgrade --install velero velero \
  --repo https://velero-io.github.io/helm-chart \
  --version 12.2.6 \
  --namespace velero --create-namespace \
  --values velero-values.yaml
