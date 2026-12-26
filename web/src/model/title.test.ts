import { describe, expect, test } from "bun:test"

import { en } from "@/i18n/en"
import { titleParts } from "@/model/title"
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

test("the tab names the selected data view, the destination of redirects and missing pages", () => {
  const t = translate(en)
  const data = { route: "/projects/$project/data", project: "shop" } as const
  expect(titleParts(data, t)).toEqual(["Disks", "Data", "shop"])
  expect(titleParts({ ...data, dataTab: "backups" }, t)).toEqual(["Backups", "Data", "shop"])
  expect(titleParts({ route: "/cluster/disks" }, t)).toEqual(["Disks", "Cluster"])
  expect(titleParts({ route: "/projects/$project/changes", project: "shop" }, t)).toEqual([
    "Changes",
    "shop",
  ])
  expect(titleParts({ route: "/projects/$project/suggestions", project: "shop" }, t)).toEqual([
    "Suggestions",
    "shop",
  ])
  expect(titleParts({ route: "/account" }, t)).toEqual(["Settings"])
  expect(titleParts({ route: "__root__" }, t)).toEqual(["This page doesn't exist"])
})
