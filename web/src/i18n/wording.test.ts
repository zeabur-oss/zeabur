import { describe, expect, test } from "bun:test"

import { en } from "@/i18n/en"
import { zhCN } from "@/i18n/zh-CN"
import { zhTW } from "@/i18n/zh-TW"
import { present } from "@/test/present"

type Say = (...args: unknown[]) => string
const say = (messages: object, key: string, ...args: unknown[]) =>
  present((messages as Record<string, Say>)[key], key)(...args)

describe("weekday and wait wording", () => {
  test("weekdays", () => {
    expect([
      say(zhTW, "cron.week", [1, 3], ["09:00"]),
      say(zhTW, "cron.weekRange", 1, 5, ["09:00"]),
      say(zhTW, "imageUpdates.window.weekly", 0, "03:00"),
      say(zhTW, "backupTime.weekly", 6, "02:00"),
      say(zhTW, "backupTime.utc", 2, "02:00"),
    ]).toEqual([
      "每週一和週三 09:00",
      "每週一至週五 09:00",
      "每週日 03:00（UTC）",
      "每週六 02:00",
      "UTC 週二 02:00",
    ])
    expect([
      say(zhCN, "cron.week", [1, 3], ["09:00"]),
      say(zhCN, "cron.weekRange", 1, 5, ["09:00"]),
      say(zhCN, "imageUpdates.window.weekly", 0, "03:00"),
      say(zhCN, "backupTime.weekly", 6, "02:00"),
      say(zhCN, "backupTime.utc", 2, "02:00"),
    ]).toEqual([
      "每周一和周三 09:00",
      "每周一至周五 09:00",
      "每周日 03:00（UTC）",
      "每周六 02:00",
      "UTC 周二 02:00",
    ])
    expect([
      say(en, "cron.week", [1, 3], ["09:00"]),
      say(en, "cron.weekRange", 1, 5, ["09:00"]),
      say(en, "imageUpdates.window.weekly", 0, "03:00"),
      say(en, "backupTime.weekly", 6, "02:00"),
      say(en, "backupTime.utc", 2, "02:00"),
    ]).toEqual([
      "Every Monday and Wednesday at 09:00",
      "Monday to Friday at 09:00",
      "Sundays at 03:00 UTC",
      "Every Saturday at 02:00",
      "Tue 02:00 UTC",
    ])
  })

  test("waits keep a space between the number and the unit", () => {
    const waits = (messages: object) =>
      [30, 90, 3600, 7200].map((s) => say(messages, "problem.retryAfter", s))
    expect(waits(zhTW)).toEqual([
      "叢集要求等待 30 秒。",
      "叢集要求等待 2 分鐘。",
      "叢集要求等待 1 小時。",
      "叢集要求等待 2 小時。",
    ])
    expect(waits(zhCN)).toEqual([
      "集群要求等待 30 秒。",
      "集群要求等待 2 分钟。",
      "集群要求等待 1 小时。",
      "集群要求等待 2 小时。",
    ])
  })

  test("a Latin word is spaced from the Han text beside it", () => {
    expect([
      say(zhTW, "refused.see", "Secrets"),
      say(zhTW, "refused.see", "密鑰"),
      say(zhTW, "refused.rightsFor", "Secrets"),
      say(zhTW, "refused.rightsFor", "密鑰"),
      say(zhCN, "refused.see", "Secrets"),
      say(zhCN, "refused.rightsFor", "密钥"),
    ]).toEqual([
      "檢視 Secrets",
      "檢視密鑰",
      "Secrets 需要更多權限。",
      "密鑰需要更多權限。",
      "查看 Secrets",
      "密钥需要更多权限。",
    ])
  })

  test("a container is named by its service", () => {
    const key = "sentence.timeline.termination.oomKilled"
    expect([
      say(zhTW, key, { service: "api", container: "api" }),
      say(zhTW, key, { service: "api", container: "proxy" }),
      say(zhCN, key, { service: "api", container: "proxy" }),
    ]).toEqual([
      "api 記憶體用盡，已被系統終止。",
      "api 的 proxy 記憶體用盡，已被系統終止。",
      "api 的 proxy 内存耗尽，已被系统终止。",
    ])
  })
})

describe("locale table", () => {
  test("docs sit under each language's prefix", async () => {
    const { docsUrl } = await import("@/lib/docs")
    expect([docsUrl("en", "a"), docsUrl("zh-TW", "a"), docsUrl("zh-CN", "a")]).toEqual([
      "https://oss.zeabur.com/docs/zeabur/a/",
      "https://oss.zeabur.com/zh-TW/docs/zeabur/a/",
      "https://oss.zeabur.com/zh-CN/docs/zeabur/a/",
    ])
  })
})

test("moving a variable explains what earlier versions keep", () => {
  expect(en["vars.moveLead"]).toMatch(/earlier versions.*new password/i)
  expect(zhTW["vars.moveLead"]).toMatch(/舊版.*新密碼/)
  expect(zhCN["vars.moveLead"]).toMatch(/旧版.*新密码/)
})
