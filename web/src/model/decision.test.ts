import { expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { backupText } from "@/components/plan/deletion-rows"
import { asksMore, cutsOff } from "@/model/decision"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { zhCN } from "@/i18n/zh-CN"
import { zhTW } from "@/i18n/zh-TW"

const decision = (...reasons: Schemas.AskReason[]) => ({
  reasons: reasons.map((reason) => ({ reason })),
})

test("a form is asked again only about what it does not say itself", () => {
  expect(asksMore(decision())).toBe(false)
  expect(asksMore(decision("makesPublic"))).toBe(true)
  expect(asksMore(decision("makesPublic"), ["makesPublic"])).toBe(false)
  expect(asksMore(decision("makesPublic", "interrupts"), ["makesPublic"])).toBe(true)
})

test("the button is red only where something goes or stops", () => {
  expect(cutsOff(decision("yamlEdit", "deletes"))).toBe(true)
  expect(cutsOff(decision("yamlEdit", "makesPublic", "warning"))).toBe(false)
})

test("a backup that did not read is never said to be missing", () => {
  for (const messages of [en, zhTW, zhCN]) {
    const t = translator(messages)
    const say = (type: "none" | "unread") => backupText(t, "en", { type })
    expect(say("unread")).not.toStartWith(say("none"))
  }
})
