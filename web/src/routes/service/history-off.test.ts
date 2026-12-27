import { expect, test } from "bun:test"
import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import { prepareI18n } from "@/i18n"
import { HistoryOff } from "@/routes/service/history-off"

test("disabled history shows one notice and keeps the replica log", async () => {
  await prepareI18n("en")
  const html = renderToStaticMarkup(
    createElement(HistoryOff, null, createElement("pre", null, "current replica log")),
  )
  expect(html).toContain("An administrator turned off project history.")
  expect(html).toContain("current usage")
  expect(html).toContain("current replica log")
  expect(html).not.toContain('role="alert"')
})
