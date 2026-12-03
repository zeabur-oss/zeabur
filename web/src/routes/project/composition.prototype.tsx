// PROTOTYPE (VITE_PROTO_BACKUPS=1): the Objects page by composition. Each service and database
// is a root with the Kubernetes objects that make it up, nested by ownerReferences, and a volume's
// backup schedule under the volume. The server would answer this tree (zeabur#1350); here it is
// built from the project, databases and backups responses.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useEffect, useRef, useState, type ReactNode } from "react"
import ArrowRightIcon from "~icons/ph/arrow-right"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { backupsQuery, databasesQuery, projectQuery, type ObjectAddress } from "@/api/queries"
import { Ago } from "@/components/bits"
import { LoadingRows } from "@/components/page"
import { StatusDot, StatusPill } from "@/components/status"
import { addressOf, objectKey, parseObjectKey } from "@/lib/objects"
import { databaseLink, serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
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
}

interface Root {
  title: string
  word: string
  link: React.ComponentProps<typeof Link>
  health: Health
  children: Node[]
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
const healthOf = (n: Node): Health => worst([n.health, ...n.children.map(healthOf)])
const contains = (n: Node, k?: string): boolean =>
  !!k && (n.key === k || n.children.some((c) => contains(c, k)))
const newestFirst = (a: Node, b: Node) => (b.at ?? "").localeCompare(a.at ?? "")
const key = (address?: ObjectAddress) => (address ? objectKey(address) : "")

function useComposition(project: string): { roots: Root[]; others: Node[] } | undefined {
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
      children,
    })
  }
  for (const d of databases) {
    const top = owners.find((o) => o.engine && ownerName(o) === d.name)
    const labelled = owners.filter(
      (o) =>
        o.metadata.labels &&
        (o.metadata.labels as Record<string, string>)["zeabur.com/database"] === d.name,
    )
    const workloads = raw.services.filter((s) => ownerChain(s, owners).at(-1) === top)
    const children = [
      ...(top ? [ownerNode(top)] : []),
      ...resourcesOf([d.name, ...workloads.map((w) => w.name)]),
      ...labelled.map(ownerNode).sort(newestFirst),
    ]
    children.forEach(visit)
    roots.push({
      title: d.name,
      word: "資料庫",
      link: databaseLink(project, d),
      health: worst(children.map(healthOf)),
      children,
    })
  }
  const others = tops.filter((n) => !placed.has(n.key))
  others.forEach(visit)
  return { roots, others }
}

const healthWord: Record<Health, string> = {
  ok: "正常",
  idle: "完成",
  fail: "失敗",
  warn: "注意",
  progress: "進行中",
}
const problem = (h?: Health) => h === "fail" || h === "warn" || h === "progress"
/** More siblings of one kind than this fold into one row. */
const FOLD = 3
const SHOWN = 6

/** Tree guides: one rule per level, so a row's place shows without a caret. */
function Guides({ depth }: { depth: number }) {
  return Array.from({ length: depth }, (_, i) => (
    <span
      key={i}
      aria-hidden="true"
      className="ml-1.5 h-full w-3.5 shrink-0 border-l border-v2-border"
    />
  ))
}

function useCurrent(current: boolean) {
  const ref = useRef<HTMLButtonElement>(null)
  useEffect(() => {
    if (current) ref.current?.scrollIntoView({ block: "center" })
  }, [current])
  return ref
}

const rowClass =
  "flex h-8.5 w-full items-center gap-2 px-4 text-left text-sm focus-inset hover:bg-hover"

interface RowProps {
  depth: number
  selected?: string
  onOpen: (key: string) => void
}

function ObjectRow({
  node,
  depth,
  selected,
  onOpen,
  dated,
}: RowProps & { node: Node; dated?: boolean }) {
  const t = useT()
  // A lone child with nothing under it (Backup → Job) sits at the end of its parent's row.
  const only =
    node.children.length === 1 && node.children[0]!.children.length === 0
      ? node.children[0]
      : undefined
  const current = !!selected && (node.key === selected || only?.key === selected)
  const ref = useCurrent(current)
  const plain = kindName(t, node.kind)
  const health = worst([node.health, only?.health])
  return (
    <li>
      <div className={cn("flex items-center hover:bg-hover", current && "bg-v2-surface-active")}>
        <button
          ref={ref}
          type="button"
          onClick={() => onOpen(node.key)}
          aria-current={node.key === selected || undefined}
          className={cn(rowClass, "min-w-0 flex-1 pr-2 hover:bg-transparent")}
        >
          <Guides depth={depth} />
          <span className="min-w-0 truncate font-mono text-xs" translate="no">
            {node.name}
          </span>
          {dated ? (
            <span className="min-w-0 flex-1 truncate type-meta text-muted-foreground">
              {node.at ? <Ago iso={node.at} /> : null}
            </span>
          ) : (
            <span
              className="min-w-0 flex-1 truncate type-meta text-muted-foreground"
              translate={plain === node.kind ? "no" : undefined}
              title={node.by ? `${node.kind} · ${node.by}` : node.kind}
            >
              {plain}
              {node.by ? <span className="max-sm:hidden"> · {node.by}</span> : null}
            </span>
          )}
          {problem(health) ? (
            <StatusPill health={health} size="sm">
              {healthWord[health]}
            </StatusPill>
          ) : null}
        </button>
        {only ? (
          <button
            type="button"
            onClick={() => onOpen(only.key)}
            aria-current={only.key === selected || undefined}
            title={only.name}
            translate="no"
            className="mr-2 shrink-0 rounded-sm px-2 py-1 type-meta text-muted-foreground underline decoration-rule underline-offset-2 focus-inset hover:text-foreground hover:decoration-current"
          >
            {kindName(t, only.kind)}
          </button>
        ) : null}
      </div>
      {only ? null : (
        <Branch nodes={node.children} depth={depth + 1} selected={selected} onOpen={onOpen} />
      )}
    </li>
  )
}

/** Siblings of one kind, folded into one row with their failures counted. */
function KindFold({
  kind,
  nodes,
  depth,
  selected,
  onOpen,
}: RowProps & { kind: string; nodes: Node[] }) {
  const t = useT()
  const [open, setOpen] = useState(() => nodes.some((n) => contains(n, selected)))
  const [all, setAll] = useState(false)
  const sorted = nodes.toSorted(newestFirst)
  const shown = all ? sorted : sorted.slice(0, SHOWN)
  const failed = nodes.filter((n) => healthOf(n) === "fail").length
  const plain = kindName(t, kind)
  return (
    <li>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className={rowClass}
      >
        <Guides depth={depth} />
        <span className="flex min-w-0 flex-1 items-center gap-1.5">
          <CaretRightIcon
            aria-hidden="true"
            className={cn(
              "size-3 shrink-0 text-muted-foreground motion-safe:transition-transform",
              open && "rotate-90",
            )}
          />
          <span className="shrink-0" translate={plain === kind ? "no" : undefined}>
            {plain}
          </span>
          <span className="truncate type-meta text-muted-foreground">{nodes.length} 個</span>
        </span>
        {failed > 0 ? (
          <StatusPill health="fail" size="sm">
            {failed} 個失敗
          </StatusPill>
        ) : null}
      </button>
      {open ? (
        <ul>
          {shown.map((n) => (
            <ObjectRow
              key={n.key + n.name}
              node={n}
              depth={depth + 1}
              selected={selected}
              onOpen={onOpen}
              dated
            />
          ))}
          {sorted.length > shown.length ? (
            <li>
              <button type="button" onClick={() => setAll(true)} className={rowClass}>
                <Guides depth={depth + 1} />
                <span className="type-meta text-muted-foreground">
                  再顯示 {sorted.length - shown.length} 個
                </span>
              </button>
            </li>
          ) : null}
        </ul>
      ) : null}
    </li>
  )
}

function Branch({ nodes, depth, selected, onOpen }: RowProps & { nodes: Node[] }) {
  if (nodes.length === 0) return null
  const byKind = Map.groupBy(nodes, (n) => n.kind)
  return (
    <ul>
      {[...byKind].flatMap(([kind, same]) =>
        same.length > FOLD ? (
          <KindFold
            key={kind}
            kind={kind}
            nodes={same}
            depth={depth}
            selected={selected}
            onOpen={onOpen}
          />
        ) : (
          same.map((n) => (
            <ObjectRow
              key={n.key + n.name}
              node={n}
              depth={depth}
              selected={selected}
              onOpen={onOpen}
            />
          ))
        ),
      )}
    </ul>
  )
}

function Group({ header, children }: { header: ReactNode; children: ReactNode }) {
  return (
    <section className="overflow-hidden rounded-xl border border-v2-border bg-card">
      <header className="flex h-10 items-center gap-2 border-b bg-muted/30 px-4">{header}</header>
      {children}
    </section>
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
    <div className="flex flex-col gap-3">
      {tree.roots.map((root) => (
        <Group
          key={root.title}
          header={
            <>
              <StatusDot health={root.health} />
              <span className="text-sm font-medium" translate="no">
                {root.title}
              </span>
              <span className="type-meta text-muted-foreground">{root.word}</span>
              <Link
                {...root.link}
                className={cn(
                  buttonVariants({ variant: "ghost", size: "sm" }),
                  "-mr-2 ml-auto text-muted-foreground",
                )}
              >
                {root.word === "服務" ? "開啟服務" : "開啟資料庫"}
                <ArrowRightIcon aria-hidden="true" data-icon="inline-end" />
              </Link>
            </>
          }
        >
          <Branch nodes={root.children} depth={0} selected={selected} onOpen={onOpen} />
        </Group>
      ))}
      {tree.others.length > 0 ? (
        <Group
          header={
            <>
              <span className="text-sm font-medium">沒有歸屬</span>
              <span className="type-meta text-muted-foreground">不屬於任何服務或資料庫</span>
            </>
          }
        >
          <Branch nodes={tree.others} depth={0} selected={selected} onOpen={onOpen} />
        </Group>
      ) : null}
    </div>
  )
}
