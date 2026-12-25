import { expect, test } from "bun:test"

import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import type { Problem as ProblemBody } from "@/api/client"
import { Problem } from "@/components/problem"

const problem = (over: Partial<ProblemBody>): ProblemBody => ({
  type: "",
  title: "",
  status: 503,
  detail: "",
  fix: "",
  kind: "unavailable",
  summary: { key: "" },
  ...over,
})

/** The text of the page, without the marks around it. */
const shown = (body: ProblemBody) =>
  renderToStaticMarkup(createElement(Problem, { problem: body })).replaceAll(/<[^>]*>/g, "")

const object = (verb: string, kind: string, name: string) => ({
  apiVersion: "v1",
  namespace: "shop",
  verb,
  kind,
  name,
})

test("what stays after a refusal shows with its reason, for a right and for a value", () => {
  const applied = [object("create", "Service", "api"), object("delete", "ConfigMap", "old")]
  const failed = { step: 2, dryRun: false, object: object("patch", "Secret", "keys") }
  for (const [kind, status] of [
    ["forbidden", 403],
    ["invalid", 422],
  ] as const) {
    const text = shown(problem({ kind, status, applied, failed }))
    expect(text).toContain("Service shop/apiCreated")
    expect(text).toContain("Config file shop/oldDeletion requested")
    expect(text).toContain("Secret shop/keysNot changed")
  }
})

test("a lost answer is neither done nor refused", () => {
  const web = object("create", "Service", "web")
  const text = shown(problem({ unknown: web, failed: { step: 0, dryRun: false, object: web } }))
  expect(text).toContain("Service shop/webMay have been created")
  expect(text).not.toContain("Not created")
})
