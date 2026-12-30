import { expect, test } from "bun:test"

import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { problemWords } from "@/routes/objects/words"

test("a missing Ingress backend blocks traffic, a required secret blocks startup", () => {
  const missing = { type: "missingObject", line: 1, from: 0, to: 3, name: "api" } as const
  const hint = (kind: "Service" | "Secret", nearest?: string) =>
    problemWords(translator(en), { ...missing, kind, nearest }).hint
  expect(hint("Service")).toContain("traffic")
  expect(hint("Secret")).toContain("can't start")
  expect(hint("Service", "apis")).toContain("apis")
})
