import { afterEach, expect, test } from "bun:test"

import { bucketsUnread } from "@/routes/object-storage/buckets"
import { bucketSource } from "@/routes/object-storage/bucket-source"

const browser = globalThis.XMLHttpRequest
afterEach(() => {
  globalThis.XMLHttpRequest = browser
})

/** Answers every request, and keeps the address of each. */
function answered(): URL[] {
  const asked: URL[] = []
  class Answered {
    upload = {}
    status = 204
    responseText = ""
    onload?: () => void
    open(_method: string, url: string) {
      asked.push(new URL(url, "http://zeabur.test"))
    }
    setRequestHeader() {}
    send() {
      this.onload?.()
    }
  }
  Object.assign(globalThis, { XMLHttpRequest: Answered })
  return asked
}

test("an upload to a bucket replaces an object only when the person says so", async () => {
  const asked = answered()
  const source = bucketSource({ project: "lab", store: "files", bucket: "uploads" }, undefined)
  const file = new File(["text"], "a.txt")
  await source.write("/docs/a.txt", file, { replace: false })
  await source.write("/docs/a.txt", file, { replace: true })
  expect(asked.map((url) => Object.fromEntries(url.searchParams))).toEqual([
    { key: "docs/a.txt" },
    { key: "docs/a.txt", replace: "true" },
  ])
})

test("a broken access key does not make the bucket list unreadable", () => {
  const invalid = (kind: string) => ({
    code: 422,
    reason: "Invalid",
    message: "Bad object",
    details: { kind },
  })
  expect(bucketsUnread([invalid("S3Credentials")])).toBe(false)
  expect(bucketsUnread([invalid("Bucket")])).toBe(true)
  expect(bucketsUnread([invalid("Seaweed")])).toBe(true)
})
