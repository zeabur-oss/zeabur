import { describe, test, expect } from "bun:test"

import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { fixLink, fixOf, fixPlan } from "@/model/fixes"
import { gap as gapOf, project as projectOf, service } from "@/test/fixtures"

const t: Translate = (key, ..._args: unknown[]) => key

const api = { kind: "Deployment", name: "api" } as const
const project = projectOf({ services: [service({ name: "api" }), service({ name: "db" })] })

const plan = (fix: Schemas.Fix) => fixPlan(gapOf({ fix }), project, t)
const link = (fix: Schemas.Fix) => fixLink(gapOf({ fix }), project)

const policy = (name: string) => ({
  apiVersion: "networking.k8s.io/v1",
  kind: "NetworkPolicy",
  metadata: { name },
})

describe("fixPlan", () => {
  test("resources are set to the server's values on the server's workload", () => {
    const values = {
      container: "app",
      requests: { cpu: "100m", memory: "1Gi" },
      limits: { memory: "256Mi" },
    }
    const ask = plan({ type: "setResources", workload: api, values })
    expect<unknown>(ask?.changes).toStrictEqual([{ op: "resources", workload: api, ...values }])
  })

  test("a readiness check is a TCP check on the port the server chose", () => {
    const values = { container: "app", port: 8443, periodSeconds: 10 }
    const ask = plan({ type: "addReadinessCheck", workload: api, values })
    expect<unknown>(ask?.changes).toStrictEqual([
      {
        op: "probe",
        workload: api,
        container: "app",
        probe: "readiness",
        set: { handler: "TCPSocket", port: 8443, periodSeconds: 10 },
      },
    ])
  })

  test("a new disk is mounted where the server said", () => {
    const values = { container: "app", mountPath: "/var/lib/postgresql", size: "1Gi" }
    const ask = plan({ type: "addVolume", workload: api, values })
    expect<unknown>(ask?.changes).toStrictEqual([
      {
        op: "addVolume",
        workload: api,
        container: "app",
        volume: { mountPath: "/var/lib/postgresql", size: "1Gi" },
      },
    ])
    expect(ask?.service).toStrictEqual(api)
  })

  test("a project without a warn label gets it from its own change", () => {
    expect<unknown>(plan({ type: "warnRestricted" })?.changes).toStrictEqual([
      { op: "warnRestricted" },
    ])
  })

  test("every policy the project lacks is created in one plan", () => {
    const policies = [policy("isolate-api"), policy("allow-ingress-api")]
    expect<unknown>(plan({ type: "createPolicies", policies })?.changes).toStrictEqual(
      policies.map((object) => ({ op: "create", object })),
    )
  })

  test("a connection's policy is created on the workload the server names", () => {
    const fix = {
      type: "allowConnection",
      from: "Deployment/api",
      to: "Deployment/db",
      workload: api,
      policy: policy("allow-egress-api"),
    } as const
    const ask = plan(fix)
    expect<unknown>(ask?.changes).toStrictEqual([{ op: "create", object: fix.policy }])
    expect(ask?.service).toStrictEqual(api)
    expect(plan({ ...fix, to: "Deployment/gone" })).toBe(undefined)
  })
})

describe("fixLink", () => {
  test("a database without backups opens its backups", () => {
    expect(link({ type: "backUpDatabase", database: "main" })?.link).toMatchObject({
      params: { project: "shop", engine: "postgresql", name: "main" },
      search: { tab: "backups" },
    })
  })

  test("a volume without backups opens the storage of the workload the server names", () => {
    const db = { kind: "StatefulSet", name: "db" } as const
    expect(link({ type: "backUpVolume", claim: "data-db-0", workload: db })).toMatchObject({
      label: "gap.setUpBackups",
      link: { params: { kind: "StatefulSet", name: "db" }, hash: "storage" },
    })
    expect(link({ type: "backUpVolume", claim: "other" })).toBe(undefined)
  })

  test("a database without backups opens the form that creates one with them", () => {
    const fix = {
      type: "createDatabase",
      engine: "postgresql",
      component: "cloudnative-pg",
    } as const
    expect(link(fix)).toMatchObject({
      label: "gap.createDatabase",
      link: { params: { project: "shop", what: "postgresql" } },
    })
  })
})

describe("fixOf", () => {
  test("a plan with the server's values, else the form, and nothing without the project", () => {
    const values = { container: "app", port: 80, periodSeconds: 10 }
    const chosen = gapOf({ fix: { type: "addReadinessCheck", workload: api, values } })
    expect(fixOf(chosen, project, t).ask?.title).toBe("fix.readiness")
    const open = gapOf({ fix: { type: "addReadinessCheck", workload: api } })
    expect(fixOf(open, project, t)).toMatchObject({
      form: { label: "gap.openSettings", link: { hash: "health-checks" } },
    })
    expect(fixOf(chosen, undefined, t)).toStrictEqual({})
  })
})
