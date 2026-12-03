// PROTOTYPE (VITE_PROTO_BACKUPS=1): the Objects page by composition. Each service and database
// is a root with the Kubernetes objects that make it up, nested by ownerReferences, and a volume's
// backup schedule under the volume. The server would answer this tree (zeabur#1350); here it is
// built from the project, databases and backups responses.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useEffect, useRef, useState } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { backupsQuery, databasesQuery, projectQuery, type ObjectAddress } from "@/api/queries"
import { Ago } from "@/components/bits"
import { LoadingRows } from "@/components/page"
import { StatusDot } from "@/components/status"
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
      children,
    })
  }
  const others = tops.filter((n) => !placed.has(n.key))
  others.forEach(visit)
  return { roots, others }
}

function Row({
  node,
  depth,
  selected,
  onOpen,
}: {
  node: Node
  depth: number
  selected?: string
  onOpen: (key: string) => void
}) {
  const holds = (n: Node): boolean => n.key === selected || n.children.some(holds)
  const health = healthOf(node)
  const [open, setOpen] = useState(
    () => depth < 1 || health === "fail" || health === "warn" || node.children.some(holds),
  )
  const ref = useRef<HTMLDivElement>(null)
  const current = node.key === selected
  useEffect(() => {
    if (current) ref.current?.scrollIntoView({ block: "center" })
  }, [current])
  return (
    <li>
      <div
        ref={ref}
        className={cn(
          "flex h-9 items-center gap-2 rounded-md pr-3 hover:bg-subtle",
          current && "bg-subtle ring-1 ring-v2-border",
        )}
        style={{ paddingLeft: `${depth * 20 + 4}px` }}
      >
        {node.children.length > 0 ? (
          <button
            type="button"
            aria-expanded={open}
            aria-label={open ? "收合" : "展開"}
            onClick={() => setOpen(!open)}
            className="flex size-5 shrink-0 items-center justify-center rounded text-tertiary hover:text-main"
          >
            <CaretRightIcon className={cn("size-3 transition-transform", open && "rotate-90")} />
          </button>
        ) : (
          <span className="size-5 shrink-0" />
        )}
        <button
          type="button"
          onClick={() => onOpen(node.key)}
          className="flex min-w-0 flex-1 items-center gap-2 text-left"
        >
          <span
            className="w-36 shrink-0 truncate type-meta text-secondary max-sm:w-24"
            translate="no"
          >
            {node.kind}
            {node.by ? <span className="text-tertiary"> · {node.by}</span> : null}
          </span>
          <span className="min-w-0 truncate font-mono text-xs" translate="no">
            {node.name}
          </span>
        </button>
        {node.health || health !== "ok" ? <StatusDot health={health} /> : null}
        <span className="w-20 shrink-0 text-right type-meta text-tertiary max-sm:hidden">
          {node.at ? <Ago iso={node.at} /> : null}
        </span>
      </div>
      {open && node.children.length > 0 ? (
        <ul>
          {node.children.map((c) => (
            <Row
              key={c.key + c.name}
              node={c}
              depth={depth + 1}
              selected={selected}
              onOpen={onOpen}
            />
          ))}
        </ul>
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
          <ul>
            {root.children.map((n) => (
              <Row key={n.key + n.name} node={n} depth={0} selected={selected} onOpen={onOpen} />
            ))}
          </ul>
        </section>
      ))}
      {tree.others.length > 0 ? (
        <section className="rounded-xl border border-v2-border bg-card p-2">
          <header className="px-2 pt-1 pb-2">
            <span className="font-medium">沒有歸屬</span>
            <span className="ml-2 type-meta text-tertiary">不屬於任何服務或資料庫</span>
          </header>
          <ul>
            {tree.others.map((n) => (
              <Row key={n.key + n.name} node={n} depth={0} selected={selected} onOpen={onOpen} />
            ))}
          </ul>
        </section>
      ) : null}
    </div>
  )
}
