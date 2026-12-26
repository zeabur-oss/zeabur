import { describe, expect, test } from "bun:test"

import {
  backupFates,
  dataFate,
  heldKind,
  projectDeletionOf,
  recentBackup,
  restoreAfterDeletion,
  volumeFates,
} from "@/model/project-deletion"

const now = Date.parse("2026-10-26T12:00:00Z")

describe("project deletion", () => {
  test("a volume's data follows its reclaim policy, and an unread policy is not guessed", () => {
    expect(dataFate({ claim: "data", reclaimPolicy: "Delete", volume: "pv-1" })).toBe("deleted")
    expect(dataFate({ claim: "data", reclaimPolicy: "Retain", volume: "pv-1" })).toBe("kept")
    expect(dataFate({ claim: "data", reclaimPolicy: "Recycle", volume: "pv-1" })).toBe("deleted")
    expect(dataFate({ claim: "data", volume: "pv-1" })).toBe("unknown")
  })

  test("volumes with different fates are all named, but for one that never held data", () => {
    const volumes = [
      { claim: "uploads", reclaimPolicy: "Retain", volume: "pv-1" },
      { claim: "data", reclaimPolicy: "Delete", volume: "pv-2" },
      { claim: "old", volume: "pv-3" },
      { claim: "never-used" },
    ]
    expect(volumeFates(volumes)).toEqual([
      { fate: "deleted", claims: ["data"] },
      { fate: "kept", claims: ["uploads"] },
      { fate: "unknown", claims: ["old"] },
    ])
  })

  test("backups kept in the project go with it, grouped by what keeps them", () => {
    const fates = backupFates([
      { kind: "database", name: "pg", fate: "goes", keptIn: "files" },
      { kind: "volume", name: "uploads", fate: "goes", keptIn: "files" },
      { kind: "database", name: "orders", fate: "stays" },
      { kind: "project", name: "shop", fate: "unknown" },
    ])
    expect(fates.going.map((g) => [g.keptIn, g.backups.map((b) => b.name)])).toEqual([
      ["files", ["pg", "uploads"]],
    ])
    expect(fates.staying.map((b) => b.name)).toEqual(["orders"])
    expect(fates.unknown.map((b) => b.name)).toEqual(["shop"])
    expect(backupFates([])).toEqual({ going: [], unknown: [], staying: [] })
  })

  test("the restore offered is the one the cluster can do", () => {
    const orders = { kind: "database", name: "orders", fate: "stays" } as const
    const velero = { kind: "project", name: "shop", fate: "unknown" } as const
    expect(restoreAfterDeletion([orders, velero])).toBe("project")
    // Without a Velero backup of the project, only the S3 backups bring data back.
    expect(restoreAfterDeletion([orders])).toBe("s3")
    expect(restoreAfterDeletion([{ ...orders, fate: "goes", keptIn: "files" }])).toBe(undefined)
    expect(restoreAfterDeletion([])).toBe(undefined)
  })

  test("only a backup that succeeded within a day is recent", () => {
    const run = (outcome: "succeeded" | "failed", finished: string) => ({
      name: "b",
      provider: "k8up",
      outcome,
      finishedAt: finished,
      startedAt: finished,
      targets: [],
    })
    expect(recentBackup(run("succeeded", "2026-10-26T02:00:00Z"), now)).toBe(true)
    expect(recentBackup(run("succeeded", "2026-10-24T12:00:00Z"), now)).toBe(false)
    expect(recentBackup(run("failed", "2026-10-26T11:00:00Z"), now)).toBe(false)
    expect(recentBackup(undefined, now)).toBe(false)
  })

  test("the deletion is found among a plan's warnings", () => {
    const deletion = {
      type: "deletesProject" as const,
      namespace: "shop",
      services: [],
      databases: [],
      volumes: [],
      toolsNamespace: "zeabur-terminals",
      toolsPods: [],
      backups: [],
    }
    expect(
      projectDeletionOf([
        { type: "configNotRolledBack", workload: { kind: "Deployment", name: "web" } },
        deletion,
      ]),
    ).toBe(deletion)
    expect(
      projectDeletionOf([
        { type: "configNotRolledBack", workload: { kind: "Deployment", name: "web" } },
      ]),
    ).toBeUndefined()
  })

  test("a held PostgreSQL database is not called a cluster", () => {
    expect(heldKind({ group: "postgresql.cnpg.io", kind: "Cluster" })).toBe("PostgreSQL")
    expect(heldKind({ group: "postgresql.cnpg.io", kind: "Backup" })).toBe("Backup")
  })
})
