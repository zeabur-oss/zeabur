
kubectl create namespace velero --dry-run=client -o yaml | kubectl apply -f -
kubectl label namespace velero --overwrite \
  zeabur.com/platform=true
# Velero reads the bucket's credentials from this AWS-style credentials file.
kubectl -n velero create secret generic velero-credentials \
  --from-literal=cloud='<cloud>' \
  --dry-run=client -o yaml | kubectl apply -f -
# The CA certificate, in PEM, that signs the S3 endpoint's certificate, such as a self-hosted MinIO's own CA. Leave it empty for a store with a public certificate.
kubectl -n velero create secret generic velero-ca \
  --from-literal=ca.crt='<ca.crt>' \
  --dry-run=client -o yaml | kubectl apply -f -
# Kopia encrypts file-system backups with this password. Without the Secret, Velero uses its built-in password, which is public.
kubectl -n velero create secret generic velero-repo-credentials \
  --from-literal=repository-password="$(openssl rand -hex 64)" \
  --dry-run=client -o yaml | kubectl apply -f -
# The S3 server encrypts every backup object, Secrets included, with this SSE-C key. The AWS plugin needs exactly 32 bytes.
kubectl -n velero create secret generic velero-backup-key \
  --from-literal=key="$(openssl rand -base64 24 | tr '+/' '-_' | tr -d '=')" \
  --dry-run=client -o yaml | kubectl apply -f -

# velero
# Set these values before install (Helm replaces a list as a whole):
#   configuration.backupStorageLocation.0.bucket: needs a value
#   configuration.backupStorageLocation.0.config.s3Url: needs a value
cat > velero-values.yaml <<'ZEABUR_VALUES'
configuration:
  backupStorageLocation:
  - annotations:
      helm.sh/resource-policy: keep
    caCertRef:
      key: ca.crt
      name: velero-ca
    config:
      customerKeyEncryptionSecret: velero-backup-key/key
      region: us-east-1
      s3ForcePathStyle: "true"
    default: true
    name: default
    provider: aws
  defaultVolumesToFsBackup: false
  uploaderType: kopia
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
  tag: v1.18.4@sha256:c89fb5b6d1fd6afd368e0f483e6f5555fd62851a1eada8ac5c72482e674ca17b
initContainers:
- image: >-
    velero/velero-plugin-for-aws:v1.14.4@sha256:c85a7fa803569e3128c33e4f5766f84ab156c8d171c9f1dd2715581d45ce98fa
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
  --repo https://vmware-tanzu.github.io/helm-charts \
  --version 12.2.5 \
  --namespace velero --create-namespace \
  --values velero-values.yaml
