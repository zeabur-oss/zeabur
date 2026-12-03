// PROTOTYPE (throwaway, branch proto/objects-page): ?variant=I places a made-up project by the
// three rules of #1350. The objects below are sample data, not read from the cluster.
import { Link, useNavigate } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import ArchiveIcon from "~icons/ph/archive"
import ArrowCounterClockwiseIcon from "~icons/ph/arrow-counter-clockwise"
import ArrowsOutSimpleIcon from "~icons/ph/arrows-out-simple"
import CaretRightIcon from "~icons/ph/caret-right"
import ClockIcon from "~icons/ph/clock"
import CubeIcon from "~icons/ph/cube"
import DatabaseIcon from "~icons/ph/database"
import GlobeIcon from "~icons/ph/globe"
import HardDrivesIcon from "~icons/ph/hard-drives"
import InfoIcon from "~icons/ph/info"
import KeyIcon from "~icons/ph/key"
import PathIcon from "~icons/ph/path"
import PlugsIcon from "~icons/ph/plugs"
import ShieldCheckIcon from "~icons/ph/shield-check"
import SlidersIcon from "~icons/ph/sliders"
import SquaresFourIcon from "~icons/ph/squares-four"
import StackIcon from "~icons/ph/stack"

import { StatusDot, StatusPill } from "@/components/status"
import type { Icon } from "@/lib/icon"
import { cn } from "@/lib/utils"
import type { Health } from "@/model/service"
import { StoreShell } from "@/routes/store/shell"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { SidebarItem, SidebarMenu, SidebarSection } from "@zeabur-oss/design-system/components/sidebar"

type Ref = { by: string; field: string; to: string }
type Obj = {
  kind: string
  group: string
  name: string
  role: string
  health: Health
  /** Minutes since it was made or last ran. */
  age: number
  why?: string
  /** The controller ownerReference, as `Kind/name`. */
  owner?: string
  /** What a declaration (the catalog's, or Zeabur's own for built-in kinds) reads. */
  ref?: Ref
  root?: "服務" | "資料庫"
  run?: boolean
  note?: string
}

const zeabur = (field: string, to: string): Ref => ({ by: "Zeabur 內建", field, to })

const OBJECTS: Obj[] = [
  // 服務
  { kind: "Deployment", group: "apps", name: "storefront", role: "網站", health: "ok", age: 7200, root: "服務" },
  { kind: "Deployment", group: "apps", name: "mailer", role: "背景工作", health: "ok", age: 7200, root: "服務" },
  { kind: "CronJob", group: "batch", name: "sitemap", role: "排程工作", health: "ok", age: 9000, root: "服務" },
  { kind: "Job", group: "batch", name: "sitemap-29123", role: "執行紀錄", health: "ok", age: 50, owner: "CronJob/sitemap", run: true },
  { kind: "Job", group: "batch", name: "sitemap-29122", role: "執行紀錄", health: "ok", age: 1490, owner: "CronJob/sitemap", run: true },
  { kind: "Service", group: "", name: "storefront", role: "網路", health: "ok", age: 7200, ref: zeabur("spec.selector", "Deployment/storefront") },
  { kind: "Ingress", group: "networking.k8s.io", name: "storefront", role: "網域", health: "ok", age: 7200, ref: zeabur("spec.rules[].backend.service，再經 Service 的 selector", "Deployment/storefront") },
  { kind: "PersistentVolumeClaim", group: "", name: "uploads", role: "磁碟", health: "ok", age: 7200, ref: zeabur("Deployment 的 volumes[].persistentVolumeClaim", "Deployment/storefront") },
  { kind: "ConfigMap", group: "", name: "storefront-env", role: "設定", health: "ok", age: 7200, ref: zeabur("Deployment 的 envFrom[].configMapRef", "Deployment/storefront") },
  // cert-manager: ingress-shim sets the owner.
  { kind: "Certificate", group: "cert-manager.io", name: "storefront-tls", role: "憑證", health: "warn", why: "Issuing", age: 12, owner: "Ingress/storefront" },
  { kind: "CertificateRequest", group: "cert-manager.io", name: "storefront-tls-1", role: "簽發過程", health: "progress", age: 12, owner: "Certificate/storefront-tls" },
  { kind: "Order", group: "acme.cert-manager.io", name: "storefront-tls-1-3920", role: "簽發過程", health: "progress", age: 12, owner: "CertificateRequest/storefront-tls-1" },
  { kind: "Challenge", group: "acme.cert-manager.io", name: "storefront-tls-1-3920-11", role: "簽發過程", health: "warn", why: "Waiting for HTTP-01 propagation", age: 11, owner: "Order/storefront-tls-1-3920" },
  // KEDA
  { kind: "ScaledObject", group: "keda.sh", name: "storefront", role: "自動擴展", health: "ok", age: 3000, ref: { by: "keda", field: "spec.scaleTargetRef.name", to: "Deployment/storefront" } },
  { kind: "HorizontalPodAutoscaler", group: "autoscaling", name: "keda-hpa-storefront", role: "自動擴展", health: "ok", age: 3000, owner: "ScaledObject/storefront" },
  // K8up, on the volume
  { kind: "Schedule", group: "k8up.io", name: "uploads", role: "備份", health: "ok", age: 6000, ref: { by: "k8up", field: "label zeabur.com/backup-volume", to: "PersistentVolumeClaim/uploads" } },
  { kind: "Backup", group: "k8up.io", name: "uploads-x7k2", role: "備份", health: "ok", age: 45, owner: "Schedule/uploads", run: true },
  { kind: "Job", group: "batch", name: "backup-uploads-x7k2-0", role: "執行紀錄", health: "ok", age: 45, owner: "Backup/uploads-x7k2", run: true },
  { kind: "Backup", group: "k8up.io", name: "uploads-p9d1", role: "備份", health: "ok", age: 1485, owner: "Schedule/uploads", run: true },
  { kind: "Job", group: "batch", name: "backup-uploads-p9d1-0", role: "執行紀錄", health: "ok", age: 1485, owner: "Backup/uploads-p9d1", run: true },
  { kind: "Restore", group: "k8up.io", name: "uploads-1130", role: "還原", health: "ok", age: 5800, ref: { by: "k8up", field: "label zeabur.com/backup-volume", to: "PersistentVolumeClaim/uploads" } },
  // mariadb-operator
  { kind: "MariaDB", group: "k8s.mariadb.com", name: "shop-db", role: "MariaDB", health: "ok", age: 9000, root: "資料庫" },
  { kind: "StatefulSet", group: "apps", name: "shop-db", role: "執行", health: "ok", age: 9000, owner: "MariaDB/shop-db" },
  { kind: "Service", group: "", name: "shop-db", role: "網路", health: "ok", age: 9000, owner: "MariaDB/shop-db" },
  { kind: "Backup", group: "k8s.mariadb.com", name: "shop-db-nightly", role: "備份", health: "ok", age: 8000, ref: { by: "mariadb-operator", field: "spec.mariaDbRef.name", to: "MariaDB/shop-db" } },
  { kind: "CronJob", group: "batch", name: "shop-db-nightly", role: "排程", health: "ok", age: 8000, owner: "Backup/shop-db-nightly" },
  { kind: "Job", group: "batch", name: "shop-db-nightly-29123", role: "執行紀錄", health: "fail", why: "BackoffLimitExceeded", age: 360, owner: "CronJob/shop-db-nightly", run: true },
  { kind: "Job", group: "batch", name: "shop-db-nightly-29122", role: "執行紀錄", health: "ok", age: 1800, owner: "CronJob/shop-db-nightly", run: true },
  { kind: "Backup", group: "k8s.mariadb.com", name: "shop-db-manual-1120", role: "備份", health: "fail", why: "BackoffLimitExceeded", age: 20000, ref: { by: "mariadb-operator", field: "spec.mariaDbRef.name", to: "MariaDB/shop-db" }, run: true },
  { kind: "Backup", group: "k8s.mariadb.com", name: "shop-db-manual-1103", role: "備份", health: "fail", why: "BackoffLimitExceeded", age: 43000, ref: { by: "mariadb-operator", field: "spec.mariaDbRef.name", to: "MariaDB/shop-db" }, run: true },
  // CloudNativePG
  { kind: "Cluster", group: "postgresql.cnpg.io", name: "orders-db", role: "PostgreSQL", health: "ok", age: 9000, root: "資料庫" },
  { kind: "Pooler", group: "postgresql.cnpg.io", name: "orders-db-rw", role: "連線池", health: "ok", age: 9000, ref: { by: "cloudnative-pg", field: "spec.cluster.name", to: "Cluster/orders-db" } },
  { kind: "ScheduledBackup", group: "postgresql.cnpg.io", name: "orders-db-daily", role: "備份", health: "ok", age: 9000, ref: { by: "cloudnative-pg", field: "spec.cluster.name", to: "Cluster/orders-db" } },
  { kind: "Backup", group: "postgresql.cnpg.io", name: "orders-db-daily-20261203", role: "備份", health: "ok", age: 300, owner: "ScheduledBackup/orders-db-daily", run: true },
  { kind: "Backup", group: "postgresql.cnpg.io", name: "orders-db-daily-20261202", role: "備份", health: "ok", age: 1740, owner: "ScheduledBackup/orders-db-daily", run: true },
  { kind: "Backup", group: "postgresql.cnpg.io", name: "orders-db-before-migration", role: "備份", health: "ok", age: 9000, ref: { by: "cloudnative-pg", field: "spec.cluster.name", to: "Cluster/orders-db" }, run: true },
  // Nothing places these.
  { kind: "Middleware", group: "traefik.io", name: "redirect-https", role: "路由", health: "ok", age: 7000, note: "沒有欄位指向別的物件。Ingress 用註解引用它，反過來的引用不算歸屬。" },
  { kind: "ExternalSecret", group: "external-secrets.io", name: "stripe-keys", role: "機密同步", health: "ok", age: 7000, note: "待討論：它寫出的 Secret stripe-keys 被 storefront 的 envFrom 用。要不要因此放到 storefront 底下？" },
  { kind: "Secret", group: "", name: "stripe-keys", role: "機密變數", health: "ok", age: 7000, owner: "ExternalSecret/stripe-keys" },
  { kind: "Backup", group: "k8s.mariadb.com", name: "legacy-db-final", role: "備份", health: "fail", why: "BackoffLimitExceeded", age: 60000, ref: { by: "mariadb-operator", field: "spec.mariaDbRef.name", to: "MariaDB/legacy-db" }, run: true },
  { kind: "Widget", group: "example.com", name: "hello", role: "其他", health: "idle", age: 2000, note: "catalog 沒有裝它的 operator，沒有宣告。" },
]

const idOf = (o: Obj) => `${o.kind}/${o.name}`
const BY_ID = new Map(OBJECTS.map((o) => [idOf(o), o]))

type Placement =
  | { rule: 1; parent: string }
  | { rule: 2; parent: string; ref: Ref }
  | { rule: 3; note?: string }
  | { rule: 0 }

function place(o: Obj): Placement {
  if (o.owner) return { rule: 1, parent: o.owner }
  if (o.ref && BY_ID.has(o.ref.to)) return { rule: 2, parent: o.ref.to, ref: o.ref }
  if (o.ref) return { rule: 3, note: `${o.ref.field} 指向的 ${o.ref.to} 不存在，宣告放不了它。` }
  if (o.root) return { rule: 0 }
  return { rule: 3, note: o.note }
}

const parentOf = (o: Obj) => {
  const p = place(o)
  return p.rule === 1 || p.rule === 2 ? BY_ID.get(p.parent) : undefined
}
const childrenOf = (id: string) => OBJECTS.filter((o) => parentOf(o) && idOf(parentOf(o)!) === id)
const descendants = (id: string): Obj[] => childrenOf(id).flatMap((c) => [c, ...descendants(idOf(c))])
/** What shows on the page of `id`: its children, and anything a declaration placed further down. */
const surfaced = (id: string) =>
  descendants(id).filter((d) => idOf(parentOf(d)!) === id || place(d).rule === 2)
/** Nested under an object in a tab: what its controller made. Declared ones have their own tab. */
const nested = (id: string) => childrenOf(id).filter((c) => place(c).rule !== 2)
/** The tab of the root page that lists `o`. */
const tabOf = (o: Obj) => {
  const path = [...chainOf(o), o]
  const shown = path.slice(1).filter((x) => idOf(parentOf(x)!) === idOf(path[0]!) || place(x).rule === 2)
  return shown.at(-1)?.role ?? o.role
}
const chainOf = (o: Obj): Obj[] => {
  const up = parentOf(o)
  return up ? [...chainOf(up), up] : []
}

const RANK: Record<Health, number> = { fail: 4, warn: 3, progress: 2, idle: 1, ok: 0 }
const worst = (a: Health, b: Health) => (RANK[b] > RANK[a] ? b : a)

/** Own health, every non-run below, and per role only the newest run below. */
function rollup(o: Obj): { health: Health; reason?: string } {
  const below = descendants(idOf(o))
  let health: Health = o.health
  let reason = o.health === "ok" ? undefined : o.why
  for (const d of below.filter((d) => !d.run && d.health !== "idle")) {
    if (RANK[d.health] > RANK[health]) reason = `${d.kind} ${d.name}：${d.why ?? ""}`
    health = worst(health, d.health)
  }
  const newest = new Map<string, Obj>()
  for (const d of below.filter((d) => d.run)) {
    const key = topRole(o, d)
    const seen = newest.get(key)
    if (!seen || d.age < seen.age) newest.set(key, d)
  }
  for (const [role, d] of newest) {
    if (RANK[d.health] > RANK[health]) reason = `${role}：最近一次失敗（${ago(d.age)}）`
    health = worst(health, d.health)
  }
  return { health, reason }
}

/** The role of the child of `o` that `d` sits under: the tab it shows on. */
function topRole(o: Obj, d: Obj) {
  const chain = [...chainOf(d), d]
  const at = chain.findIndex((c) => idOf(c) === idOf(o))
  return chain[at + 1]?.role ?? d.role
}

const ago = (m: number) =>
  m < 60 ? `${m} 分鐘前` : m < 1440 ? `${Math.round(m / 60)} 小時前` : `${Math.round(m / 1440)} 天前`

const ROLE_ICON: Record<string, Icon> = {
  備份: ArchiveIcon,
  還原: ArrowCounterClockwiseIcon,
  自動擴展: ArrowsOutSimpleIcon,
  網域: GlobeIcon,
  憑證: ShieldCheckIcon,
  磁碟: HardDrivesIcon,
  設定: SlidersIcon,
  網路: PlugsIcon,
  排程: ClockIcon,
  機密變數: KeyIcon,
  路由: PathIcon,
}

function RuleBadge({ o }: { o: Obj }) {
  const p = place(o)
  if (p.rule === 0) return <span className="type-nano text-tertiary">側邊欄</span>
  return (
    <span className="flex min-w-0 flex-wrap items-center gap-1.5 type-nano text-tertiary">
      <Badge variant={p.rule === 1 ? "progress" : p.rule === 2 ? "ok" : "warn"} size="sm">
        {p.rule === 1 ? "規則 1 · controller" : p.rule === 2 ? `規則 2 · ${p.ref.by}` : "規則 3 · 沒有歸屬"}
      </Badge>
      {p.rule === 2 ? (
        <span className="font-mono" translate="no">
          {p.ref.field}
        </span>
      ) : null}
    </span>
  )
}

function useSelect() {
  const navigate = useNavigate()
  return (id?: string) =>
    void navigate({ to: ".", search: (prev: Record<string, unknown>) => ({ ...prev, object: id }) } as never)
}

// ---------- the sidebar ----------

export function PlacementSidebar({ project, selected }: { project: string; selected?: string }) {
  const item = (o: Obj) => {
    const { health } = rollup(o)
    return (
      <SidebarItem
        key={idOf(o)}
        current={idOf(o) === selected || isAbove(o, selected)}
        render={<Link to="/projects/$project/objects" params={{ project }} search={{ variant: "I", object: idOf(o) }} />}
        trailing={
          <span className="flex items-center gap-1.5 type-nano text-tertiary" translate="no">
            {o.root ? o.role : o.kind}
            {health === "ok" ? null : <StatusDot health={health} />}
          </span>
        }
      >
        <span className="truncate" translate="no">
          {o.name}
        </span>
      </SidebarItem>
    )
  }
  const unplaced = OBJECTS.filter((o) => place(o).rule === 3)
  const roles = [...new Set(unplaced.map((o) => o.role))]
  return (
    <>
      <SidebarItem
        icon={<SquaresFourIcon aria-hidden="true" />}
        current={!selected}
        render={<Link to="/projects/$project/objects" params={{ project }} search={{ variant: "I" }} />}
      >
        擺放總覽
      </SidebarItem>
      <SidebarSection title="服務">{OBJECTS.filter((o) => o.root === "服務").map(item)}</SidebarSection>
      <SidebarSection title="資料庫">{OBJECTS.filter((o) => o.root === "資料庫").map(item)}</SidebarSection>
      <SidebarSection title="物件">
        {roles.map((role) => {
          const items = unplaced.filter((o) => o.role === role)
          const failing = items.some((o) => rollup(o).health === "fail")
          return (
            <SidebarMenu
              key={role}
              icon={<StackIcon aria-hidden="true" />}
              label={role}
              defaultOpen
              badge={
                <span className="flex shrink-0 items-center gap-1.5 type-nano text-tertiary">
                  {items.length}
                  {failing ? <StatusDot health="fail" /> : null}
                </span>
              }
            >
              {items.map(item)}
            </SidebarMenu>
          )
        })}
      </SidebarSection>
    </>
  )
}

const isAbove = (o: Obj, selected?: string) => {
  const s = selected ? BY_ID.get(selected) : undefined
  return !!s && chainOf(s).some((c) => idOf(c) === idOf(o))
}

// ---------- the pages ----------

export function PlacementDemo({ project, selected }: { project: string; selected?: string }) {
  const o = selected ? BY_ID.get(selected) : undefined
  return o ? <ObjectPage key={idOf(o)} project={project} o={o} /> : <Overview />
}

function Overview() {
  const select = useSelect()
  const [rule, setRule] = useState<0 | 1 | 2 | 3>(0)
  const rows = OBJECTS.filter((o) => place(o).rule !== 0 && (rule === 0 || place(o).rule === rule))
  const count = (n: number) => OBJECTS.filter((o) => place(o).rule === n).length
  const rules: [1 | 2 | 3, string, string][] = [
    [1, "有 controller 的，放在 controller 底下", "照 ownerReferences 一層層往上。Job 跟著 Backup，Backup 跟著 Schedule。"],
    [2, "catalog 宣告的，放在宣告指向的上層", "元件宣告每個 CRD 的用途和指向上層的欄位。用途決定它出現在上層的哪個分頁。"],
    [3, "其餘的，放在側邊欄的「物件」區", "依用途分組，只有失敗時才有紅點。"],
  ]
  return (
    <div className="mx-auto flex w-full max-w-5xl flex-col gap-6 overflow-y-auto px-4 py-6 sm:px-8">
      <header className="flex flex-col gap-1">
        <h1 className="type-title">擺放總覽</h1>
        <p className="text-sm text-muted-foreground">
          示意專案 shop 有 {OBJECTS.length} 個物件。側邊欄只出現 {OBJECTS.filter((o) => o.root).length} 個服務和資料庫，加上 {count(3)}{" "}
          個沒有歸屬的物件；其餘 {count(1) + count(2)} 個都在它們上層的頁面裡。
        </p>
      </header>
      <div className="grid gap-3 sm:grid-cols-3">
        {rules.map(([n, title, body]) => (
          <button
            key={n}
            type="button"
            onClick={() => setRule(rule === n ? 0 : n)}
            className={cn(
              "flex flex-col gap-1 rounded-xl border border-v2-border bg-card p-4 text-left hover:bg-hover",
              rule === n && "border-foreground",
            )}
          >
            <span className="flex items-baseline justify-between gap-2">
              <span className="type-label">規則 {n}</span>
              <span className="type-nano text-tertiary">{count(n)} 個</span>
            </span>
            <span className="text-sm font-medium">{title}</span>
            <span className="text-xs text-muted-foreground">{body}</span>
          </button>
        ))}
      </div>
      <section className="overflow-hidden rounded-xl border border-v2-border bg-card">
        <table className="w-full text-sm">
          <thead className="border-b border-rule text-left type-nano text-tertiary">
            <tr>
              <th className="px-4 py-2 font-normal">物件</th>
              <th className="hidden px-4 py-2 font-normal sm:table-cell">放在</th>
              <th className="px-4 py-2 font-normal">依據</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((o) => {
              const chain = chainOf(o)
              return (
                <tr key={idOf(o)} className="cursor-pointer border-t border-rule first:border-t-0 hover:bg-hover" onClick={() => select(idOf(o))}>
                  <td className="px-4 py-2 align-top">
                    <span className="flex items-center gap-2">
                      <StatusDot health={o.health} />
                      <span className="font-mono" translate="no">
                        {o.name}
                      </span>
                    </span>
                    <span className="ml-4 type-nano text-tertiary" translate="no">
                      {o.kind}
                    </span>
                  </td>
                  <td className="hidden px-4 py-2 align-top sm:table-cell">
                    {chain.length > 0 ? (
                      <span className="flex flex-wrap items-center gap-1 text-xs text-muted-foreground" translate="no">
                        {chain[0]!.name}
                        <span className="text-tertiary">› {tabOf(o)}</span>
                      </span>
                    ) : (
                      <span className="text-xs text-muted-foreground">側邊欄「物件」› {o.role}</span>
                    )}
                  </td>
                  <td className="px-4 py-2 align-top">
                    <RuleBadge o={o} />
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </section>
    </div>
  )
}

function ObjectPage({ project, o }: { project: string; o: Obj }) {
  const select = useSelect()
  const { health, reason } = rollup(o)
  const kids = surfaced(idOf(o))
  const roles = [...new Set(kids.map((k) => k.role))]
  const [tab, setTab] = useState<string>("overview")
  const p = place(o)
  const chain = chainOf(o)
  const RootIcon = o.root === "資料庫" ? DatabaseIcon : CubeIcon
  return (
    <StoreShell
      project={project}
      icon={<RootIcon className="size-5" aria-hidden="true" />}
      name={o.name}
      state={
        <StatusPill health={health}>
          {{ ok: "正常", warn: "需要注意", fail: "失敗", progress: "進行中", idle: "沒有狀態" }[health]}
          {reason ? <span className="ml-1 text-xs opacity-70">{reason}</span> : null}
        </StatusPill>
      }
      kind={`${o.kind} · ${o.group || "core"}`}
      created={null}
      updatedAt={Date.now()}
      failed={false}
      actions={null}
      banner={
        <div className="-mt-2 mb-3 flex flex-col gap-2">
          {chain.length > 0 ? (
            <nav className="flex flex-wrap items-center gap-1" aria-label="上層">
              {chain.map((c) => (
                <span key={idOf(c)} className="flex items-center gap-1">
                  <button
                    type="button"
                    onClick={() => select(idOf(c))}
                    className="rounded px-1 font-mono text-xs text-muted-foreground underline-offset-2 hover:bg-hover hover:text-foreground hover:underline"
                    translate="no"
                  >
                    {c.kind} {c.name}
                  </button>
                  <CaretRightIcon className="size-3 text-muted-foreground" aria-hidden="true" />
                </span>
              ))}
              <span className="font-mono text-xs font-medium" translate="no">
                {o.kind} {o.name}
              </span>
            </nav>
          ) : null}
          {p.rule === 3 || p.rule === 1 || p.rule === 2 ? (
            <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
              <span>為什麼在這裡</span>
              <RuleBadge o={o} />
              {p.rule === 3 && p.note ? <span>{p.note}</span> : null}
            </div>
          ) : null}
        </div>
      }
      tab={tab}
      onTab={setTab}
      tabsLabel="物件頁面"
      tabs={[
        {
          id: "overview",
          icon: InfoIcon,
          label: "概覽",
          render: () => (
            <Card title={kids.length > 0 ? "底下的物件" : "底下沒有物件"}>
              {roles.map((role) => {
                const items = kids.filter((k) => k.role === role)
                const sub = rollupOf(items)
                return (
                  <button
                    key={role}
                    type="button"
                    onClick={() => setTab(role)}
                    className="flex items-center gap-2 border-t border-rule py-2 text-left text-sm first:border-t-0 hover:underline"
                  >
                    <StatusDot health={sub} />
                    <span className="font-medium">{role}</span>
                    <span className="type-nano text-tertiary">{items.length} 個</span>
                  </button>
                )
              })}
            </Card>
          ),
        },
        ...roles.map((role) => ({
          id: role,
          icon: ROLE_ICON[role] ?? CubeIcon,
          label: role,
          mark: rollupOf(kids.filter((k) => k.role === role)) === "fail" ? <StatusDot health="fail" /> : undefined,
          render: () => (
            <Card title={role}>
              <Tree items={kids.filter((k) => k.role === role)} depth={0} root={o} />
            </Card>
          ),
        })),
      ]}
    />
  )
}

const rollupOf = (items: Obj[]): Health => {
  const runs = items.filter((i) => i.run).sort((a, b) => a.age - b.age)
  return [...items.filter((i) => !i.run), ...runs.slice(0, 1)]
    .map((i) => rollup(i).health)
    .reduce(worst, "ok" as Health)
}

function Card({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-1 rounded-xl border border-v2-border bg-card p-4">
      <h2 className="mb-2 type-label">{title}</h2>
      {children}
    </section>
  )
}

const SHOWN_RUNS = 2

function Tree({ items, depth, root }: { items: Obj[]; depth: number; root: Obj }) {
  const select = useSelect()
  const [all, setAll] = useState(false)
  const fixed = items.filter((i) => !i.run)
  const runs = items.filter((i) => i.run).sort((a, b) => a.age - b.age)
  const shown = [...fixed, ...(all ? runs : runs.slice(0, SHOWN_RUNS))]
  return (
    <ul className={cn("flex flex-col", depth > 0 && "ml-3 border-l border-rule pl-3")}>
      {shown.map((o) => {
        const kids = nested(idOf(o))
        const { health, reason } = rollup(o)
        const via = parentOf(o)
        const on = depth === 0 && via && idOf(via) !== idOf(root) ? via : undefined
        return (
          <li key={idOf(o)} className="flex flex-col border-t border-rule first:border-t-0">
            <button
              type="button"
              onClick={() => select(idOf(o))}
              className="flex flex-col gap-0.5 py-2 text-left hover:bg-hover"
            >
              <span className="flex min-w-0 items-center gap-2 text-sm">
                <StatusDot health={health} />
                <span className="truncate font-mono" translate="no">
                  {o.run ? `${o.kind} ${ago(o.age)}` : o.name}
                </span>
                <span className="shrink-0 type-nano text-tertiary" translate="no">
                  {o.run ? o.name : o.kind}
                </span>
              </span>
              <span className="ml-4 flex flex-wrap items-center gap-2">
                {on ? (
                  <span className="type-nano text-muted-foreground" translate="no">
                    在 {on.kind} {on.name} 上
                  </span>
                ) : null}
                <RuleBadge o={o} />
                {reason && health !== "ok" ? <span className="type-nano text-fail-strong">{reason}</span> : null}
              </span>
            </button>
            {kids.length > 0 ? <Tree items={kids} depth={depth + 1} root={root} /> : null}
          </li>
        )
      })}
      {runs.length > SHOWN_RUNS ? (
        <li className="border-t border-rule py-2">
          <button type="button" onClick={() => setAll(!all)} className="text-xs text-muted-foreground hover:underline">
            {all ? "收起" : `較早的 ${runs.length - SHOWN_RUNS} 筆`}
          </button>
        </li>
      ) : null}
    </ul>
  )
}
