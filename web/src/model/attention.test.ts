import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { groupProblems, sharedCause } from "@/model/attention"
import type { Service } from "@/model/service"
import { diagnosis, service as serviceOf } from "@/test/fixtures"

/** An image pull diagnosis, grouped by its image as the server groups it. */
const pull = (container: string, image: string): Schemas.Diagnosis =>
  diagnosis({
    kind: "imagePull",
    container,
    cause: { key: "diagnosis.imagePull.cause.notFound", params: { container, image } },
    why: { key: "diagnosis.imagePull.why" },
    fix: { key: "diagnosis.imagePull.fix.notFound" },
    group: {
      key: `ImagePull/diagnosis.imagePull.cause.notFound/image=${image}`,
      sharedCause: true,
    },
  })

const service = (name: string, health: Schemas.Health, diagnoses: Schemas.Diagnosis[] = []) =>
  serviceOf({
    id: `projects/shop/services/deployment/${name}`,
    kind: "Deployment",
    name,
    status: { health, word: health === "ok" ? "ready" : "failed" },
    diagnoses,
  })

const names = (services: Service[]) =>
  groupProblems(services).map((g) => g.services.map((s) => s.name))

describe("Needs attention", () => {
  test("is empty when nothing needs attention", () => {
    expect(groupProblems([])).toStrictEqual([])
    expect(groupProblems([service("api", "ok")])).toStrictEqual([])
  })

  test("holds one service in trouble as a group of one", () => {
    expect(
      names([service("api", "fail", [pull("api", "a:1")]), service("web", "ok")]),
    ).toStrictEqual([["api"]])
  })

  test("says a cause once for every service in the server's group, whatever their names", () => {
    const services = [
      service("b", "fail", [pull("b", "a:1")]),
      service("a", "fail", [pull("a", "a:1")]),
      service("c", "fail", [pull("c", "other:2")]),
    ]
    expect(names(services)).toStrictEqual([["a", "b"], ["c"]])
  })

  test("puts failing groups before degraded ones, then the largest first", () => {
    const services = [
      service("w1", "warn"),
      service("w2", "warn"),
      service("w3", "warn"),
      service("f", "fail", [pull("f", "x:1")]),
      ...Array.from({ length: 40 }, (_, i) => service(`s${i}`, "fail", [pull(`s${i}`, "y:1")])),
    ]
    const groups = groupProblems(services)
    expect(groups.map((g) => g.services.length)).toStrictEqual([40, 1, 3])
  })
})

describe("a shared cause", () => {
  test("names no one service", () => {
    expect(sharedCause(pull("api", "a:1"), "Each one")).toStrictEqual({
      key: "diagnosis.imagePull.cause.notFound",
      params: { container: "Each one", image: "a:1" },
    })
  })

  test("is left out when the server says the sentence names the service another way", () => {
    const named = { ...pull("api", "a:1"), group: { key: "ImagePull/x/" } }
    expect(sharedCause(named, "Each one")).toBeUndefined()
  })
})
