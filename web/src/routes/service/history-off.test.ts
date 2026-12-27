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
  expect(html.match(/An administrator turned off project history[.]/g)).toHaveLength(1)
  expect(html).toContain("current replica log")
  expect(html).not.toContain('role="alert"')
})
