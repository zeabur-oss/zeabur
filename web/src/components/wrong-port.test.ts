import { expect, test } from "bun:test"

import { portAsk } from "@/components/wrong-port"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { service } from "@/test/fixtures"

test("using the image's port plans one change that moves the service to it", () => {
  const checkout = service({ kind: "Deployment", name: "checkout" })
  const ask = portAsk(translator(en), checkout, { container: "checkout", from: 8080, to: 3000 })
  expect(ask.title).toBe("Use port 3000 for checkout")
  expect(ask.changes).toStrictEqual([
    {
      op: "port",
      workload: { kind: "Deployment", name: "checkout" },
      container: "checkout",
      from: 8080,
      to: 3000,
    },
  ])
})
