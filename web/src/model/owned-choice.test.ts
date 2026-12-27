import { describe, expect, it } from "bun:test"

import type { Schemas } from "@/api/client"
import { asChosen, offeredOf, toggled, withChosen, withoutOffered } from "@/model/owned-choice"

const deletion: Schemas.Change = {
  op: "delete",
  resource: { group: "apps", version: "v1", resource: "deployments" },
  name: "web",
  owned: true,
}

const warnings: Schemas.PlanWarning[] = [
  {
    type: "deletesOwned",
    target: { kind: "Deployment", name: "web" },
    objects: [
      { kind: "Service", name: "web" },
      { kind: "Ingress", name: "web" },
    ],
  },
  {
    type: "stays",
    object: { kind: "PersistentVolumeClaim", name: "web-data" },
    reason: "notSelected",
  },
  {
    type: "stays",
    object: { kind: "Secret", name: "shared" },
    reason: "shared",
    workloads: [{ kind: "Deployment", name: "api" }],
  },
]

describe("offeredOf", () => {
  it("offers a repository match without choosing it", () => {
    const object = { kind: "Build", name: "other" }
    const offered = offeredOf([deletion], {
      warnings: [{ type: "stays", reason: "repositoryOnly", object }],
    })
    expect(offered).toEqual([{ object, selected: false, repositoryOnly: true }])
    expect(asChosen(offered, [object])).toEqual([{ object, selected: true, repositoryOnly: true }])
  })

  it("lists what goes and what was not chosen, routes first and claims last", () => {
    expect(offeredOf([deletion], { warnings })).toEqual([
      { object: { kind: "Ingress", name: "web" }, selected: true },
      { object: { kind: "Service", name: "web" }, selected: true },
      { object: { kind: "PersistentVolumeClaim", name: "web-data" }, selected: false },
    ])
  })

  it("keeps a chosen certificate Secret on the list while its Ingress stays", () => {
    const kept: Schemas.PlanWarning = {
      type: "stays",
      object: { kind: "Secret", name: "web-tls" },
      reason: "usedByRoute",
      owner: { kind: "Ingress", name: "web" },
    }
    const offered = offeredOf([deletion], { warnings: [kept] })
    expect(asChosen(offered, [kept.object])).toEqual([{ object: kept.object, selected: true }])
    expect(withoutOffered([kept], offered ?? [])).toEqual([kept])
  })

  it("offers nothing for a deletion without owned", () => {
    expect(offeredOf([{ ...deletion, owned: false }], { warnings })).toBeUndefined()
  })

  it("offers only the disks of a store, and still names what goes with it", () => {
    const store: Schemas.Change = {
      op: "delete",
      resource: { group: "seaweed.seaweedfs.com", version: "v1", resource: "seaweeds" },
      name: "files",
      owned: true,
    }
    const target = { kind: "Seaweed", name: "files" }
    const disk = (name: string) => ({ kind: "PersistentVolumeClaim", name })
    const secret = { kind: "Secret", name: "files-s3" }
    const made: Schemas.PlanWarning = { type: "deletesOwned", target, objects: [secret] }
    expect(offeredOf([store], { warnings: [made] })).toBeUndefined()
    const said: Schemas.PlanWarning[] = [
      made,
      { type: "deletesOwned", target, objects: [disk("mount0-files-volume-2")] },
      { type: "stays", object: disk("mount0-files-volume-1"), reason: "notSelected" },
    ]
    const offered = offeredOf([store], { warnings: said }) ?? []
    expect(offered).toEqual([
      { object: disk("mount0-files-volume-1"), selected: false },
      { object: disk("mount0-files-volume-2"), selected: true },
    ])
    expect(withoutOffered(said, offered)).toEqual([made])
  })
})

describe("the choice", () => {
  it("selecting the claim keeps the others chosen", () => {
    const offered = offeredOf([deletion], { warnings }) ?? []
    const chosen = toggled(offered, { kind: "PersistentVolumeClaim", name: "web-data" }, true)
    expect(chosen).toEqual([
      { kind: "Ingress", name: "web" },
      { kind: "Service", name: "web" },
      { kind: "PersistentVolumeClaim", name: "web-data" },
    ])
  })

  it("goes into the service's deletion only", () => {
    const other: Schemas.Change = { op: "restart", workload: { kind: "Deployment", name: "api" } }
    const chosen = [{ kind: "Service", name: "web" }]
    expect(withChosen([deletion, other], chosen)).toEqual([{ ...deletion, with: chosen }, other])
  })
})

describe("withoutOffered", () => {
  it("keeps only what stays whatever is chosen", () => {
    const offered = offeredOf([deletion], { warnings }) ?? []
    expect(withoutOffered(warnings, offered)).toEqual([warnings[2]])
  })
})

describe("asChosen", () => {
  it("ticks the new choice before the next plan comes", () => {
    const offered = offeredOf([deletion], { warnings }) ?? []
    const chosen = [{ kind: "PersistentVolumeClaim", name: "web-data" }]
    expect(asChosen(offered, chosen)?.map((o) => o.selected)).toEqual([false, false, true])
  })

  it("keeps the plan's selection without a choice", () => {
    const offered = offeredOf([deletion], { warnings })
    expect(asChosen(offered, undefined)).toBe(offered)
  })
})
