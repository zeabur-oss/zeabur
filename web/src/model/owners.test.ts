import { expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { controlledBy, groupListed, ownerChain, projectRoots, type Owner } from "@/model/owners"
import type { Role, Service } from "@/model/service"
import { owner as ownerOf, service as serviceOf } from "@/test/fixtures"

const controller = (owner: Owner) => [
  {
    apiVersion: owner.apiVersion,
    kind: owner.kind,
    name: owner.metadata.name ?? "",
    uid: owner.metadata.uid ?? "",
    controller: true,
  },
]

const owner = (
  apiVersion: string,
  kind: string,
  name: string,
  created: string,
  parent?: Owner,
): Owner =>
  ownerOf({
    id: `projects/p/objects/${apiVersion}/${kind.toLowerCase()}s/${name}`,
    apiVersion,
    kind,
    metadata: {
      name,
      uid: `uid-${kind}-${name}`,
      creationTimestamp: created,
      ...(parent ? { ownerReferences: controller(parent) } : {}),
    },
    rollup: "ok",
  })

const service = (kind: Service["kind"], name: string, role: Role, parent?: Owner) =>
  serviceOf({ kind, name, role, ownerReferences: parent ? controller(parent) : [] })

const schedule = owner("k8up.io/v1", "Schedule", "db-data", "2026-10-01T00:00:00Z")
const newBackup = owner(
  "k8up.io/v1",
  "Backup",
  "db-data-backup-b",
  "2026-10-26T06:00:00Z",
  schedule,
)
const oldBackup = owner(
  "k8up.io/v1",
  "Backup",
  "db-data-backup-a",
  "2026-10-25T06:00:00Z",
  schedule,
)
const prune = owner("k8up.io/v1", "Prune", "db-data-prune-drhxr", "2026-10-26T07:00:00Z", schedule)
const k8upJobs = [
  service("Job", "backup-db-data-backup-b", "job", newBackup),
  service("Job", "backup-db-data-backup-a", "job", oldBackup),
  service("Job", "prune-db-data-prune-drhxr", "job", prune),
]
const backups = (owner: Owner): Owner => ({ ...owner, capability: "backups" })

test("an owner's runs fold under it, newest first, older runs of a kind marked", () => {
  const [root] = projectRoots(k8upJobs, [schedule, newBackup, oldBackup, prune])
  expect(root?.owner).toBe(schedule)
  expect(root?.entries.map((e) => [e.run?.metadata.name, e.older])).toEqual([
    ["db-data-prune-drhxr", false],
    ["db-data-backup-b", false],
    ["db-data-backup-a", true],
  ])
})

test("a backup schedule and its runs are not services: they go with what they back up", () => {
  const api = service("Deployment", "api", "web")
  const owners = [schedule, newBackup, oldBackup, prune].map(backups)
  const roots = projectRoots([api, ...k8upJobs], owners)
  expect(roots.map((r) => r.lead.name)).toEqual(["api"])
})

test("a CronJob looks as it does today: its runs fold into it", () => {
  const cron = owner("batch/v1", "CronJob", "invoice-run", "2026-10-01T00:00:00Z")
  const services = [
    service("CronJob", "invoice-run", "job"),
    service("Job", "invoice-run-1", "job", cron),
  ]
  const roots = projectRoots(services, [cron])
  expect(roots.map((r) => [r.owner, r.lead.name])).toEqual([[undefined, "invoice-run"]])
})

test("a Job whose owner the document lacks stays a root of its own", () => {
  const roots = projectRoots(k8upJobs.slice(0, 1), [])
  expect(roots.map((r) => r.lead.name)).toEqual(["backup-db-data-backup-b"])
})

test("builds are left out", () => {
  const run = owner("builder.zeabur.com/v1alpha1", "BuildRun", "site-1", "2026-10-26T00:00:00Z")
  expect(projectRoots([service("Job", "site-1", "job", run)], [run])).toEqual([])
})

test("a root goes to the group of its strongest workload", () => {
  const app = owner("apps.example.com/v1", "App", "shop", "2026-10-01T00:00:00Z")
  const services = [
    { ...service("Deployment", "shop-worker", "worker", app), group: "jobs" },
    { ...service("Deployment", "shop-web", "web", app), group: "shop" },
  ]
  const groups = groupListed(projectRoots(services, [app]))
  expect(groups.map((g) => [g.name, g.items.map(({ root }) => root?.owner?.kind)])).toEqual([
    ["shop", ["App"]],
  ])
})

test("named groups come first and the roots in no group last", () => {
  const shop = { ...service("Deployment", "shop", "web"), group: "shop" }
  const api = service("Deployment", "api", "worker")
  const groups = groupListed(projectRoots([api, shop], []))
  expect(groups.map((g) => [g.name ?? "", g.items.map(({ root }) => root?.lead.name)])).toEqual([
    ["shop", ["shop"]],
    ["", ["api"]],
  ])
})

test("with no group, every root shares one list", () => {
  const db = service("StatefulSet", "db", "data")
  const api = service("Deployment", "api", "worker")
  const groups = groupListed(projectRoots([db, api], []))
  expect(groups.map((g) => [g.name ?? "", g.items.map(({ root }) => root?.lead.name)])).toEqual([
    ["", ["api", "db"]],
  ])
})

test("a root takes the group of any of its workloads when its lead has none", () => {
  const app = owner("apps.example.com/v1", "App", "shop", "2026-10-01T00:00:00Z")
  const services = [
    { ...service("Deployment", "shop-worker", "worker", app), group: "shop" },
    service("Deployment", "shop-web", "web", app),
  ]
  const groups = groupListed(projectRoots(services, [app]))
  expect(groups.map((g) => [g.name, g.items.map(({ root }) => root?.owner?.kind)])).toEqual([
    ["shop", ["App"]],
  ])
})

test("a database sits in its group among the roots, by name", () => {
  const web = { ...service("Deployment", "web", "web"), group: "shop" }
  const api = service("Deployment", "api", "worker")
  const database = { name: "orders", group: "shop" } as Schemas.Database
  const cache = { name: "cache" } as Schemas.Database
  const groups = groupListed(projectRoots([web, api], []), [database, cache])
  expect(
    groups.map((g) => [g.name ?? "", g.items.map((i) => i.root?.lead.name ?? i.database?.name)]),
  ).toEqual([
    ["shop", ["orders", "web"]],
    ["", ["api", "cache"]],
  ])
})

test("the chain names each owner up to the root", () => {
  const chain = ownerChain(k8upJobs[2] as Service, [schedule, prune])
  expect(chain.map((o) => `${o.kind} ${o.metadata.name}`)).toEqual([
    "Prune db-data-prune-drhxr",
    "Schedule db-data",
  ])
})

test("a backup run names the Job it controls", () => {
  const owners = [schedule, newBackup, oldBackup, prune]
  expect(controlledBy(k8upJobs, owners, newBackup.id).map((s) => s.name)).toEqual([
    "backup-db-data-backup-b",
  ])
  expect(controlledBy(k8upJobs, owners, schedule.id)).toEqual([])
  expect(controlledBy(k8upJobs, owners, "projects/p/objects/x")).toEqual([])
})
