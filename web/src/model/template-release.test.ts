import { expect, test } from "bun:test"
import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"
import { ReleaseSettings } from "@/components/add/template-history"
import { releaseChanges, restorePlan } from "./template-release"
import type { Translate } from "@/i18n"
const target = { template: "wordpress", revision: "r1" }
test("recording is explicit and keeps the requested patches", () => {
  const install = { op: "template" as const, ...target }
  const edits = { deployment: "[]" }
  expect(releaseChanges([install], edits, true)).toEqual([
    { ...install, edits, recordRelease: true },
  ])
  expect(releaseChanges([install], edits, false)).toEqual([{ ...install, edits }])
})
test("legacy upgrades do not request access to release Secrets", () => {
  const upgrade = { op: "upgradeTemplate" as const, ...target }
  expect(releaseChanges([upgrade], {}, true)).toEqual([upgrade])
  expect(releaseChanges([upgrade], {}, true, 2)).toEqual([{ ...upgrade, releaseRevision: 2 }])
})
test("restore identifies the selected copy and pins the active revision", () => {
  const inputs = { name: "blog" }
  const installed = {
    ...target,
    instance: "blog",
    inputs,
    releaseRevision: 3,
    domain: "example.com",
  }
  const plan = restorePlan(((key: string) => key) as Translate, installed, "r2", 1)
  expect(plan.changes).toEqual([
    {
      op: "upgradeTemplate",
      template: "wordpress",
      revision: "r2",
      domain: "example.com",
      inputs,
      releaseRevision: 3,
      restoreRevision: 1,
    },
  ])
})

test("an upgrade shows both versions only while they differ", () => {
  const settings = (workloadRevision: number) =>
    renderToStaticMarkup(
      createElement(ReleaseSettings, {
        installed: {
          ...target,
          instance: "blog",
          inputs: {},
          workloadRevision,
          releaseRevision: 2,
        },
        restore: 0,
        onRestore: () => {},
      }),
    )
  expect(settings(1)).toContain("v1 is running, but the last recorded deployment is v2.")
  expect(settings(2)).toContain("Current deployment: v2")
  expect(settings(2)).not.toContain("last recorded deployment")
})
