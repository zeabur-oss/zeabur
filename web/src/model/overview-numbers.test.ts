import { expect, test } from "bun:test"

import {
  asksSite,
  isErrorPage,
  numbersOf,
  settled,
  type NumberFacts,
} from "@/model/overview-numbers"

const worker: NumberFacts = {
  of: "service",
  domain: false,
  requests: "none",
  check: "none",
  site: "none",
  queue: "none",
  disk: "none",
  usage: "known",
}
const site: NumberFacts = { ...worker, domain: true, requests: "counted" }

test("a public service shows its requests, whatever else it has", () => {
  const requests = ["requests", "errorRate", "responseTime"] as const
  expect(numbersOf(site)).toEqual([...requests])
  expect(numbersOf({ ...site, queue: "measured", disk: "known" })).toEqual([...requests])
  // Memory and CPU are not among them, so they are not waited for.
  expect(numbersOf({ ...site, usage: "loading" })).toEqual([...requests])
})

test("requests that could not be read are not taken for none", () => {
  const unread: NumberFacts = { ...site, requests: "unread" }
  expect(numbersOf(unread)).toEqual(["requests", "errorRate", "responseTime"])
  expect(asksSite(unread)).toBe(false)
})

test("without request data, the response time is from the check, then from the site", () => {
  const none: NumberFacts = { ...site, requests: "none" }
  expect(numbersOf({ ...none, check: "measured" })).toEqual(["responseTime", "memory", "cpu"])
  expect(numbersOf({ ...none, site: "answered" })).toEqual(["responseTime", "memory", "cpu"])
})

test("a site that can't be measured shows its ready replicas", () => {
  expect(numbersOf({ ...site, requests: "none" })).toEqual(["ready", "memory", "cpu"])
})

test("the site is asked only when neither requests nor a check tell", () => {
  const none: NumberFacts = { ...site, requests: "none" }
  expect(asksSite(none)).toBe(true)
  expect(asksSite({ ...none, check: "measured" })).toBe(false)
  expect(asksSite({ ...none, check: "loading" })).toBe(false)
  expect(asksSite({ ...none, requests: "loading" })).toBe(false)
  expect(asksSite(site)).toBe(false)
  expect(asksSite(worker)).toBe(false)
})

test("a queue shows its waiting work", () => {
  expect(numbersOf({ ...worker, queue: "measured" })).toEqual(["waiting", "ready", "memory"])
})

test("at 0 replicas a queue keeps its numbers", () => {
  expect(numbersOf({ ...worker, queue: "stopped" })).toEqual(["waiting", "ready", "memory"])
})

test("a queue whose length is not known shows ready replicas, memory and CPU", () => {
  expect(numbersOf({ ...worker, queue: "unmeasured" })).toEqual(["ready", "memory", "cpu"])
})

test("a schedule shows its runs", () => {
  expect(numbersOf({ ...worker, of: "schedule", usage: "none" })).toEqual([
    "lastRun",
    "duration",
    "nextRun",
  ])
})

test("a database and a service with a disk show their storage", () => {
  expect(numbersOf({ ...worker, disk: "known" })).toEqual(["storage", "memory", "cpu"])
  expect(numbersOf({ ...worker, of: "store", disk: "known" })).toEqual(["storage", "memory", "cpu"])
})

test("any other service shows its restarts", () => {
  expect(numbersOf(worker)).toEqual(["restarts", "memory", "cpu"])
})

test("without metrics-server, memory and CPU are left out", () => {
  const bare: NumberFacts = { ...worker, usage: "none" }
  expect(numbersOf(bare)).toEqual(["restarts", "ready"])
  expect(numbersOf({ ...bare, queue: "measured" })).toEqual(["waiting", "ready"])
  expect(numbersOf({ ...bare, queue: "unmeasured" })).toEqual(["ready", "restarts"])
  expect(numbersOf({ ...bare, disk: "known" })).toEqual(["storage", "ready"])
  expect(numbersOf({ ...bare, of: "store", disk: "known" })).toEqual(["storage"])
  expect(numbersOf({ ...bare, domain: true, site: "answered" })).toEqual([
    "responseTime",
    "restarts",
  ])
})

test("nothing is shown before it is known which numbers there are", () => {
  for (const facts of [
    { ...site, requests: "loading" },
    { ...site, requests: "none", check: "loading" },
    { ...site, requests: "none", usage: "loading" },
    { ...worker, queue: "loading" },
    { ...worker, disk: "loading" },
    { ...worker, usage: "loading" },
  ] satisfies NumberFacts[])
    expect(numbersOf(facts)).toBeUndefined()
})

test("a slow site holds only its own place", () => {
  const asking: NumberFacts = { ...site, requests: "none", site: "loading" }
  const shown = numbersOf(asking)
  expect(shown).toEqual([undefined, "memory", "cpu"])
  expect(settled(shown, numbersOf({ ...asking, site: "answered" }))).toEqual([
    "responseTime",
    "memory",
    "cpu",
  ])
})

test("a number keeps its place when the facts change", () => {
  const shown = numbersOf(worker)
  expect(settled(shown, numbersOf({ ...worker, usage: "none" }))).toEqual(shown)
  expect(settled(shown, undefined)).toEqual(shown)
  expect(settled(undefined, shown)).toEqual(shown)
})

test("only a 5xx is an error page", () => {
  expect([200, 301, 401, 403, 404].some(isErrorPage)).toBe(false)
  expect([500, 502, 503].every(isErrorPage)).toBe(true)
})
