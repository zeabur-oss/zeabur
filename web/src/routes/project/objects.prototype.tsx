// PROTOTYPE (throwaway, branch proto/objects-page): three layouts for the Objects page, switched
// with ?variant=B|C|D. Attribution and status are guessed in the browser from names and the
// project's resource attribution; the real version gets both from the server.
import { useQueries, useQuery } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import { useEffect, useState, type ReactNode } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretLeftIcon from "~icons/ph/caret-left"
import CaretRightIcon from "~icons/ph/caret-right"
import MagnifyingGlassIcon from "~icons/ph/magnifying-glass"
import XIcon from "~icons/ph/x"

import type { Schemas } from "@/api/client"
import { databasesQuery, objectQuery, objectsQuery, projectQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { DescribeYaml } from "@/components/describe-yaml"
import { ObjectOverview } from "@/components/object-overview"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { StatusDot } from "@/components/status"
import { YamlView } from "@/components/yaml-view"
import { useT } from "@/i18n"
import CubeIcon from "~icons/ph/cube"
import FileCodeIcon from "~icons/ph/file-code"
import InfoIcon from "~icons/ph/info"
import { StatusPill } from "@/components/status"
import { StoreShell } from "@/routes/store/shell"
import { kindName } from "@/i18n/kind-name"
import { parseObjectKey } from "@/lib/objects"
import { cn } from "@/lib/utils"
import type { Health } from "@/model/service"

type Kind = Schemas.ObjectKind

export type Owner =
  | { type: "none" }
  | { type: "zeabur" }
  | { type: "service"; kind: string; name: string }
  | { type: "database"; engine: string; name: string }

export type Item = {
  key: string
  name: string
  kind: string
  group: string
  version: string
  source: string
  createdAt?: string | null
  /** The kind of its controlling owner, when it has one. */
  ownerKind?: string | null
  owner: Owner
  shared: string[]
  health: Health
  why?: string
  reason?: string
  next?: string
}

const SOURCES: Record<string, string> = {
  "k8up.io": "K8up",
  "postgresql.cnpg.io": "CloudNativePG",
  "cert-manager.io": "cert-manager",
  "acme.cert-manager.io": "cert-manager",
  "k8s.mariadb.com": "mariadb-operator",
  "external-secrets.io": "External Secrets",
  "traefik.io": "Traefik",
  "psmdb.percona.com": "Percona",
  "operator.victoriametrics.com": "VictoriaMetrics",
  "networking.k8s.io": "Kubernetes",
  "rbac.authorization.k8s.io": "Kubernetes",
}

const source = (group: string) => SOURCES[group] ?? (group ? group : "Kubernetes")

// PROTOTYPE: made-up states so every layout has something to flag.
const STUB: Record<string, { health: Health; why: string; reason?: string; next?: string }> = {
  "orders-20261025-020000": {
    health: "fail",
    why: "備份失敗（較舊，後面一次已成功）",
    reason: "Failed: pod orders-1 exited 1",
  },
  "data-redis-0-backup-nightly-1": {
    health: "fail",
    why: "備份失敗：儲存空間拒絕寫入",
    reason: "Failed: s3 PutObject 403 AccessDenied",
    next: "檢查備份儲存空間的金鑰",
  },
  "api-tls-1-3141592": { health: "progress", why: "正在驗證網域", reason: "Pending: waiting for HTTP-01" },
  "old-uploads": {
    health: "warn",
    why: "沒有任何服務在用",
    reason: "Bound, no pod mounts it",
    next: "確認沒用後刪掉，磁碟才不會繼續計費",
  },
  "shop-tls": {
    health: "fail",
    why: "憑證已過期",
    reason: "Ready=False: Expired, no Ingress refers to it",
    next: "沒有網域在用它，確認後刪掉",
  },
}

export const ownerKey = (o: Owner) =>
  o.type === "service"
    ? `service/${o.kind}/${o.name}`
    : o.type === "database"
      ? `database/${o.engine}/${o.name}`
      : o.type

const ownerName = (o: Owner) =>
  o.type === "service" || o.type === "database"
    ? o.name
    : o.type === "zeabur"
      ? "Zeabur 自己的"
      : "沒有歸屬"

export const ownerHref = (project: string, o: Owner, item?: Item) =>
  o.type === "service"
    ? `/projects/${project}/services/${o.kind}/${o.name}`
    : o.type === "database"
      ? `/projects/${project}/databases/${o.engine}/${o.name}${item?.kind === "Backup" ? "?tab=backups" : ""}`
      : undefined

/** Where the person sees this object in Zeabur, when a screen shows it. */
const whereInZeabur = (o: Owner, item: Item) => {
  if (o.type === "database") return item.kind === "Backup" ? `${o.name} 的備份分頁` : `資料庫 ${o.name}`
  if (o.type === "service") {
    if (item.kind === "Ingress" || item.kind === "Certificate" || item.kind === "Challenge")
      return `${o.name} 的網路分頁`
    if (item.kind === "ConfigMap" || item.kind === "Secret") return `${o.name} 的變數分頁`
    return `服務 ${o.name}`
  }
  return undefined
}

export function useItems(project: string, kinds: Kind[]): Item[] {
  const data = useQuery(projectQuery(project)).data
  const dbs = useQuery(databasesQuery(project)).data
  const services = data?.services ?? []
  const databases = dbs?.items ?? []
  const attributed = new Map(
    (data?.resources ?? []).map((r) => [`${r.kind}/${r.name}`, r.attribution] as const),
  )
  const candidates: { name: string; owner: Owner }[] = [
    ...services.map((s) => ({
      name: s.name,
      owner: { type: "service", kind: s.kind, name: s.name } as Owner,
    })),
    ...databases.map((d) => ({
      name: d.name,
      owner: { type: "database", engine: d.engine, name: d.name } as Owner,
    })),
  ]
  const guess = (name: string): Owner => {
    if (name.startsWith("zeabur-")) return { type: "zeabur" }
    const hits = candidates.filter(
      (c) => name === c.name || name.startsWith(`${c.name}-`) || name.includes(`-${c.name}-`),
    )
    hits.sort((a, b) => b.name.length - a.name.length)
    return hits[0]?.owner ?? { type: "none" }
  }
  const items: Item[] = []
  for (const kind of kinds) {
    for (const object of kind.items) {
      const a = attributed.get(`${kind.kind}/${object.name}`)
      const first = a?.owners[0]
      const owner: Owner = first
        ? (candidates.find((c) => c.name === first.name)?.owner ?? {
            type: "service",
            kind: first.kind,
            name: first.name,
          })
        : guess(object.name)
      const stub = STUB[object.name]
      items.push({
        key: object.id.replace(/^projects\/[^/]+\/objects\//, ""),
        name: object.name,
        kind: kind.kind,
        group: kind.group,
        version: kind.version,
        source: source(kind.group),
        createdAt: object.createdAt,
        ownerKind: object.ownerKind,
        owner,
        shared: (a?.owners ?? []).slice(1).map((o) => o.name),
        health: stub?.health ?? "ok",
        why: stub?.why,
        reason: stub?.reason,
        next: stub?.next,
      })
    }
  }
  return items
}

const kindLabels = (items: Item[]) => {
  const sources = new Map<string, Set<string>>()
  for (const i of items) sources.set(i.kind, (sources.get(i.kind) ?? new Set()).add(i.source))
  return (i: Item) => ((sources.get(i.kind)?.size ?? 0) > 1 ? `${i.kind} · ${i.source}` : i.kind)
}

const bad = (h: Health) => h === "fail" || h === "warn"

// ---------- shared bits ----------

function Chip({
  pressed,
  onClick,
  children,
}: {
  pressed: boolean
  onClick: () => void
  children: ReactNode
}) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      onClick={onClick}
      className={cn(
        "inline-flex h-8 items-center gap-1.5 rounded-lg border px-2.5 text-xs",
        pressed ? "bg-muted font-medium" : "text-muted-foreground hover:text-foreground",
      )}
    >
      {children}
    </button>
  )
}

function Search({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  return (
    <label className="flex h-8 w-full items-center gap-2 rounded-lg border bg-background px-2.5 focus-within:border-ring sm:w-64">
      <MagnifyingGlassIcon className="size-4 text-muted-foreground" aria-hidden="true" />
      <input
        type="search"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder="篩選名稱或種類"
        className="w-full bg-transparent text-sm outline-none placeholder:text-muted-foreground"
      />
    </label>
  )
}

function OwnerChip({ project, item }: { project: string; item: Item }) {
  const href = ownerHref(project, item.owner, item)
  const label =
    item.owner.type === "none" ? "沒有歸屬" : item.owner.type === "zeabur" ? "Zeabur" : item.owner.name
  const shared = item.shared.length > 0 ? ` +${item.shared.length}` : ""
  return href ? (
    <a
      href={href}
      onClick={(e) => e.stopPropagation()}
      className="truncate rounded-md border px-1.5 py-0.5 type-meta hover:bg-hover"
      title={item.shared.length ? `也被 ${item.shared.join("、")} 使用` : undefined}
    >
      {label}
      {shared}
    </a>
  ) : (
    <span
      className={cn(
        "truncate rounded-md px-1.5 py-0.5 type-meta",
        item.owner.type === "none" ? "bg-warn/15 text-foreground" : "text-muted-foreground",
      )}
    >
      {label}
    </span>
  )
}

function Row({
  project,
  item,
  label,
  showOwner,
  onOpen,
  raw = false,
}: {
  project: string
  item: Item
  label: string
  showOwner: boolean
  onOpen: (item: Item) => void
  raw?: boolean
}) {
  return (
    <button
      type="button"
      onClick={() => onOpen(item)}
      className="flex h-9 w-full items-center gap-2 px-4 text-left text-sm focus-inset hover:bg-hover"
    >
      <StatusDot health={item.health} />
      <span className="min-w-0 flex-1 truncate font-mono text-xs" translate="no">
        {item.name}
      </span>
      {item.why && bad(item.health) ? (
        <span className="hidden truncate type-meta text-fail md:inline" translate={raw ? "no" : undefined}>
          {raw ? (item.reason ?? item.why) : item.why}
        </span>
      ) : null}
      {label ? (
        <span className="hidden w-44 shrink-0 truncate text-right type-meta text-muted-foreground sm:inline" translate="no">
          {label}
        </span>
      ) : null}
      {showOwner ? (
        <span className="flex w-28 shrink-0 justify-end">
          <OwnerChip project={project} item={item} />
        </span>
      ) : null}
      <Ago iso={item.createdAt ?? undefined} className="w-20 shrink-0 text-right type-meta text-muted-foreground" />
    </button>
  )
}

/** The detail panel: where to see it in Zeabur first, the YAML behind a button. */
function Detail({
  project,
  item,
  label,
  onClose,
  onYaml,
}: {
  project: string
  item: Item
  label: string
  onClose: () => void
  onYaml: () => void
}) {
  const where = whereInZeabur(item.owner, item)
  const href = ownerHref(project, item.owner, item)
  return (
    <aside className="fixed inset-y-0 right-0 z-40 flex w-full max-w-md flex-col gap-4 border-l bg-background p-5 shadow-xl">
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <p className="truncate font-mono text-sm font-medium" translate="no">
            {item.name}
          </p>
          <p className="type-meta text-muted-foreground">{label}</p>
        </div>
        <button type="button" onClick={onClose} aria-label="關閉" className="rounded p-1 hover:bg-muted">
          <XIcon className="size-4" aria-hidden="true" />
        </button>
      </div>
      {where && href ? (
        <a
          href={href}
          className="flex items-center gap-3 rounded-xl border bg-muted/40 p-3 hover:bg-hover"
        >
          <div className="min-w-0 flex-1">
            <p className="type-meta text-muted-foreground">在 Zeabur 哪裡看</p>
            <p className="text-sm font-medium">{where}</p>
          </div>
          <ArrowSquareOutIcon className="size-4 text-muted-foreground" aria-hidden="true" />
        </a>
      ) : (
        <div className="rounded-xl border border-dashed p-3">
          <p className="text-sm font-medium">Zeabur 沒有對應的畫面</p>
          <p className="type-meta text-muted-foreground">
            {item.owner.type === "zeabur"
              ? "這是 Zeabur 自己建立的物件，通常不用動它。"
              : "沒有服務或資料庫用到它。如果是留下來的舊物件，可以刪掉。"}
          </p>
        </div>
      )}
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 text-sm">
        <dt className="text-muted-foreground">狀態</dt>
        <dd className="flex items-center gap-2">
          <StatusDot health={item.health} />
          {item.why ?? "正常"}
        </dd>
        <dt className="text-muted-foreground">歸屬</dt>
        <dd>
          {ownerName(item.owner)}
          {item.shared.length ? `，也被 ${item.shared.join("、")} 使用` : ""}
        </dd>
        <dt className="text-muted-foreground">來源</dt>
        <dd>{item.source}</dd>
        <dt className="text-muted-foreground">建立</dt>
        <dd>
          <Ago iso={item.createdAt ?? undefined} />
        </dd>
      </dl>
      <button
        type="button"
        onClick={onYaml}
        className="self-start rounded-lg border px-3 py-1.5 text-sm hover:bg-hover"
      >
        看 YAML 和事件
      </button>
    </aside>
  )
}

type Props = {
  project: string
  kinds: Kind[]
  onYaml: (key: string) => void
}

function useDetail(project: string, labelOf: (i: Item) => string, onYaml: (key: string) => void) {
  const [open, setOpen] = useState<Item>()
  const panel = open ? (
    <Detail
      project={project}
      item={open}
      label={labelOf(open)}
      onClose={() => setOpen(undefined)}
      onYaml={() => {
        setOpen(undefined)
        onYaml(open.key)
      }}
    />
  ) : null
  return [setOpen, panel] as const
}

const matches = (q: string, i: Item) => {
  const n = q.trim().toLowerCase()
  return !n || i.name.toLowerCase().includes(n) || i.kind.toLowerCase().includes(n)
}

function Attention({
  project,
  items,
  onOpen,
}: {
  project: string
  items: Item[]
  onOpen: (item: Item) => void
}) {
  const attention = items.filter((i) => bad(i.health))
  const show = onOpen
  return (
    <>
      {attention.length ? (
        <div className="rounded-xl border border-fail/40 bg-fail/5 p-3">
          <p className="mb-2 text-sm font-medium">需要注意（{attention.length}）</p>
          <ul className="flex flex-col gap-1">
            {attention.map((i) => (
              <li key={i.key}>
                <button
                  type="button"
                  onClick={() => show(i)}
                  className="flex w-full items-center gap-2 rounded-md px-2 py-1 text-left text-sm hover:bg-hover"
                >
                  <StatusDot health={i.health} />
                  <span className="font-medium">{i.why}</span>
                  <span className="truncate font-mono text-xs text-muted-foreground" translate="no">
                    {i.name}
                  </span>
                  <span className="ml-auto">
                    <OwnerChip project={project} item={i} />
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
    </>
  )
}

// ---------- B: grouped by owner ----------

export function VariantB({ project, kinds, onYaml, attention = false }: Props & { attention?: boolean }) {
  const items = useItems(project, kinds)
  const labelOf = kindLabels(items)
  const [q, setQ] = useState("")
  const [problems, setProblems] = useState(false)
  const [byKind, setByKind] = useState(false)
  const [open, setOpen] = useState<Set<string>>(new Set(["none"]))
  const [show, panel] = useDetail(project, labelOf, onYaml)
  const shown = items.filter((i) => matches(q, i) && (!problems || bad(i.health)))
  const groups = new Map<string, { title: ReactNode; items: Item[]; order: number }>()
  for (const i of shown) {
    const key = byKind ? labelOf(i) : ownerKey(i.owner)
    const order = byKind ? 1 : i.owner.type === "none" ? 0 : i.owner.type === "zeabur" ? 3 : i.owner.type === "database" ? 2 : 1
    const g = groups.get(key) ?? { title: byKind ? labelOf(i) : ownerName(i.owner), items: [], order }
    g.items.push(i)
    groups.set(key, g)
  }
  const sorted = [...groups.entries()].sort(
    ([, x], [, y]) => x.order - y.order || String(x.title).localeCompare(String(y.title)),
  )
  return (
    <>
      {attention ? <Attention project={project} items={items} onOpen={show} /> : null}
      <div className="flex flex-wrap items-center gap-2">
        <Search value={q} onChange={setQ} />
        {attention ? null : (
          <Chip pressed={problems} onClick={() => setProblems(!problems)}>
            有問題的
            <span className="tabular-nums text-muted-foreground">{items.filter((i) => bad(i.health)).length}</span>
          </Chip>
        )}
        <div className="ml-auto inline-flex rounded-lg border p-0.5 text-xs">
          {[false, true].map((k) => (
            <button
              key={String(k)}
              type="button"
              onClick={() => setByKind(k)}
              className={cn("rounded-md px-2.5 py-1", byKind === k ? "bg-muted font-medium" : "text-muted-foreground")}
            >
              {k ? "依種類" : "依歸屬"}
            </button>
          ))}
        </div>
      </div>
      <div className="flex flex-col overflow-hidden rounded-xl border border-v2-border bg-card">
        {sorted.map(([key, g]) => {
          const expanded = open.has(key) || problems || q.trim() !== ""
          const failing = g.items.filter((i) => bad(i.health)).length
          return (
            <section key={key} className="border-b last:border-b-0">
              <button
                type="button"
                onClick={() => {
                  const next = new Set(open)
                  if (next.has(key)) next.delete(key)
                  else next.add(key)
                  setOpen(next)
                }}
                className={cn(
                  "flex h-11 w-full items-center gap-2 px-4 text-left",
                  key === "none" && !byKind ? "bg-warn/10" : "bg-muted/30",
                )}
              >
                {expanded ? (
                  <CaretDownIcon className="size-3 text-muted-foreground" aria-hidden="true" />
                ) : (
                  <CaretRightIcon className="size-3 text-muted-foreground" aria-hidden="true" />
                )}
                <span className="text-sm font-medium">{g.title}</span>
                {key === "none" && !byKind ? (
                  <span className="type-meta text-muted-foreground">側邊欄不顯示的物件</span>
                ) : null}
                <span className="ml-auto flex items-center gap-2 type-meta text-muted-foreground tabular-nums">
                  {failing ? (
                    <span className="flex items-center gap-1 text-fail">
                      <StatusDot health="fail" />
                      {failing}
                    </span>
                  ) : null}
                  {g.items.length}
                </span>
              </button>
              {expanded
                ? g.items.map((i) => (
                    <Row key={i.key} project={project} item={i} label={labelOf(i)} showOwner={byKind} onOpen={show} />
                  ))
                : null}
            </section>
          )
        })}
      </div>
      {panel}
    </>
  )
}

// ---------- C: problems first, one flat table with facets ----------

export function VariantC({ project, kinds, onYaml }: Props) {
  const items = useItems(project, kinds)
  const labelOf = kindLabels(items)
  const [q, setQ] = useState("")
  const [owner, setOwner] = useState<string>()
  const [kind, setKind] = useState<string>()
  const [show, panel] = useDetail(project, labelOf, onYaml)
  const owners = new Map<string, { o: Owner; n: number }>()
  for (const i of items) {
    const k = ownerKey(i.owner)
    owners.set(k, { o: i.owner, n: (owners.get(k)?.n ?? 0) + 1 })
  }
  const kindCounts = new Map<string, number>()
  for (const i of items) kindCounts.set(labelOf(i), (kindCounts.get(labelOf(i)) ?? 0) + 1)
  const shown = items
    .filter((i) => matches(q, i) && (!owner || ownerKey(i.owner) === owner) && (!kind || labelOf(i) === kind))
    .sort((a, b) => labelOf(a).localeCompare(labelOf(b)) || a.name.localeCompare(b.name))
  const facet = (active: boolean, onClick: () => void, label: ReactNode, n: number, key: string) => (
    <button
      key={key}
      type="button"
      onClick={onClick}
      className={cn(
        "flex w-full items-center gap-2 rounded-md px-2 py-1 text-left text-sm",
        active ? "bg-muted font-medium" : "text-muted-foreground hover:bg-hover hover:text-foreground",
      )}
    >
      <span className="min-w-0 flex-1 truncate">{label}</span>
      <span className="type-meta tabular-nums">{n}</span>
    </button>
  )
  return (
    <>
      <Attention project={project} items={items} onOpen={show} />
      <div className="flex min-h-0 gap-4">
        <nav className="hidden w-52 shrink-0 flex-col gap-4 md:flex">
          <div>
            <p className="mb-1 px-2 type-meta text-muted-foreground">歸屬</p>
            {facet(!owner, () => setOwner(undefined), "全部", items.length, "all")}
            {[...owners.entries()]
              .sort(([, a], [, b]) => (a.o.type === "none" ? -1 : b.o.type === "none" ? 1 : 0))
              .map(([k, { o, n }]) => facet(owner === k, () => setOwner(k), ownerName(o), n, k))}
          </div>
          <div>
            <p className="mb-1 px-2 type-meta text-muted-foreground">種類</p>
            {facet(!kind, () => setKind(undefined), "全部", items.length, "all")}
            {[...kindCounts.entries()]
              .sort(([a], [b]) => a.localeCompare(b))
              .map(([k, n]) => facet(kind === k, () => setKind(k), k, n, k))}
          </div>
        </nav>
        <div className="flex min-w-0 flex-1 flex-col gap-2">
          <Search value={q} onChange={setQ} />
          <div className="overflow-hidden rounded-xl border border-v2-border bg-card">
            <div className="flex h-8 items-center gap-2 border-b bg-muted/30 px-4 type-meta text-muted-foreground">
              <span className="w-1.75" />
              <span className="flex-1">名稱</span>
              <span className="hidden w-44 text-right sm:inline">種類</span>
              <span className="w-28 text-right">歸屬</span>
              <span className="w-20 text-right">建立</span>
            </div>
            {shown.map((i) => (
              <Row key={i.key} project={project} item={i} label={labelOf(i)} showOwner onOpen={show} />
            ))}
          </div>
        </div>
      </div>
      {panel}
    </>
  )
}

// ---------- D: owner tree on the left, the owner's objects on the right ----------

export function VariantE(props: Props) {
  return <VariantB {...props} attention />
}

export function VariantD({ project, kinds, onYaml }: Props) {
  const t = useT()
  const items = useItems(project, kinds)
  const labelOf = kindLabels(items)
  const [selected, setSelected] = useState("none")
  const [show, panel] = useDetail(project, labelOf, onYaml)
  const owners = new Map<string, { o: Owner; items: Item[] }>()
  for (const i of items) {
    const k = ownerKey(i.owner)
    const g = owners.get(k) ?? { o: i.owner, items: [] }
    g.items.push(i)
    owners.set(k, g)
  }
  const section = (title: string, type: Owner["type"]) => {
    const list = [...owners.entries()].filter(([, g]) => g.o.type === type)
    if (!list.length) return null
    return (
      <div key={type}>
        <p className="mb-1 px-2 type-meta text-muted-foreground">{title}</p>
        {list.map(([k, g]) => {
          const failing = g.items.some((i) => bad(i.health))
          return (
            <button
              key={k}
              type="button"
              onClick={() => setSelected(k)}
              className={cn(
                "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm",
                selected === k ? "bg-muted font-medium" : "hover:bg-hover",
              )}
            >
              <span className="min-w-0 flex-1 truncate">{ownerName(g.o)}</span>
              {failing ? <StatusDot health="fail" /> : null}
              <span className="type-meta text-muted-foreground tabular-nums">{g.items.length}</span>
            </button>
          )
        })}
      </div>
    )
  }
  const current = owners.get(selected)
  const byKind = new Map<string, Item[]>()
  for (const i of current?.items ?? []) byKind.set(labelOf(i), [...(byKind.get(labelOf(i)) ?? []), i])
  const href = current ? ownerHref(project, current.o) : undefined
  return (
    <>
      <div className="flex min-h-0 flex-1 gap-4">
        <nav className="flex w-56 shrink-0 flex-col gap-4 rounded-xl border border-v2-border bg-card p-2">
          {section("要先看", "none")}
          {section("服務", "service")}
          {section("資料庫", "database")}
          {section("其他", "zeabur")}
        </nav>
        <div className="flex min-w-0 flex-1 flex-col gap-3">
          {current ? (
            <>
              <div className="flex items-center gap-2">
                <h2 className="text-base font-medium">{ownerName(current.o)}</h2>
                <span className="type-meta text-muted-foreground">{current.items.length} 個物件</span>
                {href ? (
                  <a href={href} className="ml-auto flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground">
                    打開{current.o.type === "database" ? "資料庫" : "服務"}
                    <ArrowSquareOutIcon className="size-3.5" aria-hidden="true" />
                  </a>
                ) : null}
              </div>
              {current.o.type === "none" ? (
                <p className="rounded-lg bg-warn/10 px-3 py-2 text-sm">
                  這些物件沒有任何服務或資料庫用到，所以側邊欄不會顯示它們。舊的可以刪掉。
                </p>
              ) : null}
              <div className="overflow-hidden rounded-xl border border-v2-border bg-card">
                {[...byKind.entries()].map(([k, list]) => (
                  <section key={k}>
                    <p className="flex h-8 items-center gap-2 border-b bg-muted/30 px-4 type-meta">
                      <span className="font-medium text-foreground">{kindName(t, list[0]?.kind ?? k) === k ? k : `${kindName(t, list[0]?.kind ?? k)}（${k}）`}</span>
                      <span className="text-muted-foreground tabular-nums">{list.length}</span>
                    </p>
                    {list.map((i) => (
                      <Row key={i.key} project={project} item={i} label={labelOf(i)} showOwner={false} onOpen={show} />
                    ))}
                  </section>
                ))}
              </div>
            </>
          ) : null}
        </div>
      </div>
      {panel}
    </>
  )
}

// ---------- F: kind first, for people who know Kubernetes ----------

export function VariantF({ project, kinds, onYaml }: Props) {
  const items = useItems(project, kinds)
  const labelOf = kindLabels(items)
  const [q, setQ] = useState("")
  const [problems, setProblems] = useState(false)
  const [orphans, setOrphans] = useState(false)
  const [byOwner, setByOwner] = useState(false)
  const [show, panel] = useDetail(project, labelOf, onYaml)
  const shown = items.filter(
    (i) => matches(q, i) && (!problems || bad(i.health)) && (!orphans || i.owner.type === "none"),
  )
  const groups = new Map<string, { title: ReactNode; meta: string; items: Item[]; order: number }>()
  for (const i of shown) {
    const key = byOwner ? ownerKey(i.owner) : `${i.group}/${i.kind}`
    const g = groups.get(key) ?? {
      title: byOwner ? ownerName(i.owner) : i.kind,
      meta: byOwner ? "" : `${i.group ? `${i.group}/` : ""}${i.version}`,
      items: [],
      order: byOwner ? (i.owner.type === "none" ? 0 : i.owner.type === "zeabur" ? 2 : 1) : 0,
    }
    g.items.push(i)
    groups.set(key, g)
  }
  const sorted = [...groups.values()].sort(
    (x, y) => x.order - y.order || String(x.title).localeCompare(String(y.title)) || x.meta.localeCompare(y.meta),
  )
  const count = (f: (i: Item) => boolean) => items.filter(f).length
  return (
    <>
      <div className="flex flex-wrap items-center gap-2">
        <Search value={q} onChange={setQ} />
        <Chip pressed={problems} onClick={() => setProblems(!problems)}>
          有問題的
          <span className="tabular-nums text-muted-foreground">{count((i) => bad(i.health))}</span>
        </Chip>
        <Chip pressed={orphans} onClick={() => setOrphans(!orphans)}>
          沒有歸屬
          <span className="tabular-nums text-muted-foreground">{count((i) => i.owner.type === "none")}</span>
        </Chip>
        <div className="ml-auto inline-flex rounded-lg border p-0.5 text-xs">
          {[false, true].map((k) => (
            <button
              key={String(k)}
              type="button"
              onClick={() => setByOwner(k)}
              className={cn("rounded-md px-2.5 py-1", byOwner === k ? "bg-muted font-medium" : "text-muted-foreground")}
            >
              {k ? "依歸屬" : "依種類"}
            </button>
          ))}
        </div>
      </div>
      <div className="flex flex-col overflow-hidden rounded-xl border border-v2-border bg-card">
        {sorted.map((g) => (
          <section key={`${String(g.title)}/${g.meta}`} className="border-b last:border-b-0">
            <p className="flex h-10 items-center gap-2 border-b bg-muted/30 px-4">
              <span className="text-sm font-medium" translate={byOwner ? undefined : "no"}>
                {g.title}
              </span>
              {g.meta ? (
                <span className="font-mono text-xs text-muted-foreground" translate="no">
                  {g.meta}
                </span>
              ) : null}
              <span className="ml-auto type-meta text-muted-foreground tabular-nums">{g.items.length}</span>
            </p>
            {g.items.map((i) => (
              <Row
                key={i.key}
                project={project}
                item={i}
                label={byOwner ? labelOf(i) : ""}
                showOwner={!byOwner}
                onOpen={show}
                raw
              />
            ))}
          </section>
        ))}
        {sorted.length === 0 ? (
          <p className="px-4 py-8 text-center text-sm text-muted-foreground">沒有符合的物件</p>
        ) : null}
      </div>
      {panel}
    </>
  )
}

// ---------- overview: object problems in words a user reads ----------

const PLAIN: Record<string, string> = {
  Backup: "備份",
  Certificate: "憑證",
  Challenge: "網域驗證",
  PersistentVolumeClaim: "磁碟",
}

/** Rows for the overview's attention card: what broke, whose it is, what to do next. */
export function ObjectProblems({ project, kinds }: { project: string; kinds: Kind[] }) {
  const items = useItems(project, kinds).filter((i) => bad(i.health) && i.next)
  return items.map((i) => {
    const href = ownerHref(project, i.owner, i) ?? `/projects/${project}/objects?variant=H&object=${encodeURIComponent(i.key)}`
    const thing = PLAIN[i.kind] ?? i.kind
    const whose = i.owner.type === "none" ? `沒有歸屬的${thing}` : `${ownerName(i.owner)} 的${thing}`
    return (
      <li
        key={i.key}
        className="flex flex-wrap items-center gap-x-4 gap-y-2.5 border-t border-rule px-4 py-3 first:border-t-0"
      >
        <StatusDot health={i.health} />
        <div className="flex min-w-60 flex-1 flex-col gap-1">
          <p className="text-sm font-medium">
            {whose}：{i.why}
          </p>
          <p className="type-meta text-muted-foreground">
            {i.next}
            <span className="ml-2 font-mono" translate="no">
              {i.name}
            </span>
          </p>
        </div>
        <a href={href} className="rounded-lg border px-3 py-1 text-sm hover:bg-hover">
          {i.owner.type === "none" ? "查看" : `打開 ${ownerName(i.owner)}`}
        </a>
      </li>
    )
  })
}

// ---------- G: the organized tree on the left, the real object on the right ----------

const ROLES: [string, string[]][] = [
  ["執行", ["Deployment", "StatefulSet", "DaemonSet", "CronJob", "Job", "Pod", "Cluster", "PerconaServerMongoDB"]],
  ["網路", ["Service", "Ingress", "HTTPRoute", "Certificate", "Challenge", "Middleware", "NetworkPolicy"]],
  ["設定與密鑰", ["ConfigMap", "Secret", "ExternalSecret", "SecretStore"]],
  ["磁碟", ["PersistentVolumeClaim"]],
  ["備份", ["Backup", "Restore", "Schedule", "Snapshot", "ScheduledBackup"]],
  ["權限", ["RoleBinding", "Role", "ServiceAccount"]],
]
const roleOf = (kind: string) => ROLES.find(([, kinds]) => kinds.includes(kind))?.[0] ?? "其他"
const ROLE_ORDER = [...ROLES.map(([r]) => r), "其他"]

function byRole(items: Item[]) {
  const roles = new Map<string, Item[]>()
  for (const i of items) roles.set(roleOf(i.kind), [...(roles.get(roleOf(i.kind)) ?? []), i])
  return [...roles.entries()].sort(([a], [b]) => ROLE_ORDER.indexOf(a) - ROLE_ORDER.indexOf(b))
}

type Ref = { apiVersion: string; kind: string; name: string }

/** PROTOTYPE: the server would return these; here they are read off the YAML text. */
function ownerRefs(yaml?: string): Ref[] {
  const block = yaml?.match(/\n  ownerReferences:\n((?:  [- ] .*\n)+)/)?.[1]
  if (!block) return []
  return block
    .split(/\n  - /)
    .map((entry) => ({
      apiVersion: entry.match(/apiVersion: (\S+)/)?.[1] ?? "",
      kind: entry.match(/kind: (\S+)/)?.[1] ?? "",
      name: entry.match(/name: (\S+)/)?.[1] ?? "",
    }))
    .filter((r) => r.kind && r.name)
}

function keyOfRef(kinds: Kind[], ref: Ref) {
  const [group, version] = ref.apiVersion.includes("/") ? ref.apiVersion.split("/") : ["", ref.apiVersion]
  const kind = kinds.find((k) => k.group === group && k.kind === ref.kind)
  return kind ? `${group || "core"}/${version}/${kind.resource}/${ref.name}` : undefined
}

/**
 * PROTOTYPE: what a catalog component would declare for its CRDs, beside ownerReferences: which
 * field names the object it belongs to. Read with a regex here; the server would read the field.
 */
const DECLARED: { group: string; kinds: string[]; parent: Ref["kind"]; apiVersion: string; read: (yaml: string) => string | undefined }[] = [
  {
    group: "postgresql.cnpg.io",
    kinds: ["Backup", "ScheduledBackup"],
    parent: "Cluster",
    apiVersion: "postgresql.cnpg.io/v1",
    read: (y) => y.match(/\n  cluster:\n    name: (\S+)/)?.[1],
  },
  {
    group: "k8up.io",
    kinds: ["Backup", "Schedule", "Restore"],
    parent: "PersistentVolumeClaim",
    apiVersion: "v1",
    read: (y) => y.match(/zeabur\.com\/backup-volume: (\S+)/)?.[1],
  },
]
const declaredFor = (group: string, kind: string) =>
  DECLARED.find((d) => d.group === group && d.kinds.includes(kind))

/** The object this one belongs to: its controller, else the field its catalog component declares. */
function parentRef(group: string, kind: string, yaml?: string): Ref | undefined {
  const owner = ownerRefs(yaml)[0]
  if (owner) return owner
  const d = declaredFor(group, kind)
  const name = yaml && d ? d.read(yaml) : undefined
  return d && name ? { apiVersion: d.apiVersion, kind: d.parent, name } : undefined
}

const READINESS: Record<string, [Health, string]> = {
  current: ["ok", "就緒"],
  inProgress: ["progress", "進行中"],
  failed: ["fail", "失敗"],
  terminating: ["progress", "刪除中"],
  notFound: ["idle", "不存在"],
}

/** The ownerReferences above `objectKey`, outermost first, each a button. */
function Chain({
  project,
  kinds,
  objectKey,
  depth,
  onSelect,
}: {
  project: string
  kinds: Kind[]
  objectKey: string
  depth: number
  onSelect: (key: string) => void
}) {
  const address = parseObjectKey(objectKey)
  const object = useQuery({ ...objectQuery(project, address!), enabled: !!address })
  const ref = address ? parentRef(address.group, object.data?.origin.kind ?? "", object.data?.yaml) : undefined
  const up = ref ? keyOfRef(kinds, ref) : undefined
  const label = `${object.data?.origin.kind ?? ""} ${address?.name ?? ""}`
  return (
    <>
      {up && depth < 5 ? (
        <>
          <Chain project={project} kinds={kinds} objectKey={up} depth={depth + 1} onSelect={onSelect} />
          <CaretRightIcon className="size-3 shrink-0 text-muted-foreground" aria-hidden="true" />
        </>
      ) : null}
      {depth === 0 ? (
        up ? (
          <span className="font-mono text-xs font-medium" translate="no">
            {label}
          </span>
        ) : null
      ) : (
        <button
          type="button"
          onClick={() => onSelect(objectKey)}
          className="rounded px-1 font-mono text-xs text-muted-foreground underline-offset-2 hover:bg-hover hover:text-foreground hover:underline"
          translate="no"
        >
          {label}
        </button>
      )}
    </>
  )
}

export function RealObject({
  project,
  kinds,
  objectKey,
  item,
  onSelect,
  onClose,
}: {
  project: string
  kinds: Kind[]
  objectKey: string
  item?: Item
  onSelect: (key: string) => void
  onClose: () => void
}) {
  const address = parseObjectKey(objectKey)
  const object = useQuery({ ...objectQuery(project, address!, { poll: true }), enabled: !!address })
  if (!address) return null
  const kind = object.data?.origin.kind
  const where = item ? whereInZeabur(item.owner, item) : undefined
  const href = item ? ownerHref(project, item.owner, item) : undefined
  const [health, word] = READINESS[object.data?.readiness?.status ?? ""] ?? ["idle", "沒有狀態"]
  const owner = item && item.owner.type !== "none" ? ownerName(item.owner) : undefined
  return (
    <div className="flex min-w-0 flex-col gap-3">
      <div className="flex items-start gap-2">
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-1">
          {owner ? (
            <>
              {href ? (
                <a href={href} className="rounded px-1 text-xs font-medium hover:bg-hover hover:underline">
                  {owner}
                </a>
              ) : (
                <span className="px-1 text-xs font-medium">{owner}</span>
              )}
              <CaretRightIcon className="size-3 shrink-0 text-muted-foreground" aria-hidden="true" />
            </>
          ) : null}
          <Chain project={project} kinds={kinds} objectKey={objectKey} depth={0} onSelect={onSelect} />
        </div>
        <button type="button" onClick={onClose} aria-label="關閉" className="rounded p-1 hover:bg-muted md:hidden">
          <XIcon className="size-4" aria-hidden="true" />
        </button>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <span className="flex items-center gap-2 rounded-lg bg-muted/50 px-3 py-1.5 text-sm">
          <StatusDot health={health} />
          {word}
          {object.data?.readiness?.reason ? (
            <span className="font-mono text-xs text-muted-foreground" translate="no">
              {object.data.readiness.reason}
            </span>
          ) : null}
        </span>
        {where && href ? (
          <a href={href} className="flex items-center gap-2 rounded-lg border px-3 py-1.5 text-sm hover:bg-hover">
            <span className="text-muted-foreground">在 Zeabur 看：</span>
            {where}
            <ArrowSquareOutIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
          </a>
        ) : null}
        <span className="font-mono text-xs text-muted-foreground" translate="no">
          {address.group ? `${address.group}/` : ""}
          {address.version}
        </span>
      </div>
      {object.isPending ? (
        <LoadingRows label="讀取中" rows={6} />
      ) : object.isError ? (
        <Problem error={object.error} />
      ) : (
        <div className="rounded-xl border border-v2-border bg-card p-4">
          <DescribeYaml
            describe={
              <ObjectOverview
                project={project}
                address={address}
                kind={object.data.origin.kind}
                status={object.data.status}
                failed={object.data.failedCondition}
              />
            }
            yaml={
              <YamlView
                project={project}
                address={address}
                yaml={object.data.yaml}
                managedBy={object.data.provenance.tool}
                kind={kind}
                onDeleted={onClose}
              />
            }
            className="flex flex-col gap-4"
          />
        </div>
      )}
    </div>
  )
}

export function VariantG({ project, kinds }: Props) {
  const items = useItems(project, kinds)
  const labelOf = kindLabels(items)
  const wide = typeof window !== "undefined" && window.matchMedia("(min-width: 768px)").matches
  const [open, setOpen] = useState<Set<string>>(new Set(["none", "service/StatefulSet/redis"]))
  const [selected, setSelected] = useState<string | undefined>(
    wide ? "core/v1/pods/redis-0" : undefined,
  )
  const owners = new Map<string, { o: Owner; items: Item[] }>()
  for (const i of items) {
    const k = ownerKey(i.owner)
    const g = owners.get(k) ?? { o: i.owner, items: [] }
    g.items.push(i)
    owners.set(k, g)
  }
  const current = items.find((i) => i.key === selected)
  const section = (title: string, type: Owner["type"]) => {
    const list = [...owners.entries()].filter(([, g]) => g.o.type === type)
    if (!list.length) return null
    return (
      <div key={type} className="flex flex-col">
        <p className="px-2 pb-1 type-meta text-muted-foreground">{title}</p>
        {list.map(([k, g]) => {
          const expanded = open.has(k)
          const failing = g.items.some((i) => bad(i.health))
          return (
            <div key={k}>
              <button
                type="button"
                onClick={() => {
                  const next = new Set(open)
                  if (next.has(k)) next.delete(k)
                  else next.add(k)
                  setOpen(next)
                }}
                className="flex w-full items-center gap-1.5 rounded-md px-2 py-1.5 text-left text-sm hover:bg-hover"
              >
                {expanded ? (
                  <CaretDownIcon className="size-3 text-muted-foreground" aria-hidden="true" />
                ) : (
                  <CaretRightIcon className="size-3 text-muted-foreground" aria-hidden="true" />
                )}
                <span className="min-w-0 flex-1 truncate font-medium">{ownerName(g.o)}</span>
                {failing ? <StatusDot health="fail" /> : null}
                <span className="type-meta text-muted-foreground tabular-nums">{g.items.length}</span>
              </button>
              {expanded
                ? byRole(g.items).map(([role, list]) => (
                    <div key={role} className="ml-4 border-l pl-2">
                      <p className="px-2 pt-1.5 pb-0.5 type-meta text-muted-foreground">{role}</p>
                      {list.map((i) => (
                        <button
                          key={i.key}
                          type="button"
                          onClick={() => setSelected(i.key)}
                          className={cn(
                            "flex w-full items-center gap-2 rounded-md px-2 py-1 text-left",
                            selected === i.key ? "bg-muted" : "hover:bg-hover",
                          )}
                        >
                          <StatusDot health={i.health} />
                          <span className="min-w-0 flex-1 truncate font-mono text-xs" translate="no">
                            {i.name}
                          </span>
                          <span className="shrink-0 text-[11px] text-muted-foreground" translate="no">
                            {i.kind}
                          </span>
                        </button>
                      ))}
                    </div>
                  ))
                : null}
            </div>
          )
        })}
      </div>
    )
  }
  return (
    <div className="flex min-h-0 flex-1 gap-4">
      <nav className="flex w-full shrink-0 flex-col gap-4 self-start rounded-xl border border-v2-border bg-card p-2 md:w-80">
        {section("要先看", "none")}
        {section("服務", "service")}
        {section("資料庫", "database")}
        {section("其他", "zeabur")}
      </nav>
      {selected ? (
        <div className="fixed inset-0 z-40 overflow-y-auto bg-background p-4 md:sticky md:top-4 md:z-auto md:min-w-0 md:flex-1 md:self-start md:overflow-visible md:bg-transparent md:p-0">
          <RealObject
            project={project}
            kinds={kinds}
            objectKey={selected}
            item={current}
            onSelect={(key) => {
              const owner = items.find((i) => i.key === key)?.owner
              if (owner) setOpen(new Set(open).add(ownerKey(owner)))
              setSelected(key)
            }}
            onClose={() => setSelected(undefined)}
          />
        </div>
      ) : (
        <p className="hidden flex-1 pt-10 text-center text-sm text-muted-foreground md:block">從左邊選一個物件</p>
      )}
    </div>
  )
}

// ---------- H: objects in the sidebar ----------

/** The objects no service or database owns, by role, for the sidebar. */
export function useSidebarObjects(project: string) {
  const kinds = useQuery(objectsQuery(project, { all: true })).data?.items ?? []
  const items = useItems(project, kinds).filter((i) => i.owner.type === "none" && !i.ownerKind && !declaredFor(i.group, i.kind))
  return byRole(items).map(([role, list]) => ({
    role,
    items: list.toSorted((a, b) => a.name.localeCompare(b.name)),
    failing: list.some((i) => bad(i.health)),
  }))
}

export function VariantH({ project, kinds }: Props) {
  return (
    <div className="flex flex-col gap-4">
      <ul className="flex flex-col rounded-xl border border-v2-border bg-card">
        <ObjectProblems project={project} kinds={kinds} />
      </ul>
      <p className="text-sm text-muted-foreground">
        從左邊選一個物件。服務和資料庫自己的物件在它們的頁面裡；其他物件建立的物件，在建立它的物件裡。
      </p>
    </div>
  )
}

/** The objects whose ownerReferences name this one. PROTOTYPE: read off each candidate's YAML. */
function useChildren(project: string, kinds: Kind[], items: Item[], kind: string, name: string) {
  const candidates = items.filter(
    (i) => i.ownerKind === kind || declaredFor(i.group, i.kind)?.parent === kind,
  )
  const answers = useQueries({
    queries: candidates.map((i) => objectQuery(project, parseObjectKey(i.key)!)),
  })
  return candidates.filter((i, n) => {
    const ref = parentRef(i.group, i.kind, answers[n]?.data?.yaml)
    return ref?.kind === kind && ref.name === name
  })
}

/** One object in the service page's frame: header, tabs, cards. */
export function ObjectShellPage({
  project,
  kinds,
  objectKey,
  onSelect,
}: {
  project: string
  kinds: Kind[]
  objectKey: string
  onSelect: (key?: string) => void
}) {
  const items = useItems(project, kinds)
  const [tab, setTab] = useState<"overview" | "yaml">("overview")
  const address = parseObjectKey(objectKey)
  const object = useQuery({ ...objectQuery(project, address!, { poll: true }), enabled: !!address })
  const item = items.find((i) => i.key === objectKey)
  const kind = object.data?.origin.kind ?? item?.kind ?? ""
  const children = useChildren(project, kinds, items, kind, address?.name ?? "")
  useEffect(() => setTab("overview"), [objectKey])
  if (!address) return null
  const [health, word] = READINESS[object.data?.readiness?.status ?? ""] ?? ["idle", "沒有狀態"]
  const href = item ? ownerHref(project, item.owner, item) : undefined
  const where = item ? whereInZeabur(item.owner, item) : undefined
  const card = (title: string, body: ReactNode) => (
    <section className="flex flex-col gap-3 rounded-xl border border-v2-border bg-card p-4">
      <h2 className="type-label">{title}</h2>
      {body}
    </section>
  )
  return (
    <StoreShell
      project={project}
      icon={<CubeIcon className="size-5" aria-hidden="true" />}
      name={address.name}
      state={
        <StatusPill health={health}>
          {word}
          {object.data?.readiness?.reason && object.data.readiness.status !== "current" ? (
            <span className="ml-1 font-mono text-xs opacity-70" translate="no">
              {object.data.readiness.reason}
            </span>
          ) : null}
        </StatusPill>
      }
      kind={`${kind} · ${address.group ? `${address.group}/` : ""}${address.version}`}
      created={item?.createdAt}
      updatedAt={object.dataUpdatedAt}
      failed={object.isRefetchError}
      actions={
        where && href ? (
          <a href={href} className="flex items-center gap-2 rounded-lg border px-3 py-1.5 text-sm hover:bg-hover">
            {where}
            <ArrowSquareOutIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
          </a>
        ) : null
      }
      banner={
        <div className="-mt-2 mb-3 flex flex-wrap items-center gap-1">
          <Chain project={project} kinds={kinds} objectKey={objectKey} depth={0} onSelect={onSelect} />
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
          render: () =>
            object.isPending ? (
              <LoadingRows label="讀取中" rows={6} />
            ) : object.isError ? (
              <Problem error={object.error} />
            ) : (
              <div className="flex flex-col gap-4">
                {children.length > 0
                  ? card(
                      "由它建立",
                      <ul className="flex flex-col">
                        {children.map((c) => (
                          <li key={c.key} className="border-t border-rule first:border-t-0">
                            <button
                              type="button"
                              onClick={() => onSelect(c.key)}
                              className="flex w-full items-center gap-2 py-2 text-left text-sm hover:underline"
                            >
                              <StatusDot health={c.health} />
                              <span className="font-mono" translate="no">
                                {c.name}
                              </span>
                              <span className="type-meta text-muted-foreground" translate="no">
                                {c.kind}
                              </span>
                            </button>
                          </li>
                        ))}
                      </ul>,
                    )
                  : null}
                {card(
                  "狀態與事件",
                  <ObjectOverview
                    project={project}
                    address={address}
                    kind={kind}
                    status={object.data.status}
                    failed={object.data.failedCondition}
                  />,
                )}
              </div>
            ),
        },
        {
          id: "yaml",
          icon: FileCodeIcon,
          label: "YAML",
          render: () =>
            object.data ? (
              <YamlView
                project={project}
                address={address}
                yaml={object.data.yaml}
                managedBy={object.data.provenance.tool}
                kind={kind}
                onDeleted={() => onSelect(undefined)}
              />
            ) : null,
        },
      ]}
    />
  )
}

// ---------- the switcher ----------

export const VARIANTS = [
  { key: "A", name: "現在" },
  { key: "B", name: "依歸屬分組" },
  { key: "C", name: "問題優先＋篩選欄" },
  { key: "D", name: "左邊歸屬、右邊內容" },
  { key: "E", name: "B 加上 C 的問題清單" },
  { key: "F", name: "依種類" },
  { key: "G", name: "整理過的樹＋實際物件" },
  { key: "G2", name: "依概念整理的樹" },
  { key: "G2-lax", name: "G2 模擬 lax 專案" },
  { key: "H", name: "物件放進側邊欄" },
  { key: "I", name: "三條規則擺放示範" },
  { key: "J", name: "固定能力分頁" },
] as const

export function PrototypeSwitcher({ current }: { current: string }) {
  const navigate = useNavigate()
  const index = Math.max(0, VARIANTS.findIndex((v) => v.key === current))
  const go = (step: number) => {
    const next = VARIANTS[(index + step + VARIANTS.length) % VARIANTS.length]
    void navigate({ to: ".", search: (prev: Record<string, unknown>) => ({ ...prev, variant: next?.key === "A" ? undefined : next?.key }), replace: true } as never)
  }
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const el = document.activeElement
      if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || (el instanceof HTMLElement && el.isContentEditable)) return
      if (e.key === "ArrowLeft") go(-1)
      if (e.key === "ArrowRight") go(1)
    }
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  })
  if (import.meta.env.PROD) return null
  const v = VARIANTS[index]
  return (
    <div className="fixed bottom-4 left-1/2 z-50 flex -translate-x-1/2 items-center gap-1 rounded-full bg-foreground px-2 py-1.5 text-background shadow-xl">
      <button type="button" onClick={() => go(-1)} aria-label="上一個" className="rounded-full p-1 hover:bg-background/20">
        <CaretLeftIcon className="size-4" aria-hidden="true" />
      </button>
      <span className="whitespace-nowrap px-2 text-sm">
        原型 {v?.key}：{v?.name}
        <span className="ml-2 hidden text-xs opacity-60 sm:inline">歸屬和狀態是示意資料</span>
      </span>
      <button type="button" onClick={() => go(1)} aria-label="下一個" className="rounded-full p-1 hover:bg-background/20">
        <CaretRightIcon className="size-4" aria-hidden="true" />
      </button>
    </div>
  )
}
