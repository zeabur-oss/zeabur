import { describe, expect, test } from "bun:test"

import {
  addressProblem,
  aiForm,
  aiOutcome,
  aiRequest,
  keyNeed,
  refusedKeys,
  withProvider,
  type AiSettings,
} from "@/model/ai-builder"

const project = (name: string, state: AiSettings["projects"][number]["state"]) => ({
  origin: { apiVersion: "v1", kind: "Namespace", name },
  project: name,
  state,
})

const settings = (over: Partial<AiSettings> = {}): AiSettings => ({
  installed: true,
  exists: true,
  canChange: true,
  canRemove: true,
  keysLeft: [],
  signIn: "apiKey",
  agent: {
    health: "ok",
    provider: "anthropic",
    model: "claude-sonnet-5-6",
    credential: {
      type: "secret",
      name: "zeabur-ai-builder-0123456789abcdef0123456789abcdef",
      key: "api-key",
    },
  } as AiSettings["agent"],
  projects: [project("blog", "on"), project("shop", "off")],
  ...over,
})

const fresh = settings({ agent: null, exists: false, projects: [project("blog", "notSetUp")] })
const federated = settings()
if (federated.agent) federated.agent.credential = { type: "serviceAccount", name: "model-api" }

describe("when the key is needed", () => {
  test("another model or one project less needs none", () => {
    const now = settings()
    const form = { ...aiForm(now), model: "claude-opus-5-6", projects: [] }
    expect(keyNeed(now, form)).toBeUndefined()
    expect(aiRequest(now, form)).toEqual({
      op: "set",
      provider: "anthropic",
      model: "claude-opus-5-6",
      projects: [],
    })
  })

  test("a first key, another provider or address, and one more project need it", () => {
    const now = settings()
    expect(keyNeed(fresh, aiForm(fresh, "blog"))).toBe("first")
    expect(keyNeed(now, { ...aiForm(now), provider: "openai" })).toBe("other")
    expect(keyNeed(now, { ...aiForm(now), address: "https://gateway.example.com" })).toBe("other")
    expect(keyNeed(now, aiForm(now, "shop"))).toBe("added")
    expect(aiRequest(now, aiForm(now, "shop"))).toBeUndefined()
  })
})

test("another provider starts without the model and the address of the last one", () => {
  const now = settings({ baseUrl: "https://gateway.example.com" })
  const other = withProvider(now, aiForm(now), "openai")
  expect(other).toMatchObject({ provider: "openai", model: "", address: "" })
  expect(withProvider(now, other, "anthropic")).toEqual(aiForm(now))
})

describe("a sign-in set in YAML", () => {
  test("stays with its projects when only the model changes", () => {
    const form = { ...aiForm(federated), model: "claude-opus-5-6" }
    expect(aiRequest(federated, form)).toMatchObject({ projects: ["blog"] })
  })

  test("gives way to a key once the person chooses one", () => {
    const form = { ...aiForm(federated), useKey: true }
    expect(aiRequest(federated, form)).toBeUndefined()
    expect(aiRequest(federated, { ...form, key: "placeholder" })).toMatchObject({
      key: "placeholder",
      useApiKey: true,
    })
  })
})

test("an address without a login, a query or a fragment is taken", () => {
  expect(["", "https://gateway.example.com/v1", "http://proxy:8080"].some(addressProblem)).toBe(
    false,
  )
  expect(
    [
      "gateway",
      "ftp://a.example.com",
      "https://u:p@a.example.com",
      "https://a.example.com?k=1",
    ].every(addressProblem),
  ).toBe(true)
})

test("the newest refusal stands for all of them", () => {
  const projects = [
    { ...project("blog", "on"), refusedAt: "2026-01-01T00:00:00Z" },
    { ...project("shop", "on"), refusedAt: "2026-01-02T00:00:00Z" },
    project("lab", "on"),
  ]
  expect(refusedKeys(settings({ projects }))).toEqual({
    projects: ["blog", "shop"],
    at: "2026-01-02T00:00:00Z",
  })
  expect(refusedKeys(settings())).toBeUndefined()
})

describe("what an apply left", () => {
  const row = (name: string, state: "on" | "off") => ({
    ...project(name, state),
    unusedKey: false,
    leftoverKeys: [] as string[],
  })
  const request = {
    op: "set",
    provider: "anthropic",
    model: "claude-sonnet-5-6",
    projects: ["blog"],
  } as const

  test("is nothing when every project is as asked", () => {
    const done = aiOutcome({ ...request, projects: ["blog"] }, { projects: [row("blog", "on")] })
    expect(done).toEqual({ kind: "done", undone: [] })
  })

  test("names the project whose key could not be saved", () => {
    const projects = [row("blog", "off"), { ...row("shop", "off"), problem: "forbidden" as const }]
    const done = aiOutcome(
      { ...request, projects: ["blog", "shop"] },
      { builderProblem: "stagingFailed", projects },
    )
    expect(done.kind).toBe("failed")
    expect(done.undone.map((p) => [p.project, p.issue])).toEqual([["shop", "forbidden"]])
  })

  test("names a key that could not be deleted once the settings are saved", () => {
    const projects = [{ ...row("blog", "on"), leftoverKeys: ["old"] }]
    const done = aiOutcome({ ...request, projects: ["blog"] }, { projects })
    expect(done).toMatchObject({ kind: "unconfirmed", undone: [{ leftoverKeys: ["old"] }] })
  })
})
