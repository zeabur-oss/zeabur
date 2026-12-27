
kubectl create namespace observability --dry-run=client -o yaml | kubectl apply -f -
kubectl label namespace observability --overwrite \
  zeabur.com/platform=true \
  pod-security.kubernetes.io/enforce=privileged \
  pod-security.kubernetes.io/audit=privileged \
  pod-security.kubernetes.io/warn=privileged

# logs
kubectl create namespace observability --dry-run=client -o yaml | kubectl apply -f -
kubectl -n observability apply --server-side -f - <<'ZEABUR_MANIFESTS'
# The log store.
apiVersion: operator.victoriametrics.com/v1
kind: VLSingle
metadata:
  name: victoria-logs
  namespace: observability
spec:
  # Two weeks, or less when the logs reach the limit. The same number in GB is 93% of the
  # volume in GiB, so the oldest day goes before the volume is full. local-path does not
  # limit a volume's size, and there only this limit keeps the logs from filling the node.
  retentionPeriod: 14d
  retentionMaxDiskSpaceUsageBytes: 10GB
  storage:
    resources:
      requests: {storage: 10Gi}
  extraArgs:
    # Caches follow the memory limit, so raising the limit raises them too.
    memory.allowedPercent: "30"
    search.maxConcurrentRequests: "2"
    defaultParallelReaders: "2"
  resources:
    requests: {cpu: 50m, memory: 64Mi}
    limits: {memory: 768Mi}
---
# One collector per node, reading container logs.
apiVersion: operator.victoriametrics.com/v1
kind: VLAgent
metadata:
  name: collector
  namespace: observability
spec:
  k8sCollector:
    enabled: true
    # Their lines are noise that shares the disk with the project logs, and
    # observability would feed the collector's own errors back.
    excludeFilter: kubernetes.pod_namespace:in(kube-system, kube-public, kube-node-lease, observability)
  # Namespace, pod and container suffice; labels add cardinality. The
  # operator (v0.75.0) passes no flag for k8sCollector.includePodLabels:
  # false, and vlagent's default is true.
  extraArgs:
    kubernetesCollector.includePodLabels: "false"
    # kube-apiserver's audit log, under the /var/lib the collector already mounts
    # read-only. K3s and RKE2 write it in their own directory, and only
    # control-plane nodes have the file. Rotated backups are followed, not read again.
    fileCollector.glob: /var/lib/rancher/*/server/logs/audit.log
    fileCollector.extraFields: '{"app":"kube-apiserver-audit","node":"%{NODE_NAME}"}'
    fileCollector.streamFields: app,node
    fileCollector.timeField: stageTimestamp
    fileCollector.msgField: requestURI
    envflag.enable: "true"
  extraEnvs:
    - name: NODE_NAME
      valueFrom: {fieldRef: {fieldPath: spec.nodeName}}
  remoteWriteSettings:
    queues: 1
    # What the node keeps while the log store is down.
    maxDiskUsagePerURL: 512MiB
  remoteWrite:
    - url: http://vlsingle-victoria-logs.observability.svc:9428/internal/insert
  resources:
    requests: {cpu: 20m, memory: 16Mi}
    limits: {memory: 128Mi}
ZEABUR_MANIFESTS
