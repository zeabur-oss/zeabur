import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { reasonOf, standingOf } from "@/model/crowdsec"

const state = (over: Partial<Schemas.CrowdSec> = {}): Schemas.CrowdSec => ({
  reading: { state: "works", lines: 10, nodes: 1, answered: 1 },
  blocking: { state: "works" },
  decisions: { blocked: [], more: false, attacks: [] },
  ...over,
})

describe("the standing", () => {
  test("names the first step that stopped", () => {
    const reading = { state: "stopped", lines: 0, nodes: 1, answered: 1 } as const
    const blocking = { state: "stopped" } as const
    expect(standingOf(state())).toBe("works")
    expect(standingOf(state({ blocking }))).toBe("notBlocking")
    expect(standingOf(state({ reading, blocking }))).toBe("notReading")
    expect(standingOf({ reading, blocking })).toBe("noDecisions")
  })

  test("unparsed logs come before a blocking problem", () => {
    const reading = { state: "notUnderstood", lines: 145, nodes: 1, answered: 1 } as const
    const blocking = { state: "stopped" } as const
    expect(standingOf(state({ reading }))).toBe("notUnderstood")
    expect(standingOf(state({ reading, blocking }))).toBe("notUnderstood")
    expect(standingOf({ reading, blocking })).toBe("noDecisions")
  })

  test("a stopped step comes before one that is off or could not be read", () => {
    const unread = { state: "unknown", lines: 0, nodes: 1, answered: 1 } as const
    expect(standingOf(state({ reading: unread, blocking: { state: "off" } }))).toBe("recording")
    expect(standingOf(state({ reading: unread }))).toBe("unread")
  })
})

test("the scenarios of CrowdSec's Traefik and HTTP collections have words", () => {
  expect(reasonOf("crowdsecurity/http-probing")).toBe("probing")
  expect(reasonOf("crowdsecurity/http-crawl-non_statics")).toBe("probing")
  expect(reasonOf("crowdsecurity/http-sensitive-files")).toBe("probing")
  expect(reasonOf("crowdsecurity/http-bf-wordpress_bf")).toBe("passwords")
  expect(reasonOf("crowdsecurity/http-generic-bf")).toBe("passwords")
  expect(reasonOf("crowdsecurity/http-path-traversal-probing")).toBe("attack")
  expect(reasonOf("crowdsecurity/http-cve-2021-41773")).toBe("exploit")
  expect(reasonOf("crowdsecurity/http-bad-user-agent")).toBe("tool")
  expect(reasonOf("me/my-rule")).toBeUndefined()
})
