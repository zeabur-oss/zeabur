// PROTOTYPE (throwaway, branch proto/objects-page): ?variant=G2. G's tree, but a row is one thing a
// person knows (a domain, a backup schedule, a volume), not one Kubernetes object. The objects that
// make it up are listed on the right. The server would build the concepts; here the page reads the
// YAML of each object with regexes.
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { SidebarItem, SidebarMenu, SidebarSection } from "@zeabur-oss/design-system/components/sidebar"
import { useQueries, useQuery } from "@tanstack/react-query"
import { Link, useRouterState } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import ArchiveIcon from "~icons/ph/archive"
import BracketsCurlyIcon from "~icons/ph/brackets-curly"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import FolderIcon from "~icons/ph/folder"
import InfoIcon from "~icons/ph/info"
import ListBulletsIcon from "~icons/ph/list-bullets"
import TextAlignLeftIcon from "~icons/ph/text-align-left"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import CaretRightIcon from "~icons/ph/caret-right"
import CubeIcon from "~icons/ph/cube"
import DatabaseIcon from "~icons/ph/database"
import GearSixIcon from "~icons/ph/gear-six"
import GlobeIcon from "~icons/ph/globe"
import HardDrivesIcon from "~icons/ph/hard-drives"
import KeyIcon from "~icons/ph/key"
import PlugsIcon from "~icons/ph/plugs"
import QuestionIcon from "~icons/ph/question"
import SlidersIcon from "~icons/ph/sliders"
import ShieldIcon from "~icons/ph/shield"
import UsersIcon from "~icons/ph/users"

import type { Schemas } from "@/api/client"
import { databasesQuery, objectQuery, objectsQuery, projectQuery } from "@/api/queries"
import { Ago, Panel, Row, Rows } from "@/components/bits"
import { StatusDot, StatusPill } from "@/components/status"
import { kindName } from "@/i18n/kind-name"
import { parseObjectKey } from "@/lib/objects"
import type { Icon } from "@/lib/icon"
import { databaseLink, serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { withoutBackups } from "@/model/backup-parts.prototype"
import type { Health } from "@/model/service"
import { ownerHref, ownerKey, useItems, type Item, type Owner } from "@/routes/project/objects.prototype"
import { StoreShell } from "@/routes/store/shell"

type Obj = Item & { yaml: string; ready: Health }
type Run = { obj: Obj; health: Health; muted: boolean }
type Type = "run" | "domain" | "address" | "vars" | "disk" | "backup" | "users" | "store" | "access" | "alerts" | "policy" | "other"
type Concept = {
  id: string
  /** The root it belongs to (an owner key), or a project-level section. */
  where: string
  type: Type
  title: string
  health: Health
  summary: string
  /** Why it is listed under 需要處理, and what to do. */
  attention?: string
  members: Obj[]
  runs?: Run[]
  /** For a disk: how its data is backed up. */
  backup?: string
  /** For variables: the roots that read them. */
  readers?: string[]
}

const ICON: Record<Type, ReactNode> = {
  run: <CubeIcon />,
  domain: <GlobeIcon />,
  address: <PlugsIcon />,
  vars: <SlidersIcon />,
  disk: <HardDrivesIcon />,
  backup: <ArchiveIcon />,
  users: <UsersIcon />,
  store: <KeyIcon />,
  access: <UsersIcon />,
  alerts: <GearSixIcon />,
  policy: <ShieldIcon />,
  other: <QuestionIcon />,
}
const WORD: Record<Type, string> = {
  run: "執行",
  domain: "網域",
  address: "連線位址",
  vars: "變數",
  disk: "磁碟",
  backup: "備份",
  users: "資料庫帳號",
  store: "密鑰來源",
  access: "成員與權杖",
  alerts: "告警通知",
  policy: "網路規則",
  other: "其他",
}
const ORDER: Type[] = ["run", "domain", "address", "vars", "disk", "backup", "users", "store", "access", "alerts", "policy", "other"]
const RANK: Record<Health, number> = { fail: 4, warn: 3, progress: 2, idle: 1, ok: 0 }
const worst = (hs: Health[]) => hs.reduce<Health>((a, b) => (RANK[b] > RANK[a] ? b : a), "ok")
const READY: Record<string, Health> = { current: "ok", inProgress: "progress", failed: "fail" }

const all = (re: RegExp, s: string) => [...s.matchAll(re)].map((m) => m[1]!)
const cron = (c?: string) => {
  const m = c?.match(/^(\d+) (\d+) \* \* \*$/)
  return m ? `每天 ${m[2]!.padStart(2, "0")}:${m[1]!.padStart(2, "0")}` : (c ?? "")
}

/** Places every object in a concept. Stands in for the server's graph. */
function concepts(objs: Obj[]): Concept[] {
  const out: Concept[] = []
  const used = new Set<string>()
  const of = (kind: string) => objs.filter((o) => o.kind === kind)
  const take = (os: Obj[]) => (os.forEach((o) => used.add(o.key)), os)
  const rootOf = (name: string) => objs.find((o) => o.owner.type !== "none" && o.name === name)?.owner
  const add = (c: Omit<Concept, "health"> & { health?: Health }) =>
    out.push({ ...c, health: c.health ?? worst(c.members.map((m) => m.ready)) })

  const roots = new Map<string, Owner>()
  for (const o of objs) if (o.owner.type === "service" || o.owner.type === "database") roots.set(ownerKey(o.owner), o.owner)

  // Workloads and their instances.
  const RUN = ["Deployment", "StatefulSet", "DaemonSet", "ReplicaSet", "CronJob", "Job", "Pod", "Cluster", "PerconaServerMongoDB", "MariaDB"]
  for (const [k, owner] of roots) {
    const members = take(objs.filter((o) => RUN.includes(o.kind) && ownerKey(o.owner) === k))
    if (!members.length) continue
    const pods = members.filter((m) => m.kind === "Pod")
    const ready = pods.filter((p) => p.ready === "ok").length
    add({
      id: `${k}/run`,
      where: k,
      type: "run",
      title: owner.type === "service" && owner.kind === "CronJob" ? "排程工作" : `${pods.length} 個執行個體`,
      summary: pods.length ? `${ready} / ${pods.length} 個就緒` : "目前沒有在跑",
      members,
    })
  }

  // Connection addresses: every Service of a root in one row.
  for (const [k] of roots) {
    const members = take(of("Service").filter((s) => ownerKey(s.owner) === k))
    if (members.length)
      add({
        id: `${k}/address`,
        where: k,
        type: "address",
        // A headless Service only gives each instance its own name; it is not an address people use.
        title: (members.filter((m) => !/clusterIP: None/.test(m.yaml)).length ? members.filter((m) => !/clusterIP: None/.test(m.yaml)) : members)
          .map((m) => `${m.name}:${m.yaml.match(/port: (\d+)/)?.[1] ?? ""}`)
          .join("、"),
        summary: members.some((m) => /type: (LoadBalancer|NodePort)/.test(m.yaml)) ? "有對外連接埠" : "只在叢集內",
        members,
      })
  }

  // Domains: one row per host, with the Ingresses, Certificates, Challenges and Middlewares behind it.
  const hosts = new Map<string, { where: string; members: Obj[] }>()
  for (const ing of of("Ingress")) {
    const backend = all(/service:\n\s+name: (\S+)/g, ing.yaml)[0]
    const owner = backend ? rootOf(backend) : undefined
    const where = owner ? ownerKey(owner) : ownerKey(ing.owner)
    for (const host of new Set(all(/host: (\S+)/g, ing.yaml))) {
      const h = hosts.get(host) ?? { where, members: [] }
      h.members.push(ing)
      hosts.set(host, h)
    }
    used.add(ing.key)
  }
  for (const [host, h] of hosts) {
    const certs = take(of("Certificate").filter((c) => all(/- (\S+)/g, c.yaml.split("dnsNames:")[1] ?? "").includes(host)))
    const challenges = take(of("Challenge").filter((ch) => certs.some((c) => ch.name.startsWith(`${c.name}-`))))
    const middlewares = take(of("Middleware").filter((m) => h.members.some((i) => m.name.startsWith(`${i.name}-`)) && middlewareHost(m, hosts) === host))
    const tls = take(of("Secret").filter((x) => certs.some((c) => c.yaml.includes(`secretName: ${x.name}\n`))))
    const members = [...new Set([...h.members, ...certs, ...challenges, ...middlewares, ...tls])]
    const cert = worst([...certs, ...challenges].map((m) => m.ready))
    const broken = certs.find((c) => c.ready === "fail")
    add({
      id: `domain/${host}`,
      where: h.where,
      type: "domain",
      title: host,
      summary: broken ? (broken.why ?? "憑證有問題") : cert === "progress" ? "憑證簽發中" : middlewares.some((m) => m.name.includes("redirect")) ? "轉址到其他網域" : !certs.length ? "沒有 HTTPS 憑證" : middlewares.length ? `HTTPS，${middlewares.length} 條轉址規則` : "HTTPS",
      members,
    })
  }
  for (const c of of("Certificate").filter((c) => !used.has(c.key)))
    add({
      id: `cert/${c.name}`,
      where: "attention",
      type: "domain",
      title: c.name,
      summary: c.why ?? "沒有網域在用",
      attention: "沒有網域在用這張憑證。確認不需要後刪掉。",
      members: take([c, ...of("Challenge").filter((ch) => ch.name.startsWith(`${c.name}-`))]),
    })

  // Volumes and their backups.
  const mounts = (o: Obj) => all(/claimName: (\S+)/g, o.yaml)
  for (const pvc of of("PersistentVolumeClaim")) {
    const sts = objs.find((o) => o.kind === "StatefulSet" && pvc.name.match(new RegExp(`^[a-z]+-${o.name}-\\d+$`)))
    const mounter = objs.find((o) => mounts(o).includes(pvc.name))
    const owner = pvc.owner.type !== "none" ? pvc.owner : sts ? sts.owner : mounter?.owner
    used.add(pvc.key)
    if (!owner || owner.type === "none") {
      add({
        id: `disk/${pvc.name}`,
        where: "attention",
        type: "disk",
        title: pvc.name,
        health: "warn",
        summary: "沒有服務在用",
        attention: "沒有任何服務掛載這顆磁碟，它仍在計費。確認不需要後刪掉。",
        members: [pvc],
      })
      continue
    }
    const where = ownerKey(owner)
    const schedules = of("Schedule").filter((s) => s.yaml.includes(`zeabur.com/backup-volume: ${pvc.name}`))
    add({
      id: `disk/${pvc.name}`,
      where,
      type: "disk",
      title: pvc.name,
      summary: "已掛載",
      members: [pvc],
      backup: schedules.length ? `${cron(first(/backup:\n\s+schedule: (.+)/, schedules[0]!.yaml))}，K8up` : undefined,
    })

    for (const s of schedules) {
      const secrets = take(of("Secret").filter((x) => all(/name: (\S+)/g, s.yaml.split("backend:")[1]?.split("backup:")[0] ?? "").includes(x.name)))
      const backups = take(of("Backup").filter((b) => b.group === "k8up.io" && b.name.startsWith(`${s.name}-`)))
      const snapshots = take(of("Snapshot").filter((x) => x.yaml.includes(`/${pvc.name}\n`)))
      const restores = take(of("Restore").filter((r) => r.name.startsWith(`${pvc.name}-restore`)))
      const jobs = take(of("Job").filter((j) => backups.some((b) => j.name === `backup-${b.name}-0`) || j.name.startsWith(`prune-${s.name}-prune-`)))
      const prunes = take(of("Prune").filter((x) => x.name.startsWith(`${s.name}-prune-`)))
      used.add(s.key)
      const runs = newestFirst(backups)
      add({
        id: `backup/${s.name}`,
        where,
        type: "backup",
        title: `${pvc.name} 備份`,
        health: runs[0]?.health ?? "idle",
        summary: summarize(runs, snapshots.length, restores.length),
        members: [s, ...secrets, ...backups, ...snapshots, ...restores, ...prunes, ...jobs],
        runs,
      })
    }
  }

  // K8up runs backups as its own ServiceAccount, bound in the namespace (fixtures/charts/k8up.yaml).
  const k8up = out.find((c) => c.type === "backup" && c.members.some((m) => m.kind === "Schedule" && m.group === "k8up.io"))
  if (k8up) k8up.members.push(...take(objs.filter((o) => o.name === "pod-executor" || o.name === "pod-executor-namespaced")))

  // Database backups that name their database in a field (CloudNativePG spec.cluster.name).
  for (const [k, owner] of roots) {
    if (owner.type !== "database") continue
    const backups = take(of("Backup").filter((b) => b.group === "postgresql.cnpg.io" && b.yaml.includes(`cluster:\n    name: ${owner.name}\n`)))
    if (!backups.length) continue
    const runs = newestFirst(backups)
    add({ id: `${k}/backup`, where: k, type: "backup", title: "手動備份", health: runs[0]?.health ?? "idle", summary: summarize(runs, 0, 0), members: backups, runs })
  }

  // mariadb-operator backups name their database in spec.mariaDbRef.name. A scheduled one runs as a
  // CronJob; a manual one is its own run. A manual failure is settled once a newer backup succeeded.
  for (const [k, owner] of roots) {
    if (owner.type !== "database") continue
    const mine = of("Backup").filter((b) => b.group === "k8s.mariadb.com" && b.yaml.includes(`mariaDbRef:\n    name: ${owner.name}\n`))
    const scheduled = mine.filter((b) => /schedule:\n\s+cron:/.test(b.yaml))
    const manual = mine.filter((b) => !scheduled.includes(b))
    let lastOk: string | undefined
    for (const b of scheduled) {
      const jobs = of("Job").filter((j) => j.name.startsWith(`${b.name}-`))
      const runs = newestFirst(jobs)
      const ok = runs.find((r) => r.health === "ok")?.obj.createdAt ?? undefined
      if (ok && (!lastOk || ok > lastOk)) lastOk = ok
      add({
        id: `backup/${b.name}`,
        where: k,
        type: "backup",
        title: "排程備份",
        health: runs[0]?.health ?? "idle",
        summary: summarize(runs, 0, 0),
        members: take([b, ...of("CronJob").filter((c) => c.name === b.name), ...jobs]),
        runs,
      })
    }
    if (!manual.length) continue
    const runs = newestFirst(manual, lastOk)
    const live = runs.filter((r) => !r.muted)
    const failed = runs.filter((r) => r.health === "fail").length
    add({
      id: `${k}/manual`,
      where: k,
      type: "backup",
      title: "手動備份",
      health: live[0]?.health ?? "ok",
      summary: live.length ? summarize(live, 0, 0) : `${failed} 次失敗，之後的排程備份已經成功`,
      members: take([...manual, ...of("Job").filter((j) => manual.some((b) => b.name === j.name))]),
      runs,
    })
  }
  // mariadb-operator accounts and databases name theirs in spec.mariaDbRef.name.
  for (const [k, owner] of roots) {
    if (owner.type !== "database") continue
    const members = take(objs.filter((o) => o.group === "k8s.mariadb.com" && ["Database", "User", "Grant"].includes(o.kind) && o.yaml.includes(`mariaDbRef:\n    name: ${owner.name}\n`)))
    if (members.length)
      add({
        id: `${k}/users`,
        where: k,
        type: "users",
        title: `${members.filter((m) => m.kind === "User").length} 個帳號`,
        health: members.some((m) => m.ready === "fail") ? "fail" : "ok",
        summary: `${members.filter((m) => m.kind === "Database").length} 個資料庫，${members.filter((m) => m.kind === "Grant").length} 條權限`,
        members,
      })
  }
  for (const c of out)
    if (c.type === "disk" && !c.backup && roots.get(c.where)?.type === "database" && out.some((b) => b.where === c.where && b.type === "backup"))
      c.backup = "跟著資料庫備份"

  // Variables: a ConfigMap or Secret belongs to the services that read it; two or more make it shared.
  const readers = (name: string) =>
    [...new Set(objs.filter((o) => RUN.includes(o.kind) && o.kind !== "Pod" && o.owner.type !== "none" && new RegExp(`name: ${name}\\n`).test(o.yaml)).map((o) => ownerKey(o.owner)))]
  for (const v of [...of("ConfigMap"), ...of("Secret")].filter((v) => !used.has(v.key))) {
    const synced = of("ExternalSecret").filter((e) => e.name === v.name || e.yaml.includes(`target:\n    name: ${v.name}\n`))
    const by = readers(v.name)
    take([v, ...synced])
    const summary = [synced.length ? "從 External Secrets 同步" : v.kind === "Secret" ? "機密變數" : "設定檔", by.length > 1 ? `${by.length} 個服務在用` : ""].filter(Boolean).join("，")
    add({
      id: `vars/${v.name}`,
      where: by.length === 1 ? by[0]! : by.length > 1 ? "shared" : "other",
      type: "vars",
      title: v.name,
      summary: by.length ? summary : `${summary}，沒有服務在用`,
      members: [v, ...synced],
      readers: by,
    })
  }
  for (const s of of("SecretStore").filter((s) => !used.has(s.key)))
    add({ id: `store/${s.name}`, where: "shared", type: "store", title: s.name, summary: "External Secrets 從這裡讀密鑰", members: take([s]) })

  // Zeabur's own objects, one row per purpose.
  const zeabur = (type: Type, kind: string, summary: string) => {
    const members = take(of(kind).filter((o) => o.name.startsWith("zeabur-")))
    if (members.length) add({ id: `zeabur/${type}`, where: "zeabur", type, title: `${members.length} 項`, summary, members })
  }
  zeabur("access", "RoleBinding", "專案成員的權限")
  zeabur("alerts", "VMAlertmanagerConfig", "告警送到哪裡")
  zeabur("policy", "NetworkPolicy", "只讓這個專案的服務互相連線")

  // An object named like a member of a row (a ServiceAccount of a backup run) joins that row.
  for (const o of objs.filter((o) => !used.has(o.key))) {
    const row = out.find((c) => c.where !== "other" && c.members.some((m) => m.name === o.name))
    if (row) row.members.push(...take([o]))
  }

  for (const o of objs.filter((o) => !used.has(o.key)))
    add({
      id: `other/${o.key}`,
      where: "other",
      type: "other",
      title: `${o.name} · ${o.kind}`,
      // Nothing says how to judge a kind no one declared, so it never shows a state.
      health: o.health === "fail" ? "fail" : "idle",
      summary: kindName(o.kind) ?? o.kind,
      members: [o],
    })
  return out
}

/** A Middleware belongs to the host its name ends with, the longest match first; else the first host. */
function middlewareHost(m: Obj, hosts: Map<string, { members: Obj[] }>) {
  const mine = [...hosts].filter(([, h]) => h.members.some((i) => m.name.startsWith(`${i.name}-`))).map(([host]) => host)
  const slug = (h: string) => h.replaceAll(".", "-")
  return mine.filter((h) => m.name.endsWith(slug(h))).sort((a, b) => b.length - a.length)[0] ?? mine[0]
}

function newestFirst(os: Obj[], okAfter?: string): Run[] {
  const sorted = [...os].sort((a, b) => (b.createdAt ?? "").localeCompare(a.createdAt ?? "") || b.name.localeCompare(a.name))
  const runs = sorted.map((obj) => ({ obj, health: obj.health !== "ok" ? obj.health : obj.ready, muted: false }))
  // A failure is settled once a newer run succeeded, here or in another row of the same root.
  return runs.map((r, i) => ({
    ...r,
    muted: runs.slice(0, i).some((n) => n.health === "ok") || (!!okAfter && (r.obj.createdAt ?? "") < okAfter),
  }))
}

function summarize(runs: Run[], snapshots: number, restores: number) {
  const last = runs[0]
  const head = !last ? "還沒有執行過" : last.health === "fail" ? (last.obj.why ? `最近一次失敗：${last.obj.why}` : "最近一次失敗") : "最近一次成功"
  return [head, snapshots ? `${snapshots} 份備份檔` : "", restores ? `還原過 ${restores} 次` : ""].filter(Boolean).join("，")
}

function useObjects(project: string, items: Item[]): Obj[] | undefined {
  const read = items.filter((i) => i.kind !== "Pod")
  const results = useQueries({ queries: read.map((i) => objectQuery(project, parseObjectKey(i.key)!)) })
  if (results.some((r) => r.isPending)) return undefined
  const byKey = new Map(read.map((i, n) => [i.key, results[n]?.data] as const))
  return items.map((i) => {
    const d = byKey.get(i.key)
    const ready = i.kind === "Pod" ? "ok" : (READY[d?.readiness?.status ?? ""] ?? "ok")
    return { ...i, yaml: d?.yaml ?? "", ready: i.health !== "ok" ? i.health : ready }
  })
}

// ---------- page ----------

const rootsOf = (objs: Obj[]) => {
  const roots = new Map<string, Owner>()
  for (const o of objs) if (o.owner.type === "service" || o.owner.type === "database") roots.set(ownerKey(o.owner), o.owner)
  return roots
}
const rootName = (o: Owner) => (o.type === "service" || o.type === "database" ? o.name : "")

const byOrder = (a: Concept, b: Concept) => ORDER.indexOf(a.type) - ORDER.indexOf(b.type)
const fromHash = (hash: string) => {
  try {
    return decodeURIComponent(hash)
  } catch {
    return hash
  }
}

/** The concept tree: 需要處理, services, databases and the project-level sections. */
function Tree({
  list,
  roots,
  selected,
  item,
  rootLink,
  openRoot,
}: {
  list: Concept[]
  roots: Map<string, Owner>
  selected?: string
  item: (c: Concept) => { onClick?: () => void; render?: React.ReactElement }
  /** Makes a root a link to its page; its rows show while that page is open. */
  rootLink?: (k: string) => React.ReactElement
  openRoot?: string
}) {
  const row = (c: Concept, withWord = false) => (
    <SidebarItem
      key={c.id}
      tone={withWord ? "default" : "child"}
      icon={ICON[c.type]}
      current={selected === c.id}
      trailing={RANK[c.health] >= RANK.progress ? <StatusDot health={c.health} /> : undefined}
      {...item(c)}
    >
      {withWord ? <span className="text-tertiary">{WORD[c.type]} </span> : null}
      <span translate="no">{c.title}</span>
    </SidebarItem>
  )
  const rootMenu = (k: string, o: Owner) => {
    const mine = list.filter((c) => c.where === k).sort(byOrder)
    const health = worst(mine.map((c) => c.health))
    if (rootLink)
      return (
        <div key={k} className="flex flex-col gap-y-1">
          <SidebarItem
            render={rootLink(k)}
            icon={o.type === "database" ? <DatabaseIcon /> : <CubeIcon />}
            current={openRoot === k && !mine.some((c) => c.id === selected)}
            trailing={<StatusDot health={health} />}
          >
            <span translate="no">{rootName(o)}</span>
          </SidebarItem>
          {openRoot === k ? mine.map((c) => row(c)) : null}
        </div>
      )
    return (
      <SidebarMenu
        key={k}
        icon={o.type === "database" ? <DatabaseIcon /> : <CubeIcon />}
        label={<span translate="no">{rootName(o)}</span>}
        badge={RANK[health] >= RANK.progress ? <StatusDot health={health} /> : undefined}
        active={mine.some((c) => c.id === selected)}
        // Closed until a row inside is open: the root's name and dot are what most people need.
        defaultOpen={mine.some((c) => c.id === selected)}
      >
        {mine.map((c) => row(c))}
      </SidebarMenu>
    )
  }
  const section = (title: string, where: string) => {
    const mine = list.filter((c) => c.where === where)
    return mine.length ? <SidebarSection title={title}>{mine.map((c) => row(c, true))}</SidebarSection> : null
  }
  const byType = (t: Owner["type"]) => [...roots].filter(([, o]) => o.type === t)
  const others = list.filter((c) => c.where === "other")
  return (
    <>
      {section("需要處理", "attention")}
      <SidebarSection title="服務">{byType("service").map(([k, o]) => rootMenu(k, o))}</SidebarSection>
      <SidebarSection title="資料庫">{byType("database").map(([k, o]) => rootMenu(k, o))}</SidebarSection>
      {section("專案共用", "shared")}
      {others.length ? (
        <SidebarSection title="其他">
          <SidebarMenu
            icon={<QuestionIcon />}
            label={`${others.length} 項沒有歸屬`}
            active={others.some((c) => c.id === selected)}
            defaultOpen={others.some((c) => c.id === selected)}
          >
            {others.map((c) => row(c))}
          </SidebarMenu>
        </SidebarSection>
      ) : null}
    </>
  )
}

/** The concept tree in the project sidebar, for simulated objects. A row opens on the objects page. */
export function FixtureSidebar({ project, objs, variant }: { project: string; objs: Obj[]; variant: string }) {
  const list = concepts(objs)
  const roots = rootsOf(objs)
  const hash = useRouterState({ select: (s) => s.location.hash })
  const onObjects = useRouterState({ select: (s) => s.location.pathname.endsWith("/objects") })
  return (
    <>
      <Tree
        list={list}
        roots={roots}
        selected={onObjects ? list.find((c) => c.id === fromHash(hash))?.id : undefined}
        item={(c) => ({ render: <Link to="/projects/$project/objects" params={{ project }} search={{ variant }} hash={c.id} /> })}
        rootLink={(k) => <Link to="/projects/$project/objects" params={{ project }} search={{ variant }} hash={k} />}
        openRoot={onObjects ? openRootOf(list, roots, hash) : undefined}
      />
    </>
  )
}

/** The root whose page the hash opens: the root itself, or the root of a row. */
const openRootOf = (list: Concept[], roots: Map<string, Owner>, hash: string) => {
  const h = fromHash(hash)
  if (roots.has(h)) return h
  const where = list.find((c) => c.id === h)?.where
  return where && roots.has(where) ? where : undefined
}

type Tab = { id: string; label: string; icon: Icon; types: Type[] }
const SERVICE_TABS: Tab[] = [
  { id: "overview", label: "概覽", icon: InfoIcon, types: ["run"] },
  { id: "logs", label: "日誌", icon: TextAlignLeftIcon, types: [] },
  { id: "deployments", label: "部署紀錄", icon: ClockCounterClockwiseIcon, types: [] },
  { id: "networking", label: "網路", icon: GlobeIcon, types: ["domain", "address"] },
  { id: "variables", label: "環境變數", icon: BracketsCurlyIcon, types: ["vars"] },
  { id: "files", label: "檔案", icon: FolderIcon, types: ["disk", "backup"] },
  { id: "settings", label: "設定", icon: GearSixIcon, types: [] },
]
const DATABASE_TABS: Tab[] = [
  { id: "overview", label: "概覽", icon: InfoIcon, types: ["run", "address", "disk"] },
  { id: "logs", label: "日誌", icon: TextAlignLeftIcon, types: [] },
  { id: "backups", label: "備份", icon: ArchiveIcon, types: ["backup"] },
  { id: "events", label: "事件", icon: ListBulletsIcon, types: [] },
  { id: "settings", label: "設定", icon: GearSixIcon, types: ["vars"] },
]

/** A service's or database's page with its usual tabs; each tab holds the rows of its kind. */
function RootPage({ project, k, root, list, focus }: { project: string; k: string; root: Owner; list: Concept[]; focus?: Concept }) {
  const tabs = root.type === "database" ? DATABASE_TABS : SERVICE_TABS
  const [tab, setTab] = useState(() => (focus && tabs.find((t) => t.types.includes(focus.type))?.id) || "overview")
  const mine = list.filter((c) => c.where === k)
  const shown = list.filter((c) => c.where === k || c.readers?.includes(k)).sort(byOrder)
  const health = worst(mine.map((c) => c.health))
  return (
    <StoreShell
      project={project}
      icon={root.type === "database" ? <DatabaseIcon className="size-5" /> : <GlobeIcon className="size-5" />}
      name={rootName(root)}
      state={<StatusPill health={health}>{STATE[health]}</StatusPill>}
      kind={root.type === "database" ? root.engine : undefined}
      created={mine[0]?.members[0]?.createdAt}
      updatedAt={0}
      failed={false}
      actions={null}
      tab={tab}
      tabs={tabs.map((t) => ({
        id: t.id,
        icon: t.icon,
        label: t.label,
        render: () => {
          const here = shown.filter((c) => t.types.includes(c.type))
          return here.length ? (
            <div className="flex flex-col gap-10">
              {here.map((c) => (
                <div
                  key={c.id}
                  ref={(el) => {
                    if (el && c.id === focus?.id) el.scrollIntoView({ block: "start" })
                  }}
                  className="scroll-mt-4"
                >
                  <ConceptView project={project} c={c} shared={c.where !== k} />
                </div>
              ))}
            </div>
          ) : (
            <p className="py-10 text-center type-body text-secondary">模擬資料沒有這一頁。</p>
          )
        },
      }))}
      tabsLabel={root.type === "database" ? "資料庫分頁" : "服務分頁"}
      onTab={setTab}
    />
  )
}

/** Whether any simulated object needs handling, for the dot on the 物件 entry. */
export const fixtureAttention = (objs: Obj[]): Health | undefined => {
  const hs = concepts(objs).filter((c) => c.where === "attention").map((c) => c.health)
  return hs.length ? worst(hs) : undefined
}

export function VariantG2({
  project,
  kinds,
  onOpen,
  fixture,
}: {
  project: string
  kinds: Schemas.ObjectKind[]
  onOpen: (key: string) => void
  /** Simulated objects; the tree is in the project sidebar and objects open inline, not in the sheet. */
  fixture?: { objs: Obj[]; name: string }
}) {
  const items = useItems(project, fixture ? [] : kinds)
  const live = useObjects(project, items)
  const objs = fixture?.objs ?? live
  const list = objs ? concepts(objs) : []
  const roots = rootsOf(objs ?? [])
  const wide = typeof window !== "undefined" && window.matchMedia("(min-width: 768px)").matches
  const hash = useRouterState({ select: (s) => s.location.hash })
  const [picked, setPicked] = useState<string | undefined>()
  if (!objs) return <p className="py-10 text-center type-body text-secondary">讀取中…</p>

  const view = (c: Concept, onBack?: () => void) => (
    <ConceptView
      key={c.id}
      project={project}
      c={c}
      root={fixture ? undefined : roots.get(c.where)}
      rootName={roots.has(c.where) ? rootName(roots.get(c.where)!) : undefined}
      onBack={onBack}
      onOpen={fixture ? undefined : onOpen}
    />
  )
  if (fixture) {
    const c = list.find((c) => c.id === fromHash(hash))
    const k = openRootOf(list, roots, hash)
    if (k) return <RootPage key={hash} project={project} k={k} root={roots.get(k)!} list={list} focus={c} />
    const mine = (where: string) => list.filter((x) => x.where === where)
    const access = mine("zeabur").find((x) => x.type === "access")
    return (
      <PageColumn width="content" className="mb-16 pt-6 md:pt-8">
        <div className="flex flex-col gap-6">
          <PageHeader
            title={<span translate="no">{c ? SECTION[c.where] : fixture.name}</span>}
            description={c ? undefined : "從左邊選一個服務或資料庫，會打開它平常的頁面。"}
          />
          {c ? (
            <ConceptView key={c.id} project={project} c={c} />
          ) : (
            <Panel title="概況">
              <Rows>
                {[...roots].map(([rk, o]) => {
                  const h = worst(mine(rk).map((x) => x.health))
                  return (
                    <Row key={rk} label={<span translate="no">{rootName(o)}</span>}>
                      <span className="flex items-center gap-2">
                        <StatusDot health={h} />
                        {STATE[h]}
                      </span>
                    </Row>
                  )
                })}
                <Row label="需要處理">{mine("attention").length ? `${mine("attention").length} 項` : "沒有"}</Row>
                <Row label="沒有歸屬">{mine("other").length ? `${mine("other").length} 項` : "沒有"}</Row>
                {access ? (
                  <Row label="成員">
                    {access.members.length} 位成員可以存取，在
                    <Link to="/members" className="mx-1 text-link underline-offset-2 hover:underline">
                      成員
                    </Link>
                    頁管理
                  </Row>
                ) : null}
              </Rows>
            </Panel>
          )}
        </div>
      </PageColumn>
    )
  }

  const selected = list.find((c) => c.id === picked) ?? (wide ? list.find((c) => c.where === "attention") : undefined)
  return (
    <div className="flex min-h-0 flex-1 gap-6">
      <nav aria-label="專案內容" className="flex w-full shrink-0 flex-col self-start rounded-xl border border-v2-border bg-card p-2 md:w-80">
        <Tree list={list} roots={roots} selected={selected?.id} item={(c) => ({ onClick: () => setPicked(c.id) })} />
      </nav>
      {selected ? (
        <div className="fixed inset-0 z-40 overflow-y-auto bg-background p-4 md:sticky md:top-4 md:z-auto md:min-w-0 md:flex-1 md:self-start md:overflow-visible md:bg-transparent md:p-0">
          {view(selected, () => setPicked(undefined))}
        </div>
      ) : (
        <p className="hidden flex-1 pt-10 text-center type-body text-secondary md:block">從左邊選一項</p>
      )}
    </div>
  )
}

const SECTION: Record<string, string> = { attention: "需要處理", shared: "專案共用", zeabur: "Zeabur 管理", other: "其他" }
const STATE: Record<Health, string> = { ok: "正常", warn: "需要注意", fail: "失敗", progress: "進行中", idle: "沒有狀態" }
const first = (re: RegExp, s?: string) => s?.match(re)?.[1]
const mono = (v: ReactNode) => (
  <span className="font-mono text-sm break-all" translate="no">
    {v}
  </span>
)

/** What a person wants to know about the concept, read from the objects behind it. */
function facts(c: Concept): [string, ReactNode][] {
  const k = (kind: string) => c.members.filter((m) => m.kind === kind)
  const y = (kind: string) => k(kind)[0]?.yaml
  switch (c.type) {
    case "run": {
      const w = c.members.find((m) => m.kind !== "Pod" && m.kind !== "ReplicaSet")
      const pods = k("Pod")
      return [
        ["映像", mono(first(/image: (\S+)/, w?.yaml) ?? "—")],
        ["執行個體", `${pods.filter((p) => p.ready === "ok").length} / ${pods.length} 個就緒`],
        ["記憶體上限", first(/memory: (\S+)\n\s+requests/, w?.yaml) ?? "沒有設定"],
      ]
    }
    case "domain": {
      const ing = y("Ingress")
      const cert = k("Certificate")[0]
      const mws = k("Middleware")
      return [
        ["網址", mono(`https://${c.title}`)],
        ["指向", mono(`${first(/service:\n\s+name: (\S+)/, ing) ?? "—"}:${first(/port:\n\s+(?:name|number): (\S+)/, ing) ?? ""}`)],
        ["憑證", cert ? `${cert.why ?? STATE[cert.ready]}（${first(/cluster-issuer: (\S+)/, ing) ?? "cert-manager"}）` : "沒有"],
        ...(mws.length ? [["轉址與規則", mws.map((m) => m.name).join("、")] as [string, ReactNode]] : []),
      ]
    }
    case "address":
      return k("Service").flatMap((svc) =>
        all(/- name: (\S+)\n(?:\s+nodePort: \d+\n)?\s+port: (\d+)/g, svc.yaml).length
          ? [...svc.yaml.matchAll(/- name: (\S+)\n(?:\s+nodePort: \d+\n)?\s+port: (\d+)/g)].map(
              (m) => [m[1]!, mono(`${svc.name}:${m[2]}${/type: LoadBalancer/.test(svc.yaml) ? "（對外）" : ""}`)] as [string, ReactNode],
            )
          : [],
      )
    case "vars": {
      const v = c.members.find((m) => m.kind === "ConfigMap" || m.kind === "Secret")
      const keys = all(/^  ([A-Za-z0-9_.-]+):/gm, v?.yaml.split(/\n(?:data|stringData):\n/)[1] ?? "")
      const ext = y("ExternalSecret")
      return [
        ["種類", v?.kind === "Secret" ? "機密變數" : "設定檔"],
        ["變數", keys.length ? mono(keys.join("、")) : "看不到內容"],
        ...(ext ? [["同步自", `密鑰來源 ${first(/secretStoreRef:\n\s+kind: \S+\n\s+name: (\S+)/, ext) ?? ""}，每 ${first(/refreshInterval: (\S+)/, ext) ?? "—"}`] as [string, ReactNode]] : []),
      ]
    }
    case "disk": {
      const pvc = y("PersistentVolumeClaim")
      return [
        ["容量", first(/storage: (\S+)/, pvc) ?? "—"],
        ["儲存類別", first(/storageClassName: (\S+)/, pvc) ?? "預設"],
        ["備份", c.backup ?? "沒有"],
      ]
    }
    case "backup": {
      const sch = y("Schedule")
      const mdb = c.members.find((m) => m.group === "k8s.mariadb.com")?.yaml
      if (mdb)
        return [
          ["排程", /cron:/.test(mdb) ? cron(first(/cron: (.+)/, mdb)) : "手動，每次一個 Backup"],
          ...(/maxRetention/.test(mdb) ? [["保留", `${Number.parseInt(first(/maxRetention: (\d+)h/, mdb) ?? "0") / 24} 天`] as [string, ReactNode]] : []),
          ["存放位置", mono(`${first(/bucket: (\S+)/, mdb) ?? "—"}${first(/prefix: (\S+)/, mdb) ? `/${first(/prefix: (\S+)/, mdb)}` : ""}`)],
          ["方式", "mariadb-operator"],
        ]
      const keep = ["keepLast", "keepDaily", "keepWeekly"].map((n) => first(new RegExp(`${n}: (\\d+)`), sch)).filter(Boolean)
      return sch
        ? [
            ["排程", cron(first(/backup:[\s\S]*?schedule: (.+)/, sch))],
            ["保留", keep.length ? `最近 ${keep[0]} 份、每天 ${keep[1]} 份、每週 ${keep[2]} 份` : "—"],
            ["存放位置", mono(first(/bucket: (\S+)/, sch) ?? "—")],
            ["備份檔", `${k("Snapshot").length} 份`],
          ]
        : [["方式", "手動，由 CloudNativePG 執行"]]
    }
    case "store": {
      const st = y("SecretStore")
      return [
        ["服務", mono(first(/server: (\S+)/, st) ?? "—")],
        ["路徑", mono(first(/path: (\S+)/, st) ?? "—")],
      ]
    }
    case "other": {
      const m = c.members[0]!
      return [
        ["種類", mono(`${m.kind}${m.group ? ` · ${m.group}` : ""}`)],
        ["為什麼在這裡", "沒有服務或資料庫擁有它，catalog 也沒有說明它屬於誰"],
      ]
    }
    default:
      return [["項目", c.members.map((m) => m.name).join("、")]]
  }
}

function ConceptView({
  project,
  c,
  root,
  rootName,
  onBack,
  onOpen,
  shared,
}: {
  project: string
  c: Concept
  root?: Owner
  rootName?: string
  /** Shown on a root's page but shared with other roots. */
  shared?: boolean
  /** Shown on phones when the tree sits on the same page. */
  onBack?: () => void
  /** Opens an object in the side sheet; without it the YAML opens inline. */
  onOpen?: (key: string) => void
}) {
  const href = root ? ownerHref(project, root) : undefined
  const [inline, setInline] = useState<string | undefined>()
  return (
    <div className="flex min-w-0 flex-col gap-4">
      {onBack ? (
        <Button variant="ghost" size="sm" className="self-start md:hidden" onClick={onBack}>
          <ArrowLeftIcon aria-hidden="true" data-icon="inline-start" />
          返回
        </Button>
      ) : null}
      <p className="-mb-3 flex items-center gap-1.5 type-nano text-tertiary [&_svg]:size-3.5">
        {ICON[c.type]}
        {WORD[c.type]}
        {rootName ? <span translate="no">· {rootName}</span> : null}
        {shared ? <span>· 專案共用</span> : null}
      </p>
      <PageHeader
        size="name"
        title={<span translate="no">{c.title}</span>}
        badges={<StatusPill health={c.health} size="sm">{STATE[c.health]}</StatusPill>}
        actions={
          href ? (
            <a href={href} className={buttonVariants({ variant: "outline", size: "sm" })}>
              打開服務頁
            </a>
          ) : undefined
        }
        description={c.attention ?? c.summary}
      />
      <Panel title="設定">
        <Rows>
          {facts(c).map(([label, value]) => (
            <Row key={label} label={label}>
              {value}
            </Row>
          ))}
        </Rows>
      </Panel>
      {c.runs?.length ? (
        <Panel title="執行紀錄" bodyClassName="p-0">
          <ul>
            {c.runs.map((r) => (
              <li key={r.obj.key} className="flex items-center gap-3 border-t border-rule px-5 py-2.5 type-body first:border-t-0">
                <StatusDot health={r.muted && r.health === "fail" ? "idle" : r.health} />
                <span className="w-24 shrink-0" title={r.obj.name}>
                  <Ago iso={r.obj.createdAt} />
                </span>
                <span className={cn("min-w-0 flex-1 md:truncate", r.health === "fail" && !r.muted ? "text-fail-strong" : "text-secondary")}>
                  {r.health === "fail" ? (r.obj.why ?? "失敗") + (r.muted ? "（之後已經成功）" : "") : "成功"}
                </span>
              </li>
            ))}
          </ul>
        </Panel>
      ) : null}
      <details className="group rounded-xl border border-v2-border bg-card">
        <summary className="flex cursor-pointer list-none items-center gap-2 px-5 py-3 type-body text-secondary hover:text-main">
          <CaretRightIcon className="size-3.5 transition-transform group-open:rotate-90" aria-hidden="true" />
          詳細
          <span className="type-nano text-tertiary">{c.members.length} 個 Kubernetes 物件</span>
        </summary>
        <ul className="border-t border-rule">
          {c.members.map((m) => (
            <li key={m.key} className="border-t border-rule first:border-t-0">
              <button type="button" onClick={() => (onOpen ? onOpen(m.key) : setInline(inline === m.key ? undefined : m.key))} className="flex w-full items-center gap-3 px-5 py-2.5 text-left type-body hover:bg-hover">
                <StatusDot health={m.ready} />
                <span className="min-w-0 flex-1 truncate" translate="no">
                  {m.name}
                </span>
                <span className="shrink-0 type-nano text-tertiary" translate="no">
                  {m.kind}
                </span>
              </button>
              {inline === m.key ? (
                <pre className="overflow-x-auto bg-muted px-5 py-3 font-mono text-xs text-secondary" translate="no">
                  {m.yaml || "（模擬資料沒有這個物件的內容）"}
                </pre>
              ) : null}
            </li>
          ))}
        </ul>
      </details>
    </div>
  )
}

// ---------- PROTOTYPE (VITE_PROTO_BACKUPS=1): the tree from the cluster's real objects ----------

const KUBERNETES = new Set(["ConfigMap/kube-root-ca.crt", "ServiceAccount/default"])
/** A run of one of these is a backup or a task, not part of a service. */
const RUNS = new Set(["Backup", "Prune", "CronJob", "Job"])

/** The concepts of the real project. A database's objects belong to the database, and backup runs
 * belong to no service: the backup rows take them. */
export function useLiveConcepts(project: string) {
  const kinds = useQuery(objectsQuery(project, { all: true })).data?.items ?? []
  const raw = useQuery({ ...projectQuery(project), select: undefined }).data
  const dbs = useQuery(databasesQuery(project)).data?.items ?? []
  const kept = new Set(raw ? withoutBackups(raw).project.services.map((s) => `${s.kind}/${s.name}`) : [])
  const parts = new Set((raw?.services ?? []).map((s) => `${s.kind}/${s.name}`).filter((k) => !kept.has(k)))
  const health = new Map((raw?.services ?? []).map((s) => [`${s.kind}/${s.name}`, s.status.health] as const))
  const items = useItems(project, kinds)
    // Every namespace has these; nobody in the project made them.
    .filter((i) => !KUBERNETES.has(`${i.kind}/${i.name}`) && !(i.kind === "Pod" && i.ownerKind === "Job"))
    .map((i): Item => {
      // A mariadb-operator Backup runs as a Job of the same name; the Job says whether it worked.
      const h = health.get(`${i.kind}/${i.name}`) ?? (i.kind === "Backup" ? health.get(`Job/${i.name}`) : undefined)
      const own = h && h !== "ok" ? { ...i, health: h } : i
      if (RUNS.has(i.ownerKind ?? "")) return { ...own, owner: { type: "none" } }
      if (own.owner.type !== "service") return own
      const db = dbs.find((d) => d.name === own.owner.name)
      if (db) return { ...own, owner: { type: "database", engine: db.engine, name: db.name } }
      if (parts.has(`${own.owner.kind}/${own.owner.name}`)) return { ...own, owner: { type: "none" } }
      return own
    })
  const objs = useObjects(project, items)
  if (!objs || !kinds.length) return undefined
  return { list: concepts(objs), roots: rootsOf(objs) }
}

const conceptPage = (project: string, c: Concept) => (
  <Link to="/projects/$project/objects" params={{ project }} search={{ variant: "G2-live" }} hash={c.id} />
)

/** Where a row opens: the tab of the service or database page that already shows it, else its own page. */
function destination(project: string, c: Concept, root?: Owner) {
  if (root?.type === "service") {
    const tab = { run: undefined, domain: "networking", address: "networking", vars: "variables", disk: "storage" }[
      c.type as "run" | "domain" | "address" | "vars" | "disk"
    ]
    if (c.type === "backup" || !(c.type in { run: 1, domain: 1, address: 1, vars: 1, disk: 1 })) return conceptPage(project, c)
    return <Link {...serviceLink(project, root, { tab: tab as "networking" | undefined })} />
  }
  if (root?.type === "database")
    return <Link {...databaseLink(project, root, c.type === "backup" ? "backups" : undefined)} />
  return conceptPage(project, c)
}

/** The concept tree in the project sidebar, from real objects. */
export function LiveSidebar({ project }: { project: string }) {
  const live = useLiveConcepts(project)
  const path = useRouterState({ select: (s) => s.location.pathname })
  const hash = useRouterState({ select: (s) => s.location.hash })
  if (!live) return null
  const { list, roots } = live
  const onConcept = path.endsWith("/objects")
  const pageOf = (o: Owner) =>
    o.type === "service"
      ? `/projects/${project}/services/${o.kind}/${o.name}`
      : o.type === "database"
        ? `/projects/${project}/databases/${o.engine}/${o.name}`
        : ""
  const openRoot = onConcept
    ? openRootOf(list, roots, hash)
    : [...roots].find(([, o]) => pageOf(o) && decodeURIComponent(path) === pageOf(o))?.[0]
  return (
    <Tree
      list={list}
      roots={roots}
      selected={onConcept ? list.find((c) => c.id === fromHash(hash))?.id : undefined}
      item={(c) => ({ render: destination(project, c, roots.get(c.where)) })}
      rootLink={(k) => {
        const o = roots.get(k)!
        return o.type === "database" ? <Link {...databaseLink(project, o)} /> : <Link {...serviceLink(project, o as { kind: string; name: string })} />
      }}
      openRoot={openRoot}
    />
  )
}

/** A row that no service or database page shows: backup history, shared things, things nobody owns. */
export function LiveConceptPage({ project }: { project: string }) {
  const live = useLiveConcepts(project)
  const hash = useRouterState({ select: (s) => s.location.hash })
  if (!live) return <p className="py-10 text-center type-body text-secondary">讀取中…</p>
  const c = live.list.find((x) => x.id === fromHash(hash))
  const root = c && live.roots.get(c.where)
  return (
    <PageColumn width="content" className="mb-16 pt-6 md:pt-8">
      {c ? (
        <ConceptView project={project} c={c} root={root} rootName={root ? rootName(root) : undefined} />
      ) : (
        <PageHeader title="從左邊選一項" />
      )}
    </PageColumn>
  )
}
