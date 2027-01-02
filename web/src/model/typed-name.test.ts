import { test, expect } from "bun:test"

import { en } from "@/i18n/en"
import { zhCN } from "@/i18n/zh-CN"
import { zhTW } from "@/i18n/zh-TW"
import { aroundName } from "@/model/typed-name"

test("each language's prompt has one place for the name, whatever the name is", () => {
  for (const messages of [en, zhTW, zhCN]) {
    for (const name of ["web", "to", "e", "輸入"]) {
      const [before, after] = aroundName(messages["plan.typeName"])
      expect(`${before}${name}${after}`).toBe(messages["plan.typeName"](name))
    }
  }
})
