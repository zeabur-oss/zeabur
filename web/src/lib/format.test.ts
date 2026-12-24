import { describe, expect, test } from "bun:test"

import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { zhCN } from "@/i18n/zh-CN"
import { zhTW } from "@/i18n/zh-TW"
import { formatDate, formatDay, formatDayTime, formatTime, updatedWords } from "@/lib/format"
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

  test("reads well with the time after it", () => {
    expect(formatDayTime("2026-10-21T19:00:00Z", "zh-TW", now, "Asia/Taipei")).toBe("今天 凌晨3:00")
  })
})
