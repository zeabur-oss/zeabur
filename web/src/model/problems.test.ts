import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { problemCause } from "@/model/problems"
import { diagnosis } from "@/test/fixtures"

const t = translator(en)

const problem = (
  names: string[],
  cause: Schemas.Diagnosis["cause"],
  namesOne = false,
): Schemas.ListedProblem => ({
  id: "projects/shop/problems/a",
  project: "shop",
  diagnosis: diagnosis({ cause }),
  namesOne,
  services: names.map((name) => ({
    id: `projects/shop/services/deployment/${name}`,
    project: "shop",
    kind: "Deployment",
    name,
    health: "fail",
    restarts: 0,
  })),
})

describe("a problem's cause", () => {
  const exit = {
    key: "diagnosis.crashLoop.cause.exitCode",
    params: { container: "api", service: "api", exitCode: "1" },
  }

  test("names the service when there is one, and each one when there are several", () => {
    expect(problemCause(t, problem(["api"], exit))).toStartWith("api")
    expect(problemCause(t, problem(["api", "web"], exit))).toStartWith("Each one")
  })

  test("counts the others when it holds for one service only", () => {
    const image = {
      key: "diagnosis.unexplained.cause.none",
      params: { service: "api", stuck: "false" },
    }
    const said = problemCause(t, problem(["api", "web", "worker"], image, true))
    expect(said).toContain("api")
    expect(said).toEndWith("2 more services have the same problem.")
  })
})
