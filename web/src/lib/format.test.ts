import { describe, expect, test } from "bun:test"

import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { zhCN } from "@/i18n/zh-CN"
import { zhTW } from "@/i18n/zh-TW"
import {
  formatDate,
  formatDay,
  formatDayTime,
  formatDuration,
  formatGoDuration,
  formatTime,
  updatedWords,
} from "@/lib/format"
import { timeZoneChoice } from "@/lib/stores"

const at = Date.UTC(2026, 9, 21, 12)
const later = (seconds: number) => at + seconds * 1000

describe("updatedWords", () => {
  test("says just now for the first minute, then minutes, hours and days", () => {
    const t = translator(en)
    expect(updatedWords(t, at, later(5))).toBe("Updated just now")
    expect(updatedWords(t, at, later(180))).toBe("Updated 3m ago")
    expect(updatedWords(t, at, later(7_200))).toBe("Updated 2h ago")
    expect(updatedWords(t, at, later(172_800))).toBe("Updated 2d ago")
  })

  test("puts the time first in Chinese", () => {
    expect(updatedWords(translator(zhTW), at, later(0))).toBe("剛剛更新")
    expect(updatedWords(translator(zhTW), at, later(180))).toBe("3 分鐘前更新")
    expect(updatedWords(translator(zhCN), at, later(0))).toBe("刚刚更新")
    expect(updatedWords(translator(zhCN), at, later(180))).toBe("3 分钟前更新")
  })

  test("a clock behind the update still reads as just now", () => {
    expect(updatedWords(translator(en), at, later(-30))).toBe("Updated just now")
  })
})

describe("formatDayTime", () => {
  const now = Date.parse("2026-10-26T09:00:00Z")
  const words = (iso: string, locale: string, zone = "Asia/Taipei") =>
    formatDayTime(iso, locale, now, zone)

  test("counts days in the zone shown, not in UTC", () => {
    expect(words("2026-10-25T18:00:00Z", "zh-TW")).toBe("今天 02:00")
    expect(words("2026-10-25T18:00:00Z", "zh-TW", "UTC")).toBe("昨天 18:00")
    expect(words("2026-10-26T18:00:00Z", "en-US")).toBe("tomorrow 02:00")
    expect(words("2026-10-23T18:00:00Z", "zh-TW")).toBe("前天 02:00")
  })

  test("names the date of an older day, spaced as the Chinese text around it", () => {
    expect(words("2026-10-19T18:00:00Z", "zh-TW")).toBe("10 月 20 日 02:00")
    expect(words("2026-10-19T18:00:00Z", "en-US")).toBe("Oct 20 02:00")
  })
})

describe("formatTime", () => {
  const nearMidnight = "2026-11-22T23:30:00Z"

  test("names the zone, so a time reads beside a schedule in UTC", () => {
    const utc = formatTime(nearMidnight, "en-US", "UTC")
    expect(utc).toContain("Nov 22, 2026")
    expect(utc).toContain("11:30 PM UTC")
    const taipei = formatTime(nearMidnight, "en-US", "Asia/Taipei")
    expect(taipei).toContain("Nov 23, 2026")
    expect(taipei).toContain("7:30 AM GMT+8")
  })

  test("keeps the date and the zone together across midnight in Chinese", () => {
    const taipei = formatTime(nearMidnight, "zh-TW", "Asia/Taipei")
    expect(taipei).toContain("23")
    expect(taipei).toContain("GMT+8")
  })

  test("an unreadable time stays as written", () => {
    expect(formatTime("soon", "en-US")).toBe("soon")
  })

  test("follows the person's choice of UTC, and the browser's zone again after", () => {
    timeZoneChoice.set("utc")
    try {
      expect(formatTime(nearMidnight, "en-US")).toContain("11:30 PM UTC")
      expect(formatDate("2026-11-22T23:30:00Z", "en-US")).toBe("Nov 22, 2026")
    } finally {
      timeZoneChoice.set("browser")
    }
    const local = new Intl.DateTimeFormat("en-US", { timeZoneName: "short" })
      .formatToParts(new Date(nearMidnight))
      .find((part) => part.type === "timeZoneName")?.value
    expect(formatTime(nearMidnight, "en-US")).toContain(local ?? "")
  })
})

describe("formatDay", () => {
  // 02:00 on 22 October in Taipei, still 21 October in UTC.
  const now = Date.UTC(2026, 9, 21, 18)
  const day = (iso: string, zone: string) => formatDay(iso, "en", now, zone)

  test("names yesterday, today and tomorrow in the zone shown", () => {
    expect(day("2026-10-21T19:00:00Z", "Asia/Taipei")).toBe("Today")
    expect(day("2026-10-21T10:00:00Z", "Asia/Taipei")).toBe("Yesterday")
    expect(day("2026-10-21T10:00:00Z", "UTC")).toBe("Today")
    expect(day("2026-10-22T19:00:00Z", "Asia/Taipei")).toBe("Tomorrow")
  })

  test("gives any other day its date, and keeps what is not a time", () => {
    expect(day("2026-10-13T02:00:00Z", "UTC")).toBe("10/13")
    expect(day("soon", "UTC")).toBe("soon")
  })
})

test("a Go duration is written out, and one that doesn't read stays", () => {
  expect(formatGoDuration("36h0m0s", "en")).toBe("1 day 12 hours")
  expect(formatGoDuration("43200m", "zh-TW")).toBe("30 天")
  expect(formatGoDuration("1.5h", "en")).toBe("1.5h")
})

describe("formatDuration", () => {
  const minute = 60_000

  test("names the two largest units and leaves out an empty one", () => {
    expect(formatDuration(4 * minute, "en")).toBe("4 minutes")
    expect(formatDuration(65 * minute, "en")).toBe("1 hour 5 minutes")
    expect(formatDuration(120 * minute, "en")).toBe("2 hours")
    expect(formatDuration((25 * 60 + 7) * minute, "en")).toBe("1 day 1 hour")
  })

  test("anything shorter than a minute is one", () => {
    expect(formatDuration(5_000, "en")).toBe("1 minute")
  })

  test("Chinese has a space after a number", () => {
    expect(formatDuration(65 * minute, "zh-TW")).toBe("1 小時 5 分鐘")
    expect(formatDuration(4 * minute, "zh-CN")).toBe("4 分钟")
  })
})
