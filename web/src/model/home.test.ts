import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { failedReads, homeRows, homeState, uncheckedNotes, type HomeFacts } from "@/model/home"

const t = translator(en)

const problem = (id: string, severity: Schemas.Health) =>
  ({ id, diagnosis: { severity } }) as Partial<Schemas.ListedProblem> as Schemas.ListedProblem

const project = (health: Schemas.Health) => {
  const services = [{ health } as Partial<Schemas.ServiceSummary> as Schemas.ServiceSummary]
  const workloads = { health: { services: 1 }, services } as Partial<Schemas.ProjectWorkloads>
  return { workloads } as Partial<Schemas.ProjectSummary> as Schemas.ProjectSummary
}

const facts = (some: Partial<HomeFacts> = {}): HomeFacts => ({
  stopping: 0,
  others: 0,
  unchecked: 0,
  partial: false,
  ...some,
})

describe("homeRows", () => {
  test("what stops a service comes before a worse-looking notice, in the server's order", () => {
    const { list, stopping } = homeRows(
      [problem("disk", "warn"), problem("b", "fail"), problem("a", "fail")],
      [{ key: "skew", health: "fail" }],
    )
    expect(list.map((row) => row.key)).toEqual(["b", "a", "skew", "disk"])
    expect(stopping).toBe(2)
  })
})

describe("homeState", () => {
  const says = (some: Partial<HomeFacts>, projects = [project("ok")]) =>
    homeState(t, projects, facts(some))

  test("counts what stops a service apart from the rest", () => {
    expect(says({ stopping: 1, others: 2 })).toEqual({
      text: "1 problem affects services, and 2 other things need attention.",
      health: "fail",
    })
    expect(says({ others: 1 })).toEqual({ text: "1 thing needs attention.", health: "warn" })
  })

  test("is not fine when a read failed", () => {
    expect(says({ partial: true }).health).toBe("warn")
    expect(says({ unchecked: 1 }).health).toBe("warn")
    expect(says({ partial: true }, []).health).toBe("warn")
  })

  test("without a problem, says what is rolling out, else that all run", () => {
    expect(says({}, [project("progress")]).health).toBe("progress")
    expect(says({})).toEqual({ text: "Your service is running.", health: "ok" })
    expect(says({}, []).health).toBe("idle")
  })
})

test("a read the person has no right to is not a failed one", () => {
  const error = (code: number) => ({ code }) as Schemas.Status
  expect(failedReads([error(403)])).toBe(false)
  expect(failedReads([error(403), error(500)])).toBe(true)
  expect(failedReads(undefined)).toBe(false)
})

test("a partial read is said once", () => {
  expect(uncheckedNotes(facts({ partial: true })).partial).toBe(false)
  expect(uncheckedNotes(facts({ partial: true, others: 1 })).partial).toBe(true)
})
