// PROTOTYPE (throwaway, branch proto/objects-page): ?variant=G2-lax. A simulated copy of the
// kazan-furtimes-legacy project on the lax cluster. The backup objects carry their real names;
// the rest (host, bucket, images, sizes, failure reasons) is a guess at a WordPress + MariaDB layout.
import type { Health } from "@/model/service"
import type { Item, Owner } from "@/routes/project/objects.prototype"

type Obj = Item & { yaml: string; ready: Health }

const NONE: Owner = { type: "none" }
const WP: Owner = { type: "service", kind: "Deployment", name: "wordpress" }
const DB: Owner = { type: "database", engine: "MariaDB", name: "mariadb" }

const GROUPS: Record<string, string> = {
  Deployment: "apps",
  ReplicaSet: "apps",
  StatefulSet: "apps",
  Job: "batch",
  CronJob: "batch",
  Ingress: "networking.k8s.io",
  Certificate: "cert-manager.io",
  Schedule: "k8up.io",
  Snapshot: "k8up.io",
  Prune: "k8up.io",
  MariaDB: "k8s.mariadb.com",
  RoleBinding: "rbac.authorization.k8s.io",
}

function o(kind: string, name: string, owner: Owner, at: string, yaml = "", extra: Partial<Obj> = {}): Obj {
  const group = extra.group ?? GROUPS[kind] ?? ""
  return {
    key: `${group || "core"}/v1/${kind}/${name}`,
    name,
    kind,
    group,
    version: "v1",
    source: "",
    createdAt: at,
    owner,
    shared: [],
    health: "ok",
    ready: "ok",
    yaml,
    ...extra,
  }
}

const day = (d: string, t = "03:00:00") => `2026-${d}T${t}Z`

const K8UP = ["7jlcw", "jnqh7", "p9d97", "tstrf"]
const PRUNE = ["42njz", "fmt4s", "k24g9", "xx874", "xz2kf"]
const CRON_JOBS = ["29930580", "29932020", "29937780"]
const MANUAL = ["mariadb-20261202-045331", "mariadb-20261202-045653"]
const FAILED = "備份工作重試 6 次後放棄"

export const LAX: Obj[] = [
  o(
    "Deployment",
    "wordpress",
    WP,
    day("10-14", "08:12:00"),
    `spec:
  template:
    spec:
      containers:
      - image: wordpress:6.7-php8.3-apache
        env:
        - name: WORDPRESS_DB_PASSWORD
          valueFrom:
            secretKeyRef:
              name: mariadb-root
              key: password
        resources:
          limits:
            memory: 512Mi
          requests:
            memory: 256Mi
      volumes:
      - name: data
        persistentVolumeClaim:
          claimName: wordpress-data
`,
  ),
  o("ReplicaSet", "wordpress-6f8b9c7d54", WP, day("11-20", "02:40:00")),
  o("Pod", "wordpress-6f8b9c7d54-q7m2x", WP, day("11-20", "02:40:00")),
  o(
    "Service",
    "wordpress",
    WP,
    day("10-14", "08:12:00"),
    `spec:
  ports:
  - name: http
    port: 80
`,
  ),
  o(
    "Ingress",
    "wordpress",
    WP,
    day("10-14", "08:15:00"),
    `metadata:
  annotations:
    cert-manager.io/cluster-issuer: letsencrypt
spec:
  rules:
  - host: furtimes.example.com
    http:
      paths:
      - backend:
          service:
            name: wordpress
            port:
              number: 80
`,
  ),
  o(
    "Certificate",
    "wordpress-tls",
    WP,
    day("10-14", "08:15:00"),
    `spec:
  secretName: wordpress-tls
  dnsNames:
  - furtimes.example.com
`,
  ),
  o(
    "PersistentVolumeClaim",
    "wordpress-data",
    NONE,
    day("10-14", "08:12:00"),
    `metadata:
  annotations:
    k8up.io/backup: "true"
spec:
  storageClassName: longhorn
  resources:
    requests:
      storage: 10Gi
`,
  ),
  o(
    "Schedule",
    "wordpress-data-backup",
    NONE,
    day("10-14", "08:20:00"),
    `metadata:
  labels:
    zeabur.com/backup-volume: wordpress-data
spec:
  backend:
    repoPasswordSecretRef:
      name: wordpress-data-backup
    s3:
      bucket: furtimes-backups
      accessKeyIDSecretRef:
        name: wordpress-data-backup
  backup:
    schedule: 0 3 * * *
  prune:
    schedule: 0 4 * * *
    retention:
      keepLast: 7
      keepDaily: 7
      keepWeekly: 4
`,
  ),
  o("Secret", "wordpress-data-backup", NONE, day("10-14", "08:20:00"), "type: Opaque\ndata:\n  AWS_ACCESS_KEY_ID: '***'\n  AWS_SECRET_ACCESS_KEY: '***'\n  RESTIC_PASSWORD: '***'\n"),
  ...K8UP.flatMap((id, i) => [
    o("Backup", `wordpress-data-backup-backup-${id}`, NONE, day(`${["11-30", "12-01", "12-02", "12-03"][i]}`), "", { group: "k8up.io", ownerKind: "Schedule" }),
    o("Job", `backup-wordpress-data-backup-backup-${id}-0`, NONE, day(`${["11-30", "12-01", "12-02", "12-03"][i]}`), "", { ownerKind: "Backup" }),
    o("Snapshot", `wordpress-data-${id}`, NONE, day(`${["11-30", "12-01", "12-02", "12-03"][i]}`, "03:02:00"), "spec:\n  paths:\n  - /data/wordpress-data\n"),
  ]),
  ...PRUNE.flatMap((id, i) => [
    o("Prune", `wordpress-data-backup-prune-${id}`, NONE, day(`${["11-29", "11-30", "12-01", "12-02", "12-03"][i]}`, "04:00:00"), "", { ownerKind: "Schedule" }),
    o("Job", `prune-wordpress-data-backup-prune-${id}`, NONE, day(`${["11-29", "11-30", "12-01", "12-02", "12-03"][i]}`, "04:00:00"), "", { ownerKind: "Prune" }),
  ]),

  o(
    "MariaDB",
    "mariadb",
    DB,
    day("10-14", "08:10:00"),
    `spec:
  image: docker-registry1.mariadb.com/library/mariadb:11.4.5
  rootPasswordSecretKeyRef:
    name: mariadb-root
    key: password
  resources:
    limits:
      memory: 1Gi
    requests:
      memory: 512Mi
  storage:
    size: 5Gi
`,
  ),
  o("StatefulSet", "mariadb", DB, day("10-14", "08:10:00")),
  o("Pod", "mariadb-0", DB, day("11-20", "02:38:00")),
  o("Service", "mariadb", DB, day("10-14", "08:10:00"), "spec:\n  ports:\n  - name: mariadb\n    port: 3306\n"),
  o("Service", "mariadb-internal", DB, day("10-14", "08:10:00"), "spec:\n  clusterIP: None\n  ports:\n  - name: mariadb\n    port: 3306\n"),
  o("PersistentVolumeClaim", "storage-mariadb-0", NONE, day("10-14", "08:10:00"), "spec:\n  storageClassName: longhorn\n  resources:\n    requests:\n      storage: 5Gi\n"),
  o("Secret", "mariadb-root", NONE, day("10-14", "08:10:00"), "type: Opaque\ndata:\n  password: '***'\n"),
  o(
    "Backup",
    "mariadb-scheduled",
    NONE,
    day("11-27", "09:30:00"),
    `spec:
  mariaDbRef:
    name: mariadb
  schedule:
    cron: 0 3 * * *
  maxRetention: 720h
  storage:
    s3:
      bucket: furtimes-backups
      prefix: mariadb
`,
    { group: "k8s.mariadb.com" },
  ),
  o("CronJob", "mariadb-scheduled", NONE, day("11-27", "09:30:00"), "", { ownerKind: "Backup" }),
  ...CRON_JOBS.map((n, i) => o("Job", `mariadb-scheduled-${n}`, NONE, day(["11-28", "11-29", "12-03"][i]!), "", { ownerKind: "CronJob" })),
  ...MANUAL.flatMap((n) => {
    const at = `2026-12-02T${n.slice(-6, -4)}:${n.slice(-4, -2)}:${n.slice(-2)}Z`
    const failed = { health: "fail" as Health, ready: "fail" as Health, why: FAILED }
    return [
      o("Backup", n, NONE, at, "spec:\n  mariaDbRef:\n    name: mariadb\n  storage:\n    s3:\n      bucket: furtimes-backups\n", { group: "k8s.mariadb.com", ...failed }),
      o("Job", n, NONE, at, "", { ownerKind: "Backup", ...failed }),
    ]
  }),

  // Not on lax: two examples of objects nothing owns.
  o("PersistentVolumeClaim", "wordpress-uploads-old", NONE, day("10-02", "06:00:00"), "spec:\n  storageClassName: longhorn\n  resources:\n    requests:\n      storage: 5Gi\n"),
  o("ServiceMonitor", "wordpress", NONE, day("11-05", "10:00:00"), "spec:\n  selector:\n    matchLabels:\n      app: wordpress\n", { group: "monitoring.coreos.com" }),

  // Each member assigned to the project gets one RoleBinding (docs/zh-TW/cluster/members.mdx).
  o("RoleBinding", "zeabur-member-alice", { type: "zeabur" }, day("10-14", "08:00:00")),
  o("RoleBinding", "zeabur-member-bob", { type: "zeabur" }, day("10-14", "08:00:00")),
]
