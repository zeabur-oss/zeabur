import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import {
  failedReads,
  homeRows,
  homeState,
  uncheckedNotes,
  uncheckedProjects,
  type HomeFacts,
} from "@/model/home"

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
  unchecked: [],
  partial: [],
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
    expect(says({ partial: ["Members"] }).health).toBe("warn")
    expect(says({ unchecked: ["shop"] }).health).toBe("warn")
    expect(says({ partial: ["Members"] }, []).health).toBe("warn")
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
  expect(uncheckedNotes(facts({ partial: ["Members"] })).partial).toEqual([])
  expect(uncheckedNotes(facts({ partial: ["Members"], others: 1 })).partial).toEqual(["Members"])
})

test("Home includes incomplete projects once even when the problems read missed them", () => {
  const error = { code: 500, reason: "InternalError", message: "Unavailable" }
  const shop = { ...project("ok"), name: "shop" }
  const partial = {
    ...shop,
    workloads: { ...shop.workloads, errors: [error] } as Schemas.ProjectWorkloads,
  }
  for (const incomplete of [partial, { ...shop, workloads: { error } }]) {
    const projects = [project("ok"), incomplete]
    for (const unchecked of [[], ["shop"]]) {
      const state = homeState(
        t,
        projects,
        facts({ unchecked: uncheckedProjects(projects, unchecked) }),
      )
      expect(state.text).toBe("Couldn't fully check 1 project.")
    }
  }
  const unchecked = uncheckedProjects([{ ...shop, workloads: { error: { ...error, code: 403 } } }])
  expect(homeState(t, [project("ok")], facts({ unchecked })).text).toBe("Your service is running.")
})

test("Home names the projects whose checks failed", () => {
  expect(uncheckedProjects([], ["shop", "docs", "shop"])).toEqual(["shop", "docs"])
})

test("a partial summary names the failed sources, even with no listed problems", () => {
  const partial = ["cluster problems", "Members"]
  expect(homeState(t, [], facts({ partial })).text).toContain("cluster problems and Members")
})
