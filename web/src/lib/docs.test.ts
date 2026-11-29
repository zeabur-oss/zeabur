import { describe, expect, test } from "bun:test"

import { docsUrl, templateUrl } from "@/lib/docs"

describe("templateUrl", () => {
  test("opens the template's page in the reader's language", () => {
    expect(templateUrl("en", "ghost")).toBe("https://oss.zeabur.com/catalog/templates/ghost/")
    expect(templateUrl("zh-TW", "ghost")).toBe(
      "https://oss.zeabur.com/zh-TW/catalog/templates/ghost/",
    )
  })
})

describe("docsUrl", () => {
  test("keeps the anchor after the page", () => {
    expect(docsUrl("zh-CN", "upgrade/steps", "helm")).toBe(
      "https://oss.zeabur.com/zh-CN/docs/zeabur/upgrade/steps/#helm",
    )
  })
})
