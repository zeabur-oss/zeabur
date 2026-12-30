import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { attackReason, standingOf } from "@/model/crowdsec"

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

  test("it does not work before Traefik asked for the first time, or while a check failed", () => {
    expect(standingOf(state({ blocking: { state: "waiting" } }))).toBe("notAsked")
    expect(standingOf(state({ blocking: { state: "unknown" } }))).toBe("unread")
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
  expect(attackReason("crowdsecurity/http-probing")).toBe("probing")
  expect(attackReason("crowdsecurity/http-crawl-non_statics")).toBe("probing")
  expect(attackReason("crowdsecurity/http-sensitive-files")).toBe("probing")
  expect(attackReason("crowdsecurity/http-bf-wordpress_bf")).toBe("passwords")
  expect(attackReason("crowdsecurity/http-generic-bf")).toBe("passwords")
  expect(attackReason("crowdsecurity/http-path-traversal-probing")).toBe("attack")
  expect(attackReason("crowdsecurity/http-cve-2021-41773")).toBe("exploit")
  expect(attackReason("crowdsecurity/http-bad-user-agent")).toBe("tool")
  expect(attackReason("me/my-rule")).toBeUndefined()
})
