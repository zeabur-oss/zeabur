import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { lossText } from "@/components/plan/preview"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"

const redis: Schemas.WorkloadRef = { kind: "StatefulSet", name: "redis" }
const text = (replicas: number) =>
  lossText(translator(en), { kind: "claimsOfStatefulSet", workload: redis, claim: "data" }, [
    { workload: redis, actions: ["scale"], fromReplicas: 3, replicas, downtime: replicas === 0 },
  ])

describe("the disks a StatefulSet deletes with its replicas", () => {
  test("are all of them when it is paused", () => {
    expect(text(0)).toBe("The disks of redis are deleted with all their data.")
  })

  test("are those of the replicas it loses when some stay", () => {
    expect(text(1)).toStartWith("The disks of the removed replicas of redis are deleted")
  })
})
