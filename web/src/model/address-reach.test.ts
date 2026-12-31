import { expect, test } from "bun:test"

import { verdictOf } from "@/model/address-reach"
import type { BrowserCheck } from "@/model/browser-check"
import { diagnosis } from "@/test/fixtures"

const none = () => undefined
const browser = (state: "reachable" | "unreachable") => (): BrowserCheck => ({ state, at: 0 })

test("a domain only a browser can settle is a problem unless this browser reaches it", () => {
  const domain = diagnosis({ kind: "domain", browserCheck: "shop.example.com" })
  expect(verdictOf(domain, browser("reachable"))).toBe("works")
  expect(verdictOf(domain, browser("unreachable"))).toBe("problem")
  expect(verdictOf(diagnosis(), browser("reachable"))).toBe("problem")

  expect(verdictOf(domain, none)).toBe("checking")
  const again = (): BrowserCheck => ({ state: "checking", last: "unreachable" })
  expect(verdictOf(domain, again)).toBe("problem")
})
