import { describe, expect, test } from "bun:test"

import { firstPlace, podRuns, terminalPlaces } from "@/model/terminal-places"
import { database, pod, project, service } from "@/test/fixtures"

const crashing = pod({ name: "down", ready: false, health: "fail" })
const places = terminalPlaces(
  project({
    services: [
      service({ name: "worker", pods: [crashing] }),
      service({ name: "web", pods: [pod({ name: "up" })] }),
      service({ name: "report", kind: "CronJob" }),
    ],
  }),
  [database({ name: "orders" })],
)

describe("what a terminal can open in", () => {
  test("is the services and databases by name, without the scheduled jobs", () => {
    expect(places.map((place) => place.title)).toStrictEqual(["orders", "web", "worker"])
  })

  test("is the databases alone when the project cannot be read", () => {
    const readable = terminalPlaces(undefined, [database({ name: "orders" })])
    expect(readable.map((place) => place.title)).toStrictEqual(["orders"])
  })
})

describe("the place chosen first", () => {
  test("is the one on screen, whether or not it runs", () => {
    expect(firstPlace(places, { service: "Deployment/worker" })?.title).toBe("worker")
    expect(firstPlace(places, { database: "postgresql/orders" })?.title).toBe("orders")
  })

  test("is one with a running replica when none is on screen", () => {
    expect(firstPlace(places, {})?.title).toBe("web")
  })
})

test("a terminal can open once a container runs, ready or not", () => {
  const container = { name: "app", image: "app", init: false, ready: false, restarts: 0 }
  const unready = pod({ ready: false, containerStatuses: [container] })
  expect(podRuns(unready)).toBe(true)
  expect(
    podRuns({ ...unready, containerStatuses: [{ ...container, waiting: { reason: "Crash" } }] }),
  ).toBe(false)
  expect(podRuns(pod({ ready: false, phase: "Succeeded" }))).toBe(false)
})
