import { describe, expect, test } from "bun:test"

import { en } from "@/i18n/en"
import { titleParts } from "@/lib/title"
import { zhTW } from "@/i18n/zh-TW"
import type { Translate } from "@/i18n"

const translate = (messages: object): Translate =>
  ((key: string, ...args: unknown[]) => {
    const text = (messages as Record<string, unknown>)[key]
    return typeof text === "function" ? text(...args) : text
  }) as Translate

describe("the page title", () => {
  test("names the page, then where it is", () => {
    const t = translate(en)
    expect(titleParts({ route: "/settings" }, t)).toEqual(["Settings"])
    expect(titleParts({ route: "/projects/$project", project: "shop" }, t)).toEqual(["shop"])
    expect(
      titleParts({ route: "/projects/$project/settings", project: "shop", entry: "settings" }, t),
    ).toEqual(["Settings", "shop"])
    expect(
      titleParts(
        {
          route: "/projects/$project/services/$kind/$name",
          project: "shop",
          service: "Deployment/web",
        },
        t,
      ),
    ).toEqual(["web", "shop"])
    expect(titleParts({ route: "/cluster/backups" }, t)).toEqual(["Backups", "Cluster"])
  })

  test("follows the language", () => {
    expect(titleParts({ route: "/cluster/backups" }, translate(zhTW))).toEqual(["備份", "叢集"])
  })
})
