import { afterEach, beforeEach, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { keepAnswers, savedAnswers } from "@/model/install-answers"
import { componentPlan } from "@/test/fixtures"

const saved: Record<string, string> = {}

beforeEach(() => {
  Object.assign(globalThis, {
    window: {
      localStorage: {
        getItem: (key: string) => saved[key] ?? null,
        setItem: (key: string, value: string) => void (saved[key] = value),
      },
    },
  })
})

afterEach(() => {
  keepAnswers("logs")
  Reflect.deleteProperty(globalThis, "window")
})

const version = { uid: "1", resourceVersion: "1", digest: "a" } as Schemas.SettingsVersion

const release = (over: Partial<Schemas.ComponentRelease> = {}): Schemas.ComponentRelease => ({
  component: "logs",
  release: "store",
  settingsVersion: null,
  inline: true,
  catalog: {},
  layer: {},
  patches: { retention: [{ path: ["retention"], value: "$value" }] },
  generated: [],
  write: false,
  problems: [],
  ...over,
})

const plan = (over: Partial<Schemas.ComponentPlan> = {}) =>
  componentPlan({
    forms: {
      logs: {
        groups: [],
        inputs: [
          {
            name: "retention",
            description: "",
            required: false,
            schema: { type: "string", default: "14d" },
          },
        ],
      },
    },
    releases: [release()],
    secrets: [{ component: "logs", key: "auth/token", input: "token", state: "missing" }],
    ...over,
  })

const retention = { logs: { releases: { store: { retention: "30d" } } } }

test("the answers of a step that is not written come back", () => {
  keepAnswers("logs", plan(), retention)
  expect(savedAnswers("logs", plan())).toEqual({ values: retention, again: false })
  expect(savedAnswers("other", plan())).toBeUndefined()
})

test("the cluster's settings replace the answers once the step is written", () => {
  keepAnswers("logs", plan(), retention)
  const written = plan({ releases: [release({ settingsVersion: version })] })
  expect(savedAnswers("logs", written)).toBeUndefined()
  expect(savedAnswers("logs", plan({ done: true }))).toBeUndefined()
})

test("a secret and a value outside the form are asked for again and never stored", () => {
  keepAnswers("logs", plan(), {
    logs: {
      secrets: { "auth/token": "s3cret" },
      releases: { store: { retention: "30d", extraArgs: { password: "hunter2" } } },
    },
  })
  expect(savedAnswers("logs", plan())).toEqual({ values: retention, again: true })
  expect(JSON.stringify(saved)).toContain("30d")
  expect(JSON.stringify(saved)).not.toMatch(/s3cret|hunter2|auth\/token/)

  const token = { component: "logs", key: "auth/token", input: "token", state: "kept" } as const
  const written = plan({ releases: [release({ settingsVersion: version })], secrets: [token] })
  expect(savedAnswers("logs", written)).toBeUndefined()
})

test("another tab's answers stay, and are seen without a reload", () => {
  const other = { values: retention, masked: false, other: [] }
  saved["zeabur.components.answers.logs"] = JSON.stringify(other)
  keepAnswers("metrics", plan(), retention)
  keepAnswers("metrics")
  expect(savedAnswers("logs", plan())?.values).toEqual(retention)
})
