import { describe, expect, test } from "bun:test"

import { changedSince } from "@/components/plan/replan"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { plannedObject } from "@/test/fixtures"

const object = (kind: string, name: string, type: "patch" | "delete" = "delete") =>
  plannedObject({
    target: { apiVersion: "v1", kind, plural: `${kind.toLowerCase()}s`, name },
    write: type === "patch" ? { type, uid: "uid", operations: [] } : { type, resourceVersion: "1" },
  })

describe("an apply refused because the project moved on", () => {
  test("names what the new plan adds and drops", () => {
    // A worker that shared web-env was deleted: the Secret now goes with web.
    const reviewed = {
      objects: [object("Deployment", "web"), object("Service", "web"), object("ConfigMap", "old")],
    }
    const now = {
      objects: [object("Deployment", "web"), object("Service", "web"), object("Secret", "web-env")],
    }
    expect(changedSince(translator(en), reviewed, now)).toEqual({
      added: ["Secret web-env"],
      dropped: ["Config file old"],
      replaced: [],
    })
  })

  test("names a replacement even when the YAML is identical", () => {
    const web = { ...object("Deployment", "web", "patch"), beforeYaml: "kind: Deployment" }
    const reviewed = { objects: [{ ...web, uid: "first" }, object("Service", "web")] }
    const now = { objects: [{ ...web, uid: "second" }, object("Service", "web")] }
    expect(changedSince(translator(en), reviewed, now)).toEqual({
      added: [],
      dropped: [],
      replaced: ["Deployment web"],
    })
  })

  test("names nothing when only a version moved", () => {
    const reviewed = { objects: [object("Deployment", "web", "patch")] }
    expect(changedSince(translator(en), reviewed, reviewed)).toEqual({
      added: [],
      dropped: [],
      replaced: [],
    })
  })
})
