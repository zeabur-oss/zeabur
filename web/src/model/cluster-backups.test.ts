import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { backupCron, newTime } from "@/lib/backup-time"
import {
  covers,
  diskWarning,
  insideCluster,
  locationForm,
  locationProblems,
  locationRequest,
  pickLocation,
  writeThing,
  locationBadge,
  locationSetup,
  scheduleForm,
  scheduleLocation,
  scheduleProblems,
  scheduleRequest,
  scheduleSetup,
} from "@/model/cluster-backups"
import { echoT, s3Destination } from "@/test/fixtures"

const location = (patch: Partial<Schemas.VeleroLocation> = {}): Schemas.VeleroLocation => ({
  name: "default",
  namespace: "velero",
  default: true,
  provider: "aws",
  bucket: "shop-backups",
  phase: "Available",
  state: "ok",
  ...patch,
})

const schedule = (patch: Partial<Schemas.VeleroSchedule> = {}): Schemas.VeleroSchedule => ({
  name: "zeabur",
  namespace: "velero",
  cron: "0 3 * * *",
  paused: false,
  keepDays: 7,
  namespaces: [],
  excluded: [],
  fsBackup: true,
  validationErrors: [],
  timing: { type: "onTime" },
  zeabur: true,
  object: { apiVersion: "velero.io/v1", kind: "Schedule", namespace: "velero", name: "zeabur" },
  ...patch,
})

describe("the location form", () => {
  test("a new location needs both keys; an edit takes both or neither", () => {
    const form = { ...locationForm(undefined), bucket: "shop-backups" }
    expect(locationProblems(form, false)).toEqual(["keys"])
    expect(locationProblems(form, true)).toEqual([])
    expect(locationProblems({ ...form, accessKeyId: "AKIA" }, true)).toEqual(["bothKeys"])
  })

  test("a destination brings its own keys and gets a folder of its own", () => {
    const destination = s3Destination({ region: "", prefix: "p" })
    const form = { ...locationForm(undefined), ...pickLocation(destination) }
    expect(locationProblems(form, false)).toEqual([])
    expect(locationRequest(form)).toMatchObject({ destination: "r2", prefix: "p/velero" })
  })

  test("bucket, endpoint and folder are checked", () => {
    const form = {
      ...locationForm(location()),
      bucket: "Shop",
      endpoint: "minio:9000",
      prefix: "a/../b",
    }
    expect(locationProblems(form, true)).toEqual(["bucket", "endpoint", "prefix"])
  })

  test("the request trims slashes and spaces", () => {
    const request = locationRequest({
      bucket: " shop ",
      prefix: "/cluster/",
      region: "",
      endpoint: "https://s3.example.com/",
      accessKeyId: " id ",
      secretAccessKey: "secret",
      caCert: "",
    })
    expect(request).toMatchObject({
      op: "location",
      bucket: "shop",
      prefix: "cluster",
      endpoint: "https://s3.example.com",
      accessKeyId: "id",
    })
  })

  test("typed keys send a CA only when one is given, and a destination sends its own", () => {
    const typed = { ...locationForm(location()), caCert: " -----BEGIN CERTIFICATE----- " }
    expect(locationRequest(typed)).toMatchObject({ caCert: "-----BEGIN CERTIFICATE-----" })
    expect(locationRequest({ ...typed, caCert: " " })).not.toHaveProperty(
      "caCert",
      expect.anything(),
    )
    expect(locationRequest({ ...typed, destination: "r2" })).not.toHaveProperty(
      "caCert",
      expect.anything(),
    )
  })

  test("a Service or a single-label host is inside the cluster", () => {
    expect(insideCluster("http://minio.storage.svc:9000")).toBe(true)
    expect(insideCluster("http://minio.storage.svc.cluster.local:9000")).toBe(true)
    expect(insideCluster("http://minio:9000")).toBe(true)
    expect(insideCluster("https://abc.r2.cloudflarestorage.com")).toBe(false)
    expect(insideCluster("https://192.168.1.20:9000")).toBe(false)
    expect(insideCluster("")).toBe(false)
  })
})

test("disk files stay uncertain with file backup enabled", () => {
  expect(diskWarning(echoT, true).title).toBe(diskWarning(echoT, false).title)
  expect(diskWarning(echoT, true).body).toContain("checkFiles")
})

describe("the schedule form", () => {
  test("starts daily at 02:00 of the browser, kept a week, for the whole cluster", () => {
    expect(scheduleForm(undefined)).toEqual({
      time: newTime(),
      keepDays: 7,
      scope: "cluster",
      namespaces: [],
    })
    expect(scheduleRequest(scheduleForm(undefined), undefined)).toEqual({
      op: "schedule",
      cron: backupCron(newTime()),
      keepDays: 7,
      namespaces: [],
    })
  })

  test("custom retention stays until days are entered", () => {
    const current = schedule({ keepDays: undefined, ttl: "43200m" })
    const form = scheduleForm(current)
    expect(scheduleProblems(form)).toEqual([])
    expect(scheduleRequest(form, current)).not.toHaveProperty("keepDays")
    expect(scheduleRequest({ ...form, keepDays: 14 }, current)).toMatchObject({ keepDays: 14 })
  })

  test("a cron of another shape is kept as written", () => {
    const monthly = schedule({ cron: "30 2 1 * *" })
    const form = scheduleForm(monthly)
    expect(form.time).toBeUndefined()
    expect(scheduleRequest({ ...form, keepDays: 14 }, monthly)).toMatchObject({
      cron: "30 2 1 * *",
      keepDays: 14,
    })
  })

  test("any minute of a day or a week is a time the form writes back", () => {
    const weekly = schedule({ cron: "45 17 * * 6" })
    const form = scheduleForm(weekly)
    expect(form.time).toEqual({ weekly: true, day: 6, minute: 17 * 60 + 45 })
    expect(scheduleRequest(form, weekly)).toMatchObject({ cron: "45 17 * * 6" })
  })

  test("chosen projects need one at least, and days are 1 to 365", () => {
    const form = { ...scheduleForm(undefined), scope: "projects" as const, keepDays: 0 }
    expect(scheduleProblems(form)).toEqual(["keep", "projects"])
    expect(
      scheduleRequest({ ...form, keepDays: 7, namespaces: ["web", "shop"] }, undefined),
    ).toMatchObject({ namespaces: ["shop", "web"] })
  })
})

test("coverage", () => {
  expect(covers({ namespaces: [] }, "shop")).toBe(true)
  expect(covers({ namespaces: ["*"], excluded: ["shop"] }, "shop")).toBe(false)
  expect(covers({ namespaces: ["web"] }, "shop")).toBe(false)
})

describe("a plan's lines", () => {
  const t = echoT
  const write = (kind: string, name: string, namespace?: string) =>
    ({
      target: { apiVersion: "v1", kind, plural: "", name, namespace },
      write: { type: "delete" },
    }) as Schemas.ClusterWrite

  test("name the CA certificate apart from the storage keys", () => {
    expect(writeThing(t, write("Secret", "zeabur-backup-ca", "velero"))).toBe(
      "clusterBackups.thing.caSecret",
    )
    expect(writeThing(t, write("Secret", "zeabur-backup-credentials", "velero"))).toBe(
      "clusterBackups.thing.Secret",
    )
  })

  test("name a project by its name", () => {
    expect(writeThing(t, write("Namespace", "shop"))).toBe("clusterBackups.thing.Namespace(shop)")
  })
})

describe("locationBadge", () => {
  test("a reachable location whose newest backup failed does not read as reachable", () => {
    const badge = locationBadge(echoT, location({ state: "failing" }))
    expect(badge.health).toBe("fail")
    expect(badge.label).toBe("clusterBackups.phase.lastFailed")
  })

  test("an unreachable location says so, and a good one is reachable", () => {
    expect(locationBadge(echoT, location({ state: "failing", phase: "Unavailable" })).label).toBe(
      "clusterBackups.phase.unavailable",
    )
    expect(locationBadge(echoT, location()).health).toBe("ok")
  })

  test("a reachable location whose backups could not be read does not read as reachable", () => {
    expect(locationBadge(echoT, location({ state: "unknown" }))).toEqual({
      health: "idle",
      label: "clusterBackups.phase.backupUnknown",
    })
    expect(locationBadge(echoT, location({ state: "unknown", phase: undefined })).label).toBe(
      "clusterBackups.phase.unknown",
    )
  })
})

describe("scheduleLocation", () => {
  test("each schedule finds the location the server resolved for it, and none when it is gone", () => {
    const data = {
      locations: { items: [location({ name: "healthy", default: false }), location()] },
    } as Schemas.ClusterBackups
    expect(scheduleLocation(data, schedule({ location: "healthy" }))?.name).toBe("healthy")
    expect(scheduleLocation(data, schedule({ location: "default" }))?.default).toBe(true)
    expect(scheduleLocation(data, schedule({ location: "gone" }))).toBeUndefined()
    expect(scheduleLocation(data, schedule())).toBeUndefined()
  })
})

describe("what is set up", () => {
  const error: Schemas.Status = {
    code: 422,
    reason: "Invalid",
    message: "spec: invalid type",
  }
  const data = (patch: Partial<Schemas.ClusterBackups>) =>
    ({
      locations: { items: [] },
      schedules: { items: [] },
      errors: [],
      ...patch,
    }) as Schemas.ClusterBackups

  test("an object that does not match its definition may be the one, so none is not certain", () => {
    expect(
      locationSetup(data({ locations: { items: [location({ default: false, error })] } })),
    ).toBe("unread")
    expect(scheduleSetup(data({ schedules: { items: [schedule({ error })] } }))).toBe("unread")
  })

  test("a list that was not read is not an empty one", () => {
    const refused = data({ schedules: { error: { ...error, code: 403 } } })
    expect(scheduleSetup(refused)).toBe("unread")
    expect(locationSetup(refused)).toBe("none")
  })

  test("the object that did read is the one, whatever else is unread", () => {
    const locations = {
      items: [location(), location({ name: "other", default: false, error })],
    }
    expect(locationSetup(data({ locations }))).toBe("set")
  })
})
