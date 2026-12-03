// PROTOTYPE (VITE_PROTO_BACKUPS=1): the Objects page by composition. Each service and database
// is a root with the Kubernetes objects that make it up, nested by ownerReferences, and a volume's
// backup schedule under the volume. The server would answer this tree (zeabur#1350); here it is
// built from the project, databases and backups responses.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useEffect, useRef, useState, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { backupsQuery, databasesQuery, projectQuery, type ObjectAddress } from "@/api/queries"
import { Ago } from "@/components/bits"
import { LoadingRows } from "@/components/page"
import { StatusDot, StatusPill } from "@/components/status"
import { addressOf, objectKey, parseObjectKey } from "@/lib/objects"
import { databaseLink, serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { withoutBackups } from "@/model/backup-parts.prototype"
import { withoutDatabases } from "@/model/database-parts"
import { ownerChain, ownerName, type Owner } from "@/model/owners"
import type { Health, Service } from "@/model/service"

interface Node {
  key: string
  kind: string
  name: string
  /** The operator behind a custom kind (`K8up`). */
  by?: string
  health?: Health
  at?: string | null
  children: Node[]
  /** Runs this object started, folded out of the tree. */
  runs?: Run[]
}

/** One run: a Job, or the custom object (a K8up Backup) that ran as one. */
interface Run {
  key: string
  job?: string
  word: string
  name: string
  health?: Health
  at?: string | null
}

interface Root {
  title: string
  word: string
  link: React.ComponentProps<typeof Link>
  health: Health
  children: Node[]
  runs: Run[]
}

const BY: Record<string, string> = {
  "k8up.io": "K8up",
  "k8s.mariadb.com": "MariaDB Operator",
  "cert-manager.io": "cert-manager",
  "postgresql.cnpg.io": "CloudNativePG",
}
const RANK: Record<Health, number> = { fail: 4, warn: 3, progress: 2, idle: 1, ok: 0 }
const worst = (hs: (Health | undefined)[]) =>
  hs.reduce<Health>((a, b) => (b && RANK[b] > RANK[a] ? b : a), "ok")
const healthOf = (n: Node): Health =>
  worst([n.health, ...(n.runs ?? []).map((r) => r.health), ...n.children.map(healthOf)])
const newestFirst = (a: Node, b: Node) => (b.at ?? "").localeCompare(a.at ?? "")
const key = (address?: ObjectAddress) => (address ? objectKey(address) : "")

const RUN_WORD: Record<string, string> = {
  Backup: "備份",
  Prune: "清理",
  Restore: "還原",
  Check: "檢查",
  Archive: "封存",
  Job: "執行",
}
const K8UP_RUNS = new Set(["Backup", "Prune", "Restore", "Check", "Archive"])
const jobIn = (n: Node) => n.children.find((c) => c.kind === "Job")
const isRun = (n: Node) =>
  n.kind === "Job" ||
  (n.by === "K8up" && K8UP_RUNS.has(n.kind)) ||
  (n.kind !== "CronJob" && !!jobIn(n) && n.children.every((c) => c.kind === "Job"))

/** Moves runs out of the tree into one history per parent, newest first. */
function fold(nodes: Node[], seen = new Set<Node>()): { children: Node[]; runs: Run[] } {
  const runs = nodes.filter(isRun).map((n) => ({
    key: n.key,
    job: n.kind === "Job" ? undefined : jobIn(n)?.key,
    word: RUN_WORD[n.kind] ?? n.kind,
    name: n.name,
    health: n.health ?? jobIn(n)?.health,
    at: n.at,
  }))
  const children = nodes.filter((n) => !isRun(n))
  for (const c of children) {
    if (seen.has(c)) continue
    seen.add(c)
    Object.assign(c, fold(c.children, seen))
  }
  return { children, runs: runs.toSorted((a, b) => (b.at ?? "").localeCompare(a.at ?? "")) }
}

function useComposition(
  project: string,
): { roots: Root[]; others: { children: Node[]; runs: Run[] } } | undefined {
  const raw = useQuery({ ...projectQuery(project), select: undefined }).data
  const databases = useQuery(databasesQuery(project)).data?.items
  const backups = useQuery(backupsQuery(project)).data
  if (!raw || !databases) return undefined
  const owners = raw.owners ?? []
  const placed = new Set<string>()
  const ownerNodes = new Map<string, Node>()
  const workloadNodes = new Map<string, Node>()

  const podsOf = (s: Service): Node[] =>
    s.pods.map((p) => ({
      key: key({ group: "", version: "v1", resource: "pods", name: p.name }),
      kind: "Pod",
      name: p.name,
      health: p.health,
      at: p.createdAt,
      children: [],
    }))
  const ownerNode = (o: Owner): Node => {
    const found = ownerNodes.get(o.id)
    if (found) return found
    const group = o.apiVersion.includes("/") ? o.apiVersion.split("/")[0]! : ""
    const node: Node = {
      key: key(parseObjectKey(o.id)),
      kind: o.kind,
      name: ownerName(o),
      by: BY[group]?.startsWith(o.kind) ? undefined : BY[group],
      health: o.rollup,
      at: o.metadata.creationTimestamp as string | undefined,
      children: [],
    }
    ownerNodes.set(o.id, node)
    return node
  }
  const sameOwner = (kind: string, name: string) =>
    owners.find((o) => o.kind === kind && ownerName(o) === name)
  const workloadNode = (s: Service): Node => {
    const found = workloadNodes.get(s.id)
    if (found) return found
    const owner = sameOwner(s.kind, s.name)
    if (owner) {
      const node = ownerNode(owner)
      node.health = s.status.health
      node.children.push(...podsOf(s))
      workloadNodes.set(s.id, node)
      return node
    }
    const node: Node = {
      key: key(addressOf(s.kind, s.name)),
      kind: s.kind,
      name: s.name,
      health: s.status.health,
      at: s.createdAt,
      children: podsOf(s),
    }
    workloadNodes.set(s.id, node)
    return node
  }

  // ownerReferences: every owner and workload under its controller.
  const tops: Node[] = []
  const refOf = (refs: unknown) =>
    ((refs ?? []) as { kind: string; name: string; controller?: boolean }[]).find(
      (r) => r.controller !== false,
    )
  const parentOf = (ref?: { kind: string; name: string }) => {
    if (!ref) return undefined
    const o = owners.find((x) => x.kind === ref.kind && ownerName(x) === ref.name)
    if (o) return ownerNode(o)
    const s = raw.services.find((x) => x.kind === ref.kind && x.name === ref.name)
    return s ? workloadNode(s) : undefined
  }
  for (const o of owners) {
    const parent = parentOf(refOf(o.metadata.ownerReferences))
    ;(parent?.children ?? tops).push(ownerNode(o))
  }
  for (const s of raw.services) {
    if (sameOwner(s.kind, s.name)) {
      workloadNode(s)
      continue
    }
    const direct = ownerChain(s, owners)[0]
    ;(direct ? ownerNode(direct).children : tops).push(workloadNode(s))
  }
  const visit = (n: Node) => {
    placed.add(n.key)
    n.children.sort((a, b) => a.kind.localeCompare(b.kind) || newestFirst(a, b))
    n.children.forEach(visit)
  }

  const resourceNode = (r: Schemas.Resource): Node => {
    const owner = sameOwner(r.kind, r.name)
    if (owner) return ownerNode(owner)
    return { key: key(addressOf(r.kind, r.name)), kind: r.kind, name: r.name, children: [] }
  }
  const resourcesOf = (names: string[]) =>
    raw.resources
      .filter((r) => r.attribution.owners.some((o) => names.includes(o.name)))
      .map(resourceNode)

  const scheduleOf = (claim: string) => {
    const by = backups?.coverage
      .find((c) => c.target.kind === "volume" && c.target.name === claim)
      ?.scheduledBy.find((s) => s.startsWith("k8up:"))
    const name = by?.split("/").pop()
    const o = owners.find((x) => x.kind === "Schedule" && ownerName(x) === name)
    return o ? [ownerNode(o)] : []
  }

  const roots: Root[] = []
  const shown = withoutBackups(withoutDatabases(raw)).project.services
  for (const s of shown) {
    const lead = ownerChain(s, owners).at(-1)
    const top = lead ? ownerNode(lead) : workloadNode(s)
    const resources = resourcesOf([s.name])
    for (const r of resources)
      if (r.kind === "PersistentVolumeClaim") r.children.push(...scheduleOf(r.name))
    const children = [top, ...resources.filter((r) => r.key !== top.key)]
    children.forEach(visit)
    roots.push({
      title: s.name,
      word: "服務",
      link: serviceLink(project, s),
      health: s.status.health,
      ...fold(children),
    })
  }
  for (const d of databases) {
    const top = owners.find((o) => o.engine && ownerName(o) === d.name)
    const runs = owners.filter(
      (o) =>
        o.metadata.labels &&
        (o.metadata.labels as Record<string, string>)["zeabur.com/database"] === d.name,
    )
    const workloads = raw.services.filter((s) => ownerChain(s, owners).at(-1) === top)
    const children = [
      ...(top ? [ownerNode(top)] : []),
      ...resourcesOf([d.name, ...workloads.map((w) => w.name)]),
      ...runs.map(ownerNode).sort(newestFirst),
    ]
    children.forEach(visit)
    roots.push({
      title: d.name,
      word: "資料庫",
      link: databaseLink(project, d),
      health: worst(children.map(healthOf)),
      ...fold(children),
    })
  }
  const others = fold(tops.filter((n) => !placed.has(n.key)))
  others.children.forEach(visit)
  return { roots, others }
}

const runPill: Record<Health, string> = {
  ok: "成功",
  idle: "完成",
  fail: "失敗",
  warn: "注意",
  progress: "進行中",
}
const picks = (r: Run, selected?: string) =>
  !!selected && (r.key === selected || r.job === selected)
const holds = (n: Node, selected?: string): boolean =>
  n.key === selected ||
  (n.runs ?? []).some((r) => picks(r, selected)) ||
  n.children.some((c) => holds(c, selected))
/** The name without its parent's name in front: `backup-7jlcw` under `wordpress-data-backup`. */
const short = (name: string, parent?: string) =>
  parent && name.startsWith(`${parent}-`) ? name.slice(parent.length + 1) : name

const KIND_COLUMN = "w-72 max-sm:w-40"

function Line({
  depth,
  caret,
  kind,
  current,
  children,
}: {
  depth: number
  caret?: { open: boolean; toggle: () => void }
  kind: ReactNode
  current?: boolean
  children: ReactNode
}) {
  const ref = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (current) ref.current?.scrollIntoView({ block: "center" })
  }, [current])
  return (
    <div
      ref={ref}
      className={cn(
        "flex h-9 items-center gap-2 rounded-md pr-3 hover:bg-subtle",
        current && "bg-subtle ring-1 ring-v2-border",
      )}
    >
      <span
        className={cn("flex shrink-0 items-center gap-1 overflow-hidden", KIND_COLUMN)}
        style={{ paddingLeft: `${depth * 16 + 4}px` }}
      >
        {caret ? (
          <button
            type="button"
            aria-expanded={caret.open}
            aria-label={caret.open ? "收合" : "展開"}
            onClick={caret.toggle}
            className="flex size-5 shrink-0 items-center justify-center rounded text-tertiary hover:text-main"
          >
            <CaretRightIcon
              className={cn("size-3 transition-transform", caret.open && "rotate-90")}
            />
          </button>
        ) : (
          <span className="size-5 shrink-0" />
        )}
        <span className="min-w-0 truncate type-meta text-secondary" translate="no">
          {kind}
        </span>
      </span>
      {children}
    </div>
  )
}

function Runs({
  runs,
  parent,
  depth,
  selected,
  onOpen,
}: {
  runs: Run[]
  parent: string
  depth: number
  selected?: string
  onOpen: (key: string) => void
}) {
  const [open, setOpen] = useState(() => runs.some((r) => picks(r, selected)))
  const [all, setAll] = useState(false)
  const words = Object.values(RUN_WORD).filter((w) => runs.some((r) => r.word === w))
  const shown = all ? runs : runs.slice(0, 8)
  return (
    <li>
      <Line depth={depth} caret={{ open, toggle: () => setOpen(!open) }} kind="執行紀錄">
        <span className="min-w-0 flex-1 truncate type-meta text-secondary">
          {words.map((w, i) => {
            const mine = runs.filter((r) => r.word === w)
            const failed = mine.filter((r) => r.health === "fail").length
            return (
              <span key={w}>
                {i > 0 ? "、" : null}
                {w} {mine.length} 次
                {failed > 0 ? <span className="text-destructive">（{failed} 失敗）</span> : null}
              </span>
            )
          })}
        </span>
      </Line>
      {open ? (
        <ul>
          {shown.map((r) => (
            <li key={r.key}>
              <Line
                depth={depth + 1}
                kind={r.at ? <Ago iso={r.at} /> : null}
                current={picks(r, selected)}
              >
                <button
                  type="button"
                  onClick={() => onOpen(r.key)}
                  title={r.name}
                  className="flex min-w-0 flex-1 items-center gap-2 text-left"
                >
                  <span className="shrink-0 type-body">{r.word}</span>
                  <span
                    className="min-w-0 truncate font-mono text-xs text-tertiary max-sm:hidden"
                    translate="no"
                  >
                    {short(r.name, parent)}
                  </span>
                </button>
                {r.job ? (
                  <button
                    type="button"
                    onClick={() => onOpen(r.job!)}
                    className="shrink-0 type-meta underline decoration-rule underline-offset-2 hover:decoration-current"
                  >
                    Job
                  </button>
                ) : null}
                {r.health ? (
                  <StatusPill health={r.health} size="sm">
                    {runPill[r.health]}
                  </StatusPill>
                ) : null}
              </Line>
            </li>
          ))}
          {runs.length > shown.length ? (
            <li>
              <Line depth={depth + 1} kind={null}>
                <button
                  type="button"
                  onClick={() => setAll(true)}
                  className="type-meta text-secondary hover:text-main"
                >
                  再顯示 {runs.length - shown.length} 筆
                </button>
              </Line>
            </li>
          ) : null}
        </ul>
      ) : null}
    </li>
  )
}

function Branch({
  nodes,
  runs,
  parent,
  depth,
  selected,
  onOpen,
}: {
  nodes: Node[]
  runs: Run[]
  parent: string
  depth: number
  selected?: string
  onOpen: (key: string) => void
}) {
  return (
    <ul>
      {nodes.map((n) => (
        <Row
          key={n.key + n.name}
          node={n}
          parent={parent}
          depth={depth}
          selected={selected}
          onOpen={onOpen}
        />
      ))}
      {runs.length > 0 ? (
        <Runs runs={runs} parent={parent} depth={depth} selected={selected} onOpen={onOpen} />
      ) : null}
    </ul>
  )
}

function Row({
  node,
  parent,
  depth,
  selected,
  onOpen,
}: {
  node: Node
  parent: string
  depth: number
  selected?: string
  onOpen: (key: string) => void
}) {
  const runs = node.runs ?? []
  const nested = node.children.length > 0 || runs.length > 0
  const [open, setOpen] = useState(
    () =>
      depth < 1 ||
      node.children.some((c) => c.kind === "Pod") ||
      healthOf(node) === "fail" ||
      (holds(node, selected) && node.key !== selected),
  )
  return (
    <li>
      <Line
        depth={depth}
        caret={nested ? { open, toggle: () => setOpen(!open) } : undefined}
        current={node.key === selected}
        kind={
          <>
            {node.kind}
            {node.by ? <span className="text-tertiary"> · {node.by}</span> : null}
          </>
        }
      >
        <button
          type="button"
          onClick={() => onOpen(node.key)}
          className="min-w-0 flex-1 truncate text-left font-mono text-xs"
          translate="no"
        >
          {node.name}
        </button>
        {node.health && node.health !== "idle" ? <StatusDot health={node.health} /> : null}
      </Line>
      {open && nested ? (
        <Branch
          nodes={node.children}
          runs={runs}
          parent={node.name}
          depth={depth + 1}
          selected={selected}
          onOpen={onOpen}
        />
      ) : null}
    </li>
  )
}

export function Composition({
  project,
  selected,
  onOpen,
}: {
  project: string
  selected?: string
  onOpen: (key: string) => void
}) {
  const tree = useComposition(project)
  if (!tree) return <LoadingRows label="讀取中" rows={8} />
  return (
    <div className="flex flex-col gap-4">
      {tree.roots.map((root) => (
        <section key={root.title} className="rounded-xl border border-v2-border bg-card p-2">
          <header className="flex items-center gap-2 px-2 pt-1 pb-2">
            <StatusDot health={root.health} />
            <Link {...root.link} className="font-medium hover:underline" translate="no">
              {root.title}
            </Link>
            <span className="type-meta text-tertiary">{root.word}</span>
          </header>
          <Branch
            nodes={root.children}
            runs={root.runs}
            parent={root.title}
            depth={0}
            selected={selected}
            onOpen={onOpen}
          />
        </section>
      ))}
      {tree.others.children.length + tree.others.runs.length > 0 ? (
        <section className="rounded-xl border border-v2-border bg-card p-2">
          <header className="px-2 pt-1 pb-2">
            <span className="font-medium">沒有歸屬</span>
            <span className="ml-2 type-meta text-tertiary">不屬於任何服務或資料庫</span>
          </header>
          <Branch
            nodes={tree.others.children}
            runs={tree.others.runs}
            parent=""
            depth={0}
            selected={selected}
            onOpen={onOpen}
          />
        </section>
      ) : null}
    </div>
  )
}
