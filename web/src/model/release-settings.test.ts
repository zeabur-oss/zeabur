import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { changesOf } from "@/model/release-settings"

const before = (...differences: [string, string | null, string | null, string?][]) =>
  changesOf({
    differences: differences.map(([key, from, to, name]) => ({
      setting: { key: `release.setting.${key}`, params: name ? { name } : {} },
      this: from,
      current: to,
    })),
  } as Schemas.WorkloadRelease)

describe("what the last deployment changed", () => {
  test("an image with another tag has both tags", () => {
    expect(before(["image", "ghcr.io/acme/web:1.4.1", "ghcr.io/acme/web:1.4.2"]).image).toEqual({
      name: "web",
      from: "1.4.1",
      to: "1.4.2",
      same: false,
    })
  })

  test("an image whose tag stayed is another content of it", () => {
    const [a, b] = ["a".repeat(64), "b".repeat(64)]
    expect(
      before(["image", `acme/web:latest@sha256:${a}`, `acme/web:latest@sha256:${b}`]).image,
    ).toEqual({ name: "web", to: "latest", same: true })
  })

  test("another image has both whole references", () => {
    expect(before(["image", "nginx:1", "acme/web:2"]).image).toEqual({
      name: "",
      from: "nginx:1",
      to: "acme/web:2",
      same: false,
    })
  })

  test("a variable has its old and new value", () => {
    expect(before(["variable", "60", "300", "CACHE_TTL"]).changed).toEqual([
      { name: "CACHE_TTL", from: "60", to: "300" },
    ])
  })

  test("a variable that a Secret holds, before or after, has its name only", () => {
    const { changed } = before(
      ["variable", "hunter2", "Secret shop-secrets/db", "DB_PASSWORD"],
      ["variable", "Secret shop-secrets/a", "Secret shop-secrets/b", "TOKEN"],
    )
    expect(changed).toEqual([{ name: "DB_PASSWORD" }, { name: "TOKEN" }])
  })

  test("an added and a removed variable have no value", () => {
    const { added, removed } = before(
      ["variable", null, "secret-looking", "NEW_KEY"],
      ["variable", "secret-looking", null, "PAYMENT_KEY"],
    )
    expect([added, removed]).toEqual([[{ name: "NEW_KEY" }], [{ name: "PAYMENT_KEY" }]])
  })

  test("another setting is named", () => {
    expect(before(["memoryLimit", "256Mi", "512Mi"]).others.map(({ key }) => key)).toEqual([
      "release.setting.memoryLimit",
    ])
  })
})
