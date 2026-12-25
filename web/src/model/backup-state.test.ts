import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { stateBadge } from "@/model/backup-state"
import { echoT } from "@/test/fixtures"

const run = (outcome: Schemas.BackupOutcome, over: Partial<Schemas.BackupRun> = {}) =>
  ({
    name: `run-${outcome}`,
    provider: "k8up",
    targets: [],
    outcome,
    startedAt: "2026-10-14T02:00:00Z",
    ...over,
  }) as Schemas.BackupRun

const HEALTH: Partial<Record<Schemas.BackupState, Schemas.Health>> = { unknown: "idle" }

const coverage = (
  state: Schemas.BackupState,
  points: Schemas.BackupRun[],
  kind: Schemas.BackupTargetKind = "volume",
): Schemas.BackupCoverage => ({
  target: { kind, name: "data" },
  state,
  health: HEALTH[state] ?? "warn",
  scheduledBy: [],
  inProject: false,
  points,
  backedUp: false,
  errors: [],
})

describe("a target's state badge", () => {
  test("failing stays failing when only running backups are kept", () => {
    expect(stateBadge(echoT, coverage("failing", [run("running")]))).toEqual({
      pill: true,
      health: "warn",
      label: "backups.failed",
      dot: true,
    })
  })

  test("unknown never shows an older success", () => {
    const badge = stateBadge(echoT, coverage("unknown", [run("succeeded")]))
    expect(badge.pill && badge.health).toBe("idle")
  })

  test("a volume without a schedule warns even after an older success", () => {
    const badge = stateBadge(echoT, coverage("unscheduled", [run("succeeded")]))
    expect(badge.pill && [badge.health, badge.label]).toEqual(["warn", "backups.unscheduled"])
  })
})
