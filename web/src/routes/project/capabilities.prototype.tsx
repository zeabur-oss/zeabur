// PROTOTYPE (throwaway, branch proto/objects-page): ?variant=J shows the fixed capability tabs of
// #1350. The data below stands for what the server would send after placing every object; it is
// made up, not read from the cluster.
import { Link } from "@tanstack/react-router"
import { useState } from "react"
import ArchiveIcon from "~icons/ph/archive"
import CircleDashedIcon from "~icons/ph/circle-dashed"
import ArrowsOutSimpleIcon from "~icons/ph/arrows-out-simple"
import CaretRightIcon from "~icons/ph/caret-right"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import CubeIcon from "~icons/ph/cube"
import DatabaseIcon from "~icons/ph/database"
import GlobeIcon from "~icons/ph/globe"
import InfoIcon from "~icons/ph/info"
import ListBulletsIcon from "~icons/ph/list-bullets"
import SlidersIcon from "~icons/ph/sliders"

import { Panel } from "@/components/bits"
import { StatusDot, StatusPill } from "@/components/status"
import type { Icon } from "@/lib/icon"
import { cn } from "@/lib/utils"
import type { Health } from "@/model/service"
import { StoreShell } from "@/routes/store/shell"
import { SidebarItem, SidebarSection } from "@zeabur-oss/design-system/components/sidebar"

/** The objects behind a row, shown only when the row is opened. */
type Source = { object: string; via: string }
type Run = { health: Health; age: number; took?: string; size?: string; why?: string; source: Source }
type Schedule = { title: string; target: string; by: string; when: string; runs: Run[]; source: Source }
type Item = { title: string; detail: string; health: Health; note?: string; source: Source }

type Tab = "domains" | "scaling" | "variables" | "backups" | "runs"
type Root = {
  id: string
  name: string
  type: "service" | "database"
  kind: string
  role: string
  part: Item[]
  domains?: Item[]
  scaling?: Item[]
  variables?: Item[]
  backups?: { schedules: Schedule[]; manual: Run[]; restores: Run[] }
  runs?: { schedule: string; list: Run[] }
}

const TABS: Record<Tab, [string, Icon]> = {
  domains: ["網域", GlobeIcon],
  scaling: ["擴展", ArrowsOutSimpleIcon],
  variables: ["變數", SlidersIcon],
  backups: ["備份", ArchiveIcon],
  runs: ["執行紀錄", ClockCounterClockwiseIcon],
}
/** Which tabs a root has depends on its type only, never on what happens to exist. */
const TABS_OF = (r: Root): Tab[] =>
  r.type === "database"
    ? ["backups", "scaling", "variables"]
    : r.kind === "CronJob"
      ? ["runs", "variables", "backups"]
      : ["domains", "scaling", "variables", "backups"]

const run = (health: Health, age: number, object: string, via: string, extra: Partial<Run> = {}): Run => ({
  health,
  age,
  source: { object, via },
  ...extra,
})

const ROOTS: Root[] = [
  {
    id: "storefront",
    name: "storefront",
    type: "service",
    kind: "Deployment",
    role: "網站",
    part: [
      { title: "Service storefront", detail: "叢集內的連線位址", health: "ok", source: { object: "Service storefront", via: "spec.selector 選到這個服務" } },
    ],
    domains: [
      {
        title: "shop.example.com",
        detail: "憑證簽發中，等待 HTTP-01 驗證",
        health: "warn",
        note: "12 分鐘前開始",
        source: { object: "Ingress storefront → Certificate storefront-tls → Challenge storefront-tls-1-3920-11", via: "Ingress 的 backend 指向這個服務；Certificate 由 Ingress 建立" },
      },
    ],
    scaling: [
      {
        title: "依每秒請求數自動擴展",
        detail: "2 到 10 個副本，目前 3 個",
        health: "ok",
        source: { object: "ScaledObject storefront（KEDA）→ HorizontalPodAutoscaler keda-hpa-storefront", via: "catalog 宣告：spec.scaleTargetRef" },
      },
    ],
    variables: [
      { title: "storefront-env", detail: "設定檔，6 個變數", health: "ok", source: { object: "ConfigMap storefront-env", via: "envFrom 引用" } },
      {
        title: "stripe-keys",
        detail: "機密變數，從 External Secrets 同步",
        health: "ok",
        note: "5 分鐘前同步",
        source: { object: "ExternalSecret stripe-keys → Secret stripe-keys", via: "envFrom 引用 Secret；catalog 宣告 ExternalSecret 的 spec.target.name" },
      },
    ],
    backups: {
      schedules: [
        {
          title: "磁碟 uploads",
          target: "uploads",
          by: "K8up",
          when: "每天 03:00",
          source: { object: "Schedule uploads（K8up）", via: "catalog 宣告：選到沒有 k8up.io/backup=false 的磁碟" },
          runs: [
            run("ok", 45, "Backup uploads-x7k2 → Job backup-uploads-x7k2-0", "由 Schedule 建立", { took: "2 分 10 秒", size: "1.2 GiB" }),
            run("ok", 1485, "Backup uploads-p9d1", "由 Schedule 建立", { took: "2 分 02 秒", size: "1.2 GiB" }),
            run("ok", 2925, "Backup uploads-a1c0", "由 Schedule 建立", { took: "1 分 58 秒", size: "1.1 GiB" }),
          ],
        },
      ],
      manual: [],
      restores: [run("ok", 5800, "Restore uploads-1130（K8up）", "catalog 宣告：spec 指向磁碟 uploads", { took: "6 分 40 秒" })],
    },
  },
  {
    id: "mailer",
    name: "mailer",
    type: "service",
    kind: "Deployment",
    role: "背景工作",
    part: [],
    variables: [{ title: "mailer-env", detail: "設定檔，3 個變數", health: "ok", source: { object: "ConfigMap mailer-env", via: "envFrom 引用" } }],
  },
  {
    id: "sitemap",
    name: "sitemap",
    type: "service",
    kind: "CronJob",
    role: "排程工作",
    part: [],
    runs: {
      schedule: "每小時第 0 分",
      list: [
        run("ok", 50, "Job sitemap-29123", "由 CronJob 建立", { took: "18 秒" }),
        run("ok", 110, "Job sitemap-29122", "由 CronJob 建立", { took: "21 秒" }),
        run("fail", 170, "Job sitemap-29121", "由 CronJob 建立", { took: "4 秒", why: "結束代碼 1" }),
      ],
    },
  },
  {
    id: "shop-db",
    name: "shop-db",
    type: "database",
    kind: "MariaDB",
    role: "MariaDB",
    part: [
      { title: "StatefulSet shop-db", detail: "1 個副本", health: "ok", source: { object: "StatefulSet shop-db", via: "由 MariaDB 建立" } },
      { title: "Service shop-db", detail: "連線位址", health: "ok", source: { object: "Service shop-db", via: "由 MariaDB 建立" } },
    ],
    backups: {
      schedules: [
        {
          title: "每晚備份",
          target: "shop-db",
          by: "mariadb-operator",
          when: "每天 02:00",
          source: { object: "Backup shop-db-nightly → CronJob shop-db-nightly", via: "catalog 宣告：spec.mariaDbRef.name" },
          runs: [
            run("fail", 360, "Job shop-db-nightly-29123", "由 CronJob 建立", { took: "41 秒", why: "S3 拒絕寫入（AccessDenied）" }),
            run("ok", 1800, "Job shop-db-nightly-29122", "由 CronJob 建立", { took: "3 分 12 秒", size: "840 MiB" }),
          ],
        },
      ],
      manual: [
        run("fail", 20000, "Backup shop-db-manual-1120", "catalog 宣告：spec.mariaDbRef.name", { why: "BackoffLimitExceeded" }),
        run("fail", 43000, "Backup shop-db-manual-1103", "catalog 宣告：spec.mariaDbRef.name", { why: "BackoffLimitExceeded" }),
      ],
      restores: [],
    },
  },
  {
    id: "orders-db",
    name: "orders-db",
    type: "database",
    kind: "Cluster",
    role: "PostgreSQL",
    part: [
      { title: "Pooler orders-db-rw", detail: "連線池，PgBouncer", health: "ok", source: { object: "Pooler orders-db-rw", via: "catalog 宣告：spec.cluster.name（屬於資料庫本身，不是分頁）" } },
    ],
    backups: {
      schedules: [
        {
          title: "每日備份",
          target: "orders-db",
          by: "CloudNativePG",
          when: "每天 04:00",
          source: { object: "ScheduledBackup orders-db-daily", via: "catalog 宣告：spec.cluster.name" },
          runs: [
            run("ok", 300, "Backup orders-db-daily-20261203", "由 ScheduledBackup 建立", { took: "4 分 30 秒", size: "2.3 GiB" }),
            run("ok", 1740, "Backup orders-db-daily-20261202", "由 ScheduledBackup 建立", { took: "4 分 12 秒", size: "2.3 GiB" }),
          ],
        },
      ],
      manual: [run("ok", 9000, "Backup orders-db-before-migration", "catalog 宣告：spec.cluster.name", { took: "4 分 01 秒", size: "2.2 GiB" })],
      restores: [],
    },
  },
]

type Other = { name: string; kind: string; from: string; columns: [string, string][]; health: Health; why?: string; age: number }
const OTHERS: Other[] = [
  { name: "legacy-db-final", kind: "Backup", from: "k8s.mariadb.com", columns: [["狀態", "Failed"], ["MariaDB", "legacy-db"]], health: "fail", why: "指向的 MariaDB legacy-db 已經不在", age: 60000 },
  { name: "redirect-https", kind: "Middleware", from: "traefik.io", columns: [], health: "idle", age: 7000 },
  { name: "hello", kind: "Widget", from: "example.com", columns: [["Size", "3"]], health: "idle", age: 2000 },
]

const RANK: Record<Health, number> = { fail: 4, warn: 3, progress: 2, idle: 1, ok: 0 }
const worst = (hs: Health[]): Health => hs.reduce<Health>((a, b) => (RANK[b] > RANK[a] ? b : a), "ok")
const ago = (m: number) =>
  m < 60 ? `${m} 分鐘前` : m < 1440 ? `${Math.round(m / 60)} 小時前` : `${Math.round(m / 1440)} 天前`

/** A tab's state: every item, but only the newest run of each schedule. Manual runs count only when newest of all. */
function tabState(r: Root, tab: Tab): { health: Health; reason?: string } {
  if (tab === "backups" && r.backups) {
    const newest = r.backups.schedules.flatMap((s) => (s.runs[0] ? [{ s, run: s.runs[0] }] : []))
    const lastScheduled = Math.min(...newest.map((n) => n.run.age))
    const manual = r.backups.manual[0]
    const counted = [...newest.map((n) => n.run), ...(manual && manual.age < lastScheduled ? [manual] : [])]
    const bad = newest.find((n) => n.run.health !== "ok")
    return { health: worst(counted.map((c) => c.health)), reason: bad ? `${bad.s.title}失敗` : undefined }
  }
  if (tab === "runs" && r.runs) {
    const last = r.runs.list[0]
    return { health: last?.health ?? "idle", reason: last && last.health !== "ok" ? "最近一次失敗" : undefined }
  }
  const items = (r[tab as "domains" | "scaling" | "variables"] ?? []) as Item[]
  const bad = items.find((i) => i.health !== "ok")
  return { health: worst(items.map((i) => i.health)), reason: bad ? bad.detail.split("，")[0] : undefined }
}

function rootState(r: Root) {
  const states = TABS_OF(r).map((t) => ({ t, ...tabState(r, t) }))
  const bad = states.filter((s) => s.health !== "ok" && s.health !== "idle").sort((a, b) => RANK[b.health] - RANK[a.health])[0]
  return { health: bad?.health ?? "ok", reason: bad ? `${TABS[bad.t][0]}：${bad.reason ?? ""}` : undefined }
}

// ---------- sidebar ----------

export function CapabilitySidebar({ project, selected }: { project: string; selected?: string }) {
  const item = (r: Root) => {
    const { health } = rootState(r)
    return (
      <SidebarItem
        key={r.id}
        current={selected === r.id}
        render={<Link to="/projects/$project/objects" params={{ project }} search={{ variant: "J", object: r.id }} />}
        trailing={
          <span className="flex items-center gap-1.5 type-nano text-tertiary">
            {r.role}
            {health === "ok" ? null : <StatusDot health={health} />}
          </span>
        }
      >
        <span className="truncate" translate="no">
          {r.name}
        </span>
      </SidebarItem>
    )
  }
  const othersFail = OTHERS.some((o) => o.health === "fail")
  return (
    <>
      <SidebarSection title="服務">{ROOTS.filter((r) => r.type === "service").map(item)}</SidebarSection>
      <SidebarSection title="資料庫">{ROOTS.filter((r) => r.type === "database").map(item)}</SidebarSection>
      <SidebarSection title="進階">
        <SidebarItem
          icon={<ListBulletsIcon aria-hidden="true" />}
          current={selected === undefined}
          render={<Link to="/projects/$project/objects" params={{ project }} search={{ variant: "J" }} />}
          trailing={
            <span className="flex items-center gap-1.5 type-nano text-tertiary">
              {OTHERS.length}
              {othersFail ? <StatusDot health="fail" /> : null}
            </span>
          }
        >
          其他資源
        </SidebarItem>
      </SidebarSection>
    </>
  )
}

// ---------- pages ----------

export function CapabilityDemo({ project, selected }: { project: string; selected?: string }) {
  const root = ROOTS.find((r) => r.id === selected)
  return root ? <RootPage key={root.id} project={project} r={root} /> : <OtherResources />
}

const WORD: Record<Health, string> = { ok: "正常", warn: "需要注意", fail: "失敗", progress: "進行中", idle: "沒有狀態" }

function RootPage({ project, r }: { project: string; r: Root }) {
  const [tab, setTab] = useState<"overview" | Tab>("overview")
  const { health, reason } = rootState(r)
  const Glyph = r.type === "database" ? DatabaseIcon : CubeIcon
  return (
    <StoreShell
      project={project}
      icon={<Glyph className="size-5" aria-hidden="true" />}
      name={r.name}
      state={
        <StatusPill health={health}>
          {WORD[health]}
          {reason ? <span className="ml-1 text-xs opacity-70">{reason}</span> : null}
        </StatusPill>
      }
      kind={r.role}
      created={null}
      updatedAt={Date.now()}
      failed={false}
      actions={null}
      tab={tab}
      onTab={setTab}
      tabsLabel="服務頁面"
      tabs={[
        { id: "overview" as const, icon: InfoIcon, label: "概覽", render: () => <Overview r={r} onTab={setTab} /> },
        ...TABS_OF(r).map((t) => {
          const s = tabState(r, t)
          return {
            id: t,
            icon: TABS[t][1],
            label: TABS[t][0],
            mark: s.health === "fail" || s.health === "warn" ? <StatusDot health={s.health} /> : undefined,
            render: () => <TabBody r={r} tab={t} />,
          }
        }),
      ]}
    />
  )
}

function Overview({ r, onTab }: { r: Root; onTab: (t: Tab) => void }) {
  return (
    <div className="flex flex-col gap-4">
      <Panel title="狀態" bodyClassName="p-0">
        <ul>
          {TABS_OF(r).map((t) => {
            const s = tabState(r, t)
            return (
              <li key={t} className="border-t border-rule first:border-t-0">
                <button type="button" onClick={() => onTab(t)} className="flex w-full items-center gap-3 px-5 py-3 text-left text-sm hover:bg-hover">
                  <StatusDot health={summaryHealth(r, t, s.health)} />
                  <span className="w-16 shrink-0 font-medium">{TABS[t][0]}</span>
                  <span className="min-w-0 flex-1 truncate text-muted-foreground">{summary(r, t, s.reason)}</span>
                  <CaretRightIcon className="size-3.5 shrink-0 text-tertiary" aria-hidden="true" />
                </button>
              </li>
            )
          })}
        </ul>
      </Panel>
      {r.part.length > 0 ? (
        <Panel title="組成" bodyClassName="p-0">
          <ItemList items={r.part} />
        </Panel>
      ) : null}
    </div>
  )
}

const empty = (r: Root, t: Tab) =>
  t === "backups" ? (r.backups ? undefined : "沒有備份排程") : t === "runs" ? undefined : ((r[t] as Item[] | undefined) ?? []).length === 0 ? "沒有設定" : undefined

const summaryHealth = (r: Root, t: Tab, h: Health): Health => (empty(r, t) ? "idle" : h)

function summary(r: Root, t: Tab, reason?: string) {
  if (reason) return reason
  if (empty(r, t)) return empty(r, t)
  if (t === "backups" && r.backups) {
    const last = r.backups.schedules.flatMap((s) => s.runs)[0]
    return `${r.backups.schedules.length} 個排程${last ? `，最近一次 ${ago(last.age)}成功` : ""}`
  }
  if (t === "runs" && r.runs) return `${r.runs.schedule}，最近一次 ${ago(r.runs.list[0]!.age)}`
  return ((r[t] as Item[]) ?? []).map((i) => i.title).join("、")
}

function TabBody({ r, tab }: { r: Root; tab: Tab }) {
  if (tab === "backups") return <Backups r={r} />
  if (tab === "runs" && r.runs)
    return (
      <Panel title={`執行紀錄 · ${r.runs.schedule}`} bodyClassName="p-0">
        <RunList runs={r.runs.list} />
      </Panel>
    )
  const items = (r[tab as "domains" | "scaling" | "variables"] ?? []) as Item[]
  return (
    <Panel title={TABS[tab][0]} bodyClassName="p-0">
      {items.length > 0 ? <ItemList items={items} /> : <Empty tab={tab} />}
    </Panel>
  )
}

function Empty({ tab }: { tab: Tab }) {
  const hint: Record<Tab, string> = {
    domains: "還沒有網域。加入網域後，憑證會自動簽發。",
    scaling: "固定副本數。要依流量擴展，先到元件頁安裝 KEDA。",
    variables: "還沒有變數。",
    backups: "還沒有備份排程。服務有磁碟時，可以裝 K8up 或 Velero 來備份。",
    runs: "還沒有執行過。",
  }
  return (
    <p className="flex items-center gap-2 px-5 py-6 text-sm text-muted-foreground">
      <CircleDashedIcon className="size-4 shrink-0" aria-hidden="true" />
      {hint[tab]}
    </p>
  )
}

function Backups({ r }: { r: Root }) {
  if (!r.backups) return <Panel title="備份" bodyClassName="p-0"><Empty tab="backups" /></Panel>
  const { schedules, manual, restores } = r.backups
  return (
    <div className="flex flex-col gap-4">
      {schedules.map((s) => (
        <Panel
          key={s.title}
          title={s.title}
          action={
            <span className="type-nano text-tertiary">
              {s.when} · {s.by}
            </span>
          }
          bodyClassName="p-0"
        >
          <RunList runs={s.runs} />
          <details className="border-t border-rule px-5 py-2">
            <summary className="cursor-pointer type-nano text-tertiary">設定從哪來</summary>
            <Source source={s.source} className="pt-1" />
          </details>
        </Panel>
      ))}
      {manual.length > 0 ? (
        <Panel title="手動備份" bodyClassName="p-0">
          <RunList runs={manual} settledBefore={Math.min(...schedules.flatMap((s) => s.runs.slice(0, 1).map((x) => x.age)))} />
        </Panel>
      ) : null}
      {restores.length > 0 ? (
        <Panel title="還原紀錄" bodyClassName="p-0">
          <RunList runs={restores} />
        </Panel>
      ) : null}
    </div>
  )
}

/** Failed runs older than `settledBefore` minutes are shown muted: a newer scheduled run has replaced them. */
function RunList({ runs, settledBefore = Infinity }: { runs: Run[]; settledBefore?: number }) {
  return (
    <ul>
      {runs.map((x) => (
        <li key={x.source.object} className="border-t border-rule first:border-t-0">
          <details className="group">
            <summary className="flex cursor-pointer list-none items-center gap-3 px-5 py-2.5 text-sm hover:bg-hover">
              <StatusDot health={x.age < settledBefore ? x.health : "idle"} />
              <span className="w-24 shrink-0">{ago(x.age)}</span>
              <span className={cn("min-w-0 flex-1 truncate", x.health === "fail" && x.age < settledBefore ? "text-fail-strong" : "text-muted-foreground")}>
                {x.health === "fail" ? (x.why ?? "失敗") : [x.took, x.size].filter(Boolean).join(" · ")}
              </span>
              <CaretRightIcon className="size-3.5 shrink-0 text-tertiary transition-transform group-open:rotate-90" aria-hidden="true" />
            </summary>
            <Source source={x.source} className="px-5 pb-3 pl-10" />
          </details>
        </li>
      ))}
    </ul>
  )
}

function ItemList({ items }: { items: Item[] }) {
  return (
    <ul>
      {items.map((i) => (
        <li key={i.title} className="border-t border-rule first:border-t-0">
          <details className="group">
            <summary className="flex cursor-pointer list-none items-start gap-3 px-5 py-3 text-sm hover:bg-hover">
              <StatusDot health={i.health} className="mt-1.5" />
              <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="truncate font-medium" translate="no">
                  {i.title}
                </span>
                <span className={cn("text-xs", i.health === "warn" ? "text-foreground" : "text-muted-foreground")}>
                  {i.detail}
                  {i.note ? <span className="text-tertiary"> · {i.note}</span> : null}
                </span>
              </span>
              <CaretRightIcon className="mt-1 size-3.5 shrink-0 text-tertiary transition-transform group-open:rotate-90" aria-hidden="true" />
            </summary>
            <Source source={i.source} className="px-5 pb-3 pl-10" />
          </details>
        </li>
      ))}
    </ul>
  )
}

function Source({ source, className }: { source: Source; className?: string }) {
  return (
    <p className={cn("flex flex-col gap-0.5 type-nano text-tertiary", className)}>
      <span className="font-mono" translate="no">
        {source.object}
      </span>
      <span>{source.via}</span>
    </p>
  )
}

function OtherResources() {
  return (
    <div className="mx-auto flex w-full max-w-4xl flex-col gap-4 px-4 py-6 sm:px-8">
      <header className="flex flex-col gap-1">
        <h1 className="type-title">其他資源</h1>
        <p className="text-sm text-muted-foreground">
          放不進任何服務或資料庫的資源。通常是沒有安裝來源的自訂資源，或指向的對象已經刪掉。
        </p>
      </header>
      <Panel title={`${OTHERS.length} 個資源`} bodyClassName="p-0">
        <ul>
          {OTHERS.map((o) => (
            <li key={o.name} className="flex flex-wrap items-start gap-x-3 gap-y-1 border-t border-rule px-5 py-3 text-sm first:border-t-0">
              <StatusDot health={o.health} className="mt-1.5" />
              <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="flex flex-wrap items-baseline gap-2">
                  <span className="font-medium" translate="no">
                    {o.name}
                  </span>
                  <span className="type-nano text-tertiary" translate="no">
                    {o.kind} · {o.from}
                  </span>
                </span>
                {o.why ? <span className="text-xs text-fail-strong">{o.why}</span> : null}
                {o.columns.length > 0 ? (
                  <span className="flex flex-wrap gap-x-4 text-xs text-muted-foreground" translate="no">
                    {o.columns.map(([k, v]) => (
                      <span key={k}>
                        <span className="text-tertiary">{k}</span> {v}
                      </span>
                    ))}
                  </span>
                ) : null}
              </span>
              <span className="type-nano text-tertiary">{ago(o.age)}建立</span>
            </li>
          ))}
        </ul>
      </Panel>
    </div>
  )
}
