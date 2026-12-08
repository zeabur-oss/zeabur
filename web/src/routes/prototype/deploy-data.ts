// PROTOTYPE (zeabur-oss/zeabur#1567): mock catalog items for the deploy-flow prototype.

export type Area = "storage" | "resources" | "replicas" | "placement" | "access" | "other"

export interface Obj {
  apiVersion: string
  kind: string
  metadata: { name: string; [key: string]: unknown }
  [key: string]: unknown
}

export type Path = (string | number)[]

export interface Setting {
  id: string
  service: string
  area: Area
  label: string
  object: number
  path: Path
  options?: { value: string; label: string; note: string }[]
  unit?: string
  hint?: string
}

export interface Item {
  id: string
  kind: "template" | "component"
  name: string
  tagline: string
  inputs: { name: string; label: string; value: string; hint: string }[]
  services: { name: string; what: string; objects: number[] }[]
  objects: Obj[]
  settings: Setting[]
}

export const areaLabel: Record<Area, string> = {
  storage: "磁碟",
  resources: "資源",
  replicas: "副本",
  placement: "節點",
  access: "對外連線",
  other: "其他",
}

const storageClasses = [
  { value: "", label: "複寫磁碟（longhorn，預設）", note: "資料複寫到多個節點，副本換節點時會跟著移動" },
  { value: "longhorn-local", label: "本機磁碟（longhorn-local）", note: "較快，但固定在一個節點上，副本只能在該節點執行" },
  { value: "local-path", label: "本機磁碟（local-path）", note: "最快，但固定在一個節點上，節點壞了資料就沒了" },
]

const nodes = [
  { value: "", label: "任何節點", note: "" },
  { value: "node-1", label: "node-1", note: "4 核，8 GiB 記憶體，還有 2.1 GiB 可用" },
  { value: "node-2", label: "node-2", note: "8 核，16 GiB 記憶體，還有 9.4 GiB 可用" },
]

const container = (name: string, image: string, cpu: string, memory: string) => ({
  name,
  image,
  resources: { requests: { cpu, memory }, limits: { memory } },
  readinessProbe: { tcpSocket: { port: name === "nginx" ? 8080 : 9000 }, periodSeconds: 10 },
})

export const wordpress: Item = {
  id: "wordpress",
  kind: "template",
  name: "WordPress",
  tagline: "WordPress 網站，搭配 MariaDB，並先建好擁有者帳號。",
  inputs: [
    { name: "domain", label: "網域", value: "blog.shop.example.app", hint: "" },
    { name: "adminEmail", label: "管理員 Email", value: "", hint: "登入 WordPress 後台用" },
  ],
  services: [
    { name: "WordPress", what: "網站本體（PHP 和 nginx）", objects: [0, 1, 3, 4] },
    { name: "MariaDB", what: "WordPress 的資料庫", objects: [2] },
  ],
  objects: [
    {
      apiVersion: "apps/v1",
      kind: "Deployment",
      metadata: { name: "wordpress" },
      spec: {
        replicas: 1,
        template: {
          spec: {
            nodeSelector: {},
            containers: [
              container("php", "wordpress:php8.3-fpm-alpine", "250m", "512Mi"),
              container("nginx", "nginxinc/nginx-unprivileged:1.29", "50m", "64Mi"),
            ],
          },
        },
      },
    },
    {
      apiVersion: "v1",
      kind: "PersistentVolumeClaim",
      metadata: { name: "wordpress-data" },
      spec: {
        accessModes: ["ReadWriteOnce"],
        storageClassName: "",
        resources: { requests: { storage: "10Gi" } },
      },
    },
    {
      apiVersion: "k8s.mariadb.com/v1alpha1",
      kind: "MariaDB",
      metadata: { name: "mariadb" },
      spec: {
        replicas: 1,
        storage: { size: "10Gi", storageClassName: "" },
        resources: { requests: { cpu: "250m", memory: "512Mi" }, limits: { memory: "1Gi" } },
        nodeSelector: {},
      },
    },
    {
      apiVersion: "networking.k8s.io/v1",
      kind: "Ingress",
      metadata: { name: "wordpress" },
      spec: { rules: [{ host: "blog.shop.example.app" }], tls: [{ secretName: "wordpress-tls" }] },
    },
    {
      apiVersion: "v1",
      kind: "Secret",
      metadata: { name: "wordpress-secrets" },
      stringData: { "database-password": "（部署時產生）", "admin-password": "（部署時產生）" },
    },
  ],
  settings: [
    { id: "wp-disk", service: "WordPress", area: "storage", label: "上傳檔案的磁碟", object: 1, path: ["spec", "storageClassName"], options: storageClasses },
    { id: "wp-size", service: "WordPress", area: "storage", label: "上傳檔案的磁碟大小", object: 1, path: ["spec", "resources", "requests", "storage"], hint: "之後可以擴充，不能縮小" },
    { id: "wp-replicas", service: "WordPress", area: "replicas", label: "副本數", object: 0, path: ["spec", "replicas"], hint: "這個磁碟只能掛到一個節點，要多個副本得先換成可共用的磁碟" },
    { id: "wp-cpu", service: "WordPress", area: "resources", label: "PHP 的 CPU 保留量", object: 0, path: ["spec", "template", "spec", "containers", 0, "resources", "requests", "cpu"] },
    { id: "wp-mem", service: "WordPress", area: "resources", label: "PHP 的記憶體上限", object: 0, path: ["spec", "template", "spec", "containers", 0, "resources", "limits", "memory"] },
    { id: "wp-node", service: "WordPress", area: "placement", label: "指定節點", object: 0, path: ["spec", "template", "spec", "nodeSelector", "kubernetes.io/hostname"], options: nodes },
    { id: "wp-nginx-mem", service: "WordPress", area: "resources", label: "nginx 的記憶體上限", object: 0, path: ["spec", "template", "spec", "containers", 1, "resources", "limits", "memory"] },
    { id: "wp-image", service: "WordPress", area: "other", label: "PHP 映像檔", object: 0, path: ["spec", "template", "spec", "containers", 0, "image"] },
    { id: "wp-probe", service: "WordPress", area: "other", label: "PHP 健康檢查間隔", object: 0, path: ["spec", "template", "spec", "containers", 0, "readinessProbe", "periodSeconds"], unit: "秒" },
    { id: "db-disk", service: "MariaDB", area: "storage", label: "資料庫的磁碟", object: 2, path: ["spec", "storage", "storageClassName"], options: storageClasses, hint: "MariaDB 會自行將資料複寫到其他副本，多數人選本機磁碟" },
    { id: "db-size", service: "MariaDB", area: "storage", label: "資料庫的磁碟大小", object: 2, path: ["spec", "storage", "size"] },
    { id: "db-replicas", service: "MariaDB", area: "replicas", label: "副本數", object: 2, path: ["spec", "replicas"], hint: "3 個副本時，一個停了另外兩個會接手" },
    { id: "db-mem", service: "MariaDB", area: "resources", label: "記憶體上限", object: 2, path: ["spec", "resources", "limits", "memory"] },
    { id: "db-node", service: "MariaDB", area: "placement", label: "指定節點", object: 2, path: ["spec", "nodeSelector", "kubernetes.io/hostname"], options: nodes },
  ],
}

export const certManager: Item = {
  id: "cert-manager",
  kind: "component",
  name: "cert-manager",
  tagline: "自動向 Let's Encrypt 申請和續約 HTTPS 憑證。",
  inputs: [{ name: "email", label: "憑證通知 Email", value: "", hint: "憑證快到期卻續不了時，Let's Encrypt 會寄信到這裡" }],
  services: [
    { name: "cert-manager", what: "申請和續約憑證", objects: [0] },
    { name: "憑證簽發者", what: "Let's Encrypt 帳號", objects: [1] },
  ],
  objects: [
    {
      apiVersion: "helm.cattle.io/v1",
      kind: "HelmChartConfig",
      metadata: { name: "cert-manager", namespace: "cert-manager" },
      valuesContent: {
        replicaCount: 1,
        resources: { requests: { cpu: "10m", memory: "32Mi" }, limits: { memory: "128Mi" } },
        webhook: { replicaCount: 1 },
        nodeSelector: {},
        prometheus: { enabled: true },
      },
    },
    {
      apiVersion: "cert-manager.io/v1",
      kind: "ClusterIssuer",
      metadata: { name: "letsencrypt" },
      spec: { acme: { email: "", server: "https://acme-v02.api.letsencrypt.org/directory" } },
    },
  ],
  settings: [
    { id: "cm-replicas", service: "cert-manager", area: "replicas", label: "副本數", object: 0, path: ["valuesContent", "replicaCount"], hint: "有多個節點時建議 2" },
    { id: "cm-mem", service: "cert-manager", area: "resources", label: "記憶體上限", object: 0, path: ["valuesContent", "resources", "limits", "memory"] },
    { id: "cm-node", service: "cert-manager", area: "placement", label: "指定節點", object: 0, path: ["valuesContent", "nodeSelector", "kubernetes.io/hostname"], options: nodes },
    { id: "cm-server", service: "憑證簽發者", area: "access", label: "ACME 伺服器", object: 1, path: ["spec", "acme", "server"], options: [
      { value: "https://acme-v02.api.letsencrypt.org/directory", label: "Let's Encrypt", note: "正式憑證" },
      { value: "https://acme-staging-v02.api.letsencrypt.org/directory", label: "Let's Encrypt 測試", note: "瀏覽器不信任，測試時不怕被限流" },
    ] },
  ],
}

export const items = { wordpress, "cert-manager": certManager } as const

export function read(objects: Obj[], object: number, path: Path): unknown {
  let at: unknown = objects[object]
  for (const key of path) {
    if (at === null || typeof at !== "object") return undefined
    at = (at as Record<string | number, unknown>)[key]
  }
  return at
}

export function write(objects: Obj[], object: number, path: Path, value: unknown): Obj[] {
  const next = structuredClone(objects)
  let at = next[object] as unknown as Record<string | number, unknown>
  path.slice(0, -1).forEach((key) => {
    at[key] ??= {}
    at = at[key] as Record<string | number, unknown>
  })
  const last = path.at(-1)!
  if (value === "" && last === "kubernetes.io/hostname") delete at[last]
  else at[last] = value
  return next
}

export interface Leaf {
  object: number
  path: Path
  value: unknown
}

/** Every scalar of the objects, so any field can be found. */
export function leaves(objects: Obj[]): Leaf[] {
  const out: Leaf[] = []
  const walk = (object: number, path: Path, value: unknown) => {
    if (value !== null && typeof value === "object") {
      Object.entries(value).forEach(([k, v]) =>
        walk(object, [...path, Array.isArray(value) ? Number(k) : k], v),
      )
    } else out.push({ object, path, value })
  }
  objects.forEach((o, i) => walk(i, [], o))
  return out
}

export const pathText = (path: Path) =>
  path.map((p, i) => (typeof p === "number" ? `[${p}]` : i === 0 ? p : `.${p}`)).join("")

export function optionLabel(setting: Setting, value: unknown) {
  return setting.options?.find((o) => o.value === (value ?? ""))?.label ?? String(value ?? "—")
}
