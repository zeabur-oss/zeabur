import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import type { Build } from "@/model/builds"
import { releasesOf } from "@/model/changes"
import { historyOf, type HistoryRow } from "@/model/deployments"
import { buildRun } from "@/test/fixtures"

const digest = (n: string) => `sha256:${n.repeat(64)}`

const build: Build = {
  name: "web",
  repository: "zot.zot.svc:5000/shop/web",
  suspended: false,
  archive: false,
  awaitingUpload: false,
  keelWebhooks: [],
  env: [],
  envSecret: "web-build-env",
  outOfMemory: false,
  readiness: { status: "current", reason: "ready" },
  conditions: [],
}

const release = (
  revision: number,
  image: string,
  over: Partial<Schemas.WorkloadRelease> = {},
): Schemas.WorkloadRelease => ({
  name: `web-${revision}`,
  revision,
  createdAt: `2026-10-0${revision}T12:00:00Z`,
  current: false,
  images: [image],
  pods: { ready: 0, total: 0 },
  template: {},
  templateYaml: "",
  ...over,
})

const run = (name: string, day: number, over: Partial<Schemas.ProjectBuildRun> = {}) =>
  buildRun({
    name,
    build: "web",
    phase: "Succeeded",
    startedAt: `2026-10-0${day}T11:00:00Z`,
    tags: [],
    ...over,
  })

const image = (n: string) => `zot.zot.svc:5000/shop/web:main-${n}@${digest(n)}`

const named = (rows: HistoryRow[]) =>
  rows.map((row) =>
    row.kind === "build"
      ? row.run.name
      : [row.row.release.name, ...row.builds.map((b) => b.run.name)].join(" from "),
  )

const history = (releases: Schemas.WorkloadRelease[], runs: Schemas.ProjectBuildRun[]) => {
  const { now, earlier } = historyOf(
    releasesOf(releases),
    [build],
    runs,
    Object.fromEntries(releases.flatMap((r) => r.images.map((i) => [i, i.split(":main-")[0]]))),
    [build.name],
  )
  return { now: named(now), earlier: named(earlier) }
}

describe("A service's history", () => {
  test("credits only the chosen producer of an identical digest", () => {
    const alternate = { ...build, name: "other" }
    const runs = [
      run("other-run", 1, { build: "other", digest: digest("a") }),
      run("chosen-run", 1, { digest: digest("a") }),
    ]
    const releases = releasesOf([release(1, image("a"), { current: true })])
    const rows = (chosen: string[]) =>
      named(
        historyOf(
          releases,
          [alternate, build],
          runs,
          { [image("a")]: build.repository ?? "" },
          chosen,
        ).now,
      )
    expect(rows(["web"])).toEqual(["web-1 from chosen-run"])
    expect(rows([])).toEqual(["web-1"])
  })

  test("keeps deployed runs when the source changes", () => {
    const next = { ...build, name: "nightly" }
    const { now, earlier } = historyOf(
      releasesOf([release(1, image("a"), { current: true })]),
      [build, next],
      [
        run("deployed", 1, { digest: digest("a") }),
        run("unused", 2, { digest: digest("b") }),
        run("failed", 3, { build: next.name, phase: "Failed" }),
      ],
      { [image("a")]: build.repository ?? "" },
      [next.name],
    )
    expect(named(now)).toEqual(["web-1 from deployed"])
    expect(named(earlier)).toEqual(["failed"])
  })

  test("holds the running release and a build under way apart from what came before", () => {
    expect(
      history(
        [release(2, image("b"), { current: true }), release(1, image("a"))],
        [run("run-c", 3, { phase: "Building" })],
      ),
    ).toEqual({ now: ["web-2", "run-c"], earlier: ["web-1"] })
  })

  test("shows a build with the first release of its image", () => {
    expect(
      history(
        [release(3, image("b"), { current: true }), release(2, image("b")), release(1, image("a"))],
        [run("run-b", 2, { digest: digest("b") }), run("run-a", 1, { digest: digest("a") })],
      ),
    ).toEqual({ now: ["web-3"], earlier: ["web-2 from run-b", "web-1 from run-a"] })
  })

  test("matches a release without a digest by the tag the build pushed", () => {
    expect(
      history(
        [release(1, "zot.zot.svc:5000/shop/web:main-1", { current: true })],
        [run("run-a", 1, { digest: digest("a"), tags: ["main-1"] })],
      ).now,
    ).toEqual(["web-1 from run-a"])
  })

  test("never credits a build with another repository's image of the same tag", () => {
    expect(
      history(
        [release(1, "docker.io/library/nginx:main-1", { current: true })],
        [run("run-a", 1, { tags: ["main-1"] })],
      ),
    ).toEqual({ now: ["web-1"], earlier: ["run-a"] })
  })

  test("puts a failed build among the releases by time, also with no release", () => {
    const failed = run("run-failed", 2, { phase: "Failed" })
    expect(
      history(
        [release(3, image("c"), { current: true }), release(2, image("b")), release(1, image("a"))],
        [failed],
      ).earlier,
    ).toEqual(["web-2", "run-failed", "web-1"])
    expect(history([], [failed])).toEqual({ now: [], earlier: ["run-failed"] })
  })

  test("shows the newest release as now while the cluster names none as running", () => {
    expect(history([release(2, image("b")), release(1, image("a"))], [])).toEqual({
      now: ["web-2"],
      earlier: ["web-1"],
    })
  })
})
