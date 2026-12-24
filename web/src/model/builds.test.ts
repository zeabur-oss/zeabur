import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"

import {
  buildDeletions,
  buildErrors,
  builtContainers,
  durationOf,
  failureText,
  focusPhase,
  foldCached,
  notReadyMessage,
  sourceTrouble,
  phaseWeights,
  reasonKey,
  repositoryOf,
  runsLatest,
  shortSha,
  stepKind,
  takesNewBuilds,
  type Build,
  type BuildRun,
} from "@/model/builds"
import { buildRun, container, projectBuilds, service as serviceOf } from "@/test/fixtures"

const digest = (n: string) => `sha256:${n.repeat(64)}`

const build = (over: Partial<Build> = {}): Build => ({
  name: "web",
  repository: "zot.zot.svc:5000/shop/web",
  latestImage: `zot.zot.svc:5000/shop/web:main-2-bbbbbbb@${digest("b")}`,
  suspended: false,
  archive: false,
  awaitingUpload: false,
  keelWebhooks: [],
  env: [],
  envSecret: "web-build-env",
  outOfMemory: false,
  readiness: { status: "current", reason: "ready" },
  conditions: [],
  ...over,
})

const service = (images: string[]) =>
  serviceOf({
    kind: "Deployment",
    name: "web",
    containers: images.map((image, i) => container({ name: `c${i}`, image })),
  })

describe("repositoryOf", () => {
  test("drops the tag and digest but keeps a registry's port", () => {
    expect(repositoryOf(`zot.zot.svc:5000/shop/web:main-1@${digest("a")}`)).toBe(
      "zot.zot.svc:5000/shop/web",
    )
    expect(repositoryOf("localhost:5000/web")).toBe("localhost:5000/web")
  })

  test("spells out Docker Hub", () => {
    expect(repositoryOf("nginx:1.27")).toBe("docker.io/library/nginx")
    expect(repositoryOf("acme/web")).toBe("docker.io/acme/web")
    expect(repositoryOf("index.docker.io/acme/web:1")).toBe("docker.io/acme/web")
    expect(repositoryOf("Docker.io/library/nginx")).toBe("docker.io/library/nginx")
  })
})

describe("builtContainers", () => {
  test("matches containers whose image is in a Build's repository, whatever the tag", () => {
    const found = builtContainers(
      service(["zot.zot.svc:5000/shop/web:main-1-aaaaaaa", "redis:7"]),
      [build()],
    )
    expect(found.map((b) => b.container)).toEqual(["c0"])
  })

  test("a Build with no repository yet matches nothing", () => {
    expect(
      builtContainers(service(["zot.zot.svc:5000/shop/web:1"]), [build({ repository: null })]),
    ).toEqual([])
  })
})

describe("runsLatest", () => {
  test("compares digests when both have one, else tags", () => {
    const b = build()
    expect(runsLatest(`zot.zot.svc:5000/shop/web:main-2-bbbbbbb@${digest("b")}`, b)).toBe(true)
    expect(runsLatest(`zot.zot.svc:5000/shop/web:main-2-bbbbbbb@${digest("c")}`, b)).toBe(false)
    expect(runsLatest("zot.zot.svc:5000/shop/web:main-2-bbbbbbb", b)).toBe(true)
    expect(runsLatest("zot.zot.svc:5000/shop/web:main-1-aaaaaaa", b)).toBe(false)
    expect(runsLatest("zot.zot.svc:5000/shop/web", b)).toBe(false)
    expect(runsLatest("x", build({ latestImage: null }))).toBeUndefined()
  })
})

test("a run's duration runs to now until it finishes", () => {
  const run = buildRun({ startedAt: "2026-10-23T08:00:00Z", finishedAt: null })
  expect(durationOf(run, Date.parse("2026-10-23T08:01:30Z"))).toBe(90_000)
  expect(durationOf({ ...run, finishedAt: "2026-10-23T08:00:20Z" }, 0)).toBe(20_000)
  expect(durationOf({ ...run, startedAt: null }, 0)).toBeUndefined()
})

describe("buildDeletions", () => {
  const image = "zot.zot.svc:5000/shop/web:pending"
  const named = (name: string, images: string[]) => ({ ...service(images), name })
  const web = named("web", [image])

  test("deletes the service's Build and the Secret the drawer made for it", () => {
    const deletions = buildDeletions(
      web,
      [web],
      [build({ credentials: { name: "web-git", own: true } })],
    )
    expect(deletions).toEqual([
      {
        op: "delete",
        resource: { group: "builder.zeabur.com", version: "v1alpha1", resource: "builds" },
        name: "web",
      },
      { op: "delete", resource: { version: "v1", resource: "secrets" }, name: "web-git" },
    ])
  })

  test("keeps a Build another service runs, and credentials Zeabur did not make or another Build reads", () => {
    const copy = named("copy", [image])
    expect(
      buildDeletions(web, [web, copy], [build({ credentials: { name: "web-git", own: true } })]),
    ).toEqual([])
    const kinds = (deletions: ReturnType<typeof buildDeletions>) =>
      deletions.map((d) => (d.op === "delete" ? d.resource.resource : d.op))
    expect(
      kinds(buildDeletions(web, [web], [build({ credentials: { name: "github", own: false } })])),
    ).toEqual(["builds"])
    const api = build({
      name: "api",
      repository: "zot.zot.svc:5000/shop/api",
      credentials: { name: "web-git", own: false },
    })
    expect(
      kinds(
        buildDeletions(web, [web], [build({ credentials: { name: "web-git", own: true } }), api]),
      ),
    ).toEqual(["builds"])
    expect(buildDeletions(named("redis", ["redis:7"]), [web], [build()])).toEqual([])
  })
})

describe("shortSha", () => {
  test("a commit and an uploaded folder's digest both read as seven hexadecimal digits", () => {
    expect(shortSha("3f9a1c2b7d4e5f60718293a4b5c6d7e8f9012345")).toBe("3f9a1c2")
    expect(shortSha(digest("a"))).toBe("aaaaaaa")
    expect(shortSha(undefined)).toBeUndefined()
  })
})

describe("failureText", () => {
  test("the build's problem comes before the run's words, and those before the resource's", () => {
    const run = { message: "run said", reason: "RunReason" } as BuildRun
    const ready = (said: { message?: string; reason?: string }) => [
      { type: "Ready", status: "False", ...said },
    ]
    expect(failureText(build({ conditions: ready({ message: "build said" }) }), run)).toBe(
      "run said",
    )
    expect(failureText(build({ conditions: ready({ reason: "BuildReason" }) }), undefined)).toBe(
      "BuildReason",
    )
    expect(failureText(undefined, undefined)).toBeUndefined()
  })
})

describe("notReadyMessage", () => {
  test("only a Ready condition that is False speaks", () => {
    const said = (status: string) => [{ type: "Ready", status, message: "pushing failed" }]
    expect(notReadyMessage(build({ conditions: said("False") }))).toBe("pushing failed")
    expect(notReadyMessage(build({ conditions: said("True") }))).toBeUndefined()
    expect(notReadyMessage(build({ conditions: [] }))).toBeUndefined()
  })
})

describe("sourceTrouble", () => {
  const waits = [{ type: "Ready", status: "False" as const, message: "waiting" }]

  test("a refused key is said even when the Build names no problem", () => {
    const refused = build({ rejectedCredentials: "deployKey" })
    expect(sourceTrouble(refused)).toMatchObject({ as: "sourceFailed", refused: "deployKey" })
  })

  test("a Build without a refused key or a problem has none", () => {
    expect(sourceTrouble(build({ rejectedCredentials: null, conditions: [] }))).toBeUndefined()
  })

  test("a Build that is not ready says why, unless its run says it", () => {
    expect(sourceTrouble(build({ conditions: waits }))?.as).toBe("notReady")
    expect(
      sourceTrouble(build({ conditions: waits }), buildRun({ phase: "Failed" })),
    ).toBeUndefined()
  })

  test("a missing builder is not the source's fault", () => {
    const problem = { condition: "BuilderReady", lasting: true, message: "no builder" }
    expect(sourceTrouble(build({ problem }))?.as).toBe("builderMissing")
  })
})

describe("reasonKey", () => {
  test("a reason the builder reports gets its own sentence", () => {
    expect(reasonKey("PlanFailed")).toBe("builds.reason.PlanFailed")
    expect(reasonKey("BuildkitdNotStarted")).toBe("builds.reason.BuildkitdNotStarted")
  })

  test("a reason Zeabur does not know shares one sentence", () => {
    expect(reasonKey("SomethingNew")).toBe("builds.reason.other")
    expect(reasonKey(undefined)).toBe("builds.reason.other")
  })
})

test("the build switch is on only when Keel takes every new build", () => {
  const updating = (setting: Schemas.UpdateSetting | null) =>
    serviceOf({ imageUpdates: { allowed: [], setting } })
  expect(takesNewBuilds(updating({ type: "newBuilds" }))).toBe(true)
  expect(takesNewBuilds(updating({ type: "other", policy: "force" }))).toBe(true)
  expect(takesNewBuilds(updating({ type: "image", policy: "sameTag" }))).toBe(false)
  expect(takesNewBuilds(updating(null))).toBe(false)
})

const step = (name: string, cached = false) =>
  ({ name, state: "succeeded", cached, lines: [], omittedLines: 0 }) as Schemas.BuildStep

const phase = (name: Schemas.PhaseName, state: Schemas.PhaseState, seconds?: number) =>
  ({
    name,
    state,
    seconds,
    lines: [],
    omittedLines: 0,
    steps: [],
    omittedSteps: 0,
  }) as Schemas.BuildPhase

test("runs of cached steps fold into one entry, a lone cached step stays a step", () => {
  const folded = foldCached([
    step("a", true),
    step("b", true),
    step("c"),
    step("d", true),
    step("e"),
  ])
  expect(folded.map((e) => ("cached" in e ? e.cached.map((s) => s.name) : e.step.name))).toEqual([
    ["a", "b"],
    "c",
    "d",
    "e",
  ])
})

test("the failed phase comes first, then the one under way", () => {
  const running = [phase("fetch", "succeeded", 2), phase("plan", "running")]
  expect(focusPhase(running)?.name).toBe("plan")
  expect(focusPhase([...running, phase("build", "failed")])?.name).toBe("build")
  expect(focusPhase([phase("fetch", "succeeded")])).toBeUndefined()
})

test("a short or waiting phase still gets a visible share of the bar", () => {
  const [fetch, plan, build, push] = phaseWeights([
    phase("fetch", "succeeded", 0.1),
    phase("plan", "skipped"),
    phase("build", "succeeded", 100),
    phase("push", "waiting"),
  ])
  expect(build).toBe(100)
  expect(fetch).toBeGreaterThan(0.1)
  expect(plan).toBe(push)
  expect(plan).toBeGreaterThan(fetch ?? Infinity)
})

test("BuildKit's step names read as what they do", () => {
  expect(stepKind("[1/6] FROM docker.io/library/node:24-slim")).toEqual({
    kind: "from",
    detail: "node:24-slim",
  })
  expect(stepKind("[4/6] RUN npm ci")).toEqual({ kind: "run", command: "npm ci" })
  expect(stepKind("[internal] load metadata for docker.io/library/node:24")).toEqual({
    kind: "metadata",
    detail: "node:24",
  })
  expect(stepKind("exporting to image")).toEqual({ kind: "export" })
  expect(stepKind("resolve image config")).toEqual({ kind: "other", name: "resolve image config" })
})

describe("buildErrors", () => {
  test("a cluster without Zeabur Builder has no unread builds", () => {
    expect(buildErrors(projectBuilds())).toEqual([])
  })

  test("runs that were not read count", () => {
    const error = { code: 403, reason: "Forbidden", message: "buildruns is forbidden" }
    expect(buildErrors(projectBuilds({ error: undefined, runs: { error } }))).toEqual([error])
  })

  test("builds that were not read count while their runs are read", () => {
    const error = { code: 503, reason: "ServiceUnavailable", message: "no answer" }
    expect(buildErrors(projectBuilds({ error, runs: { items: [] } }))).toEqual([error])
  })
})
