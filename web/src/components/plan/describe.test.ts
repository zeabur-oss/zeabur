import { describe as group, test, expect } from "bun:test"

import type { Schemas } from "@/api/client"
import { actionOf, claimDataSaid, describe } from "@/components/plan/describe"
import { replaced } from "@/model/draft-review"
import { failureOf } from "@/components/plan/failure"
import { warningsSaid } from "@/components/plan/plan-dialog"
import { translator, type Translate } from "@/i18n"
import { en } from "@/i18n/en"
import { zhTW } from "@/i18n/zh-TW"
import type { Pods, PodsOf } from "@/model/undo"
import { kubeObject, plannedObject } from "@/test/fixtures"

// Messages render as key and arguments (`confirm.scale(api, 2, 4)`), so copy edits change no test.
const show = (value: unknown): string =>
  Array.isArray(value) ? `[${value.map(show).join(", ")}]` : String(value)
const t: Translate = (key, ...args: unknown[]) =>
  args.length > 0 ? `${key}(${args.map(show).join(", ")})` : key

const english = translator(en)

test("when builds cannot be read the review explains what the plan omits", () => {
  const warnings: Schemas.PlanWarning[] = [{ type: "buildsUnknown" }]
  expect(warningsSaid(english, warnings)).toEqual([
    {
      text: "No permission to list all builds",
      hint: "This service's build settings may stay behind. Ask a cluster administrator to delete them.",
      health: "idle",
    },
  ])
})

type Plan = Pick<Schemas.PlanResponse, "objects" | "impact" | "warnings"> & {
  risk?: Schemas.Risk
  preview?: Schemas.Preview
}
const api = { kind: "Deployment", name: "api" } as const
const web = { kind: "Deployment", name: "web" } as const
const worker = { kind: "Deployment", name: "worker" } as const
const pods =
  (known: Record<string, Pods>): PodsOf =>
  (workload) =>
    known[workload.name]

const templated = (name: string) =>
  plannedObject({
    target: { apiVersion: "apps/v1", kind: "Deployment", plural: "deployments", name },
    changes: [{ path: "spec.template.metadata.annotations.restartedAt", after: "now" }],
    after: kubeObject({ metadata: { name } }),
    write: { type: "patch", uid: "uid", operations: [] },
  })

const plan = (over: Partial<Plan> = {}): Plan => ({
  objects: [],
  impact: [],
  warnings: [],
  ...over,
})

/** A ConfigMap value set from api's page, read by api (which needs a restart), web and worker. */
const configMapEdit = (translate: Translate) =>
  describe(
    translate,
    {
      changes: [
        {
          op: "data",
          kind: "ConfigMap",
          name: "shop-config",
          changes: [{ op: "set", key: "mode", value: "green" }],
        },
      ],
      service: api,
    },
    plan({
      impact: [api, web, worker],
      warnings: [{ type: "restartNeeded", workloads: [api] }],
    }),
    pods({}),
  )

group("describe", () => {
  test.each([
    { downtime: false, line: "restartAll.rolling(api)" },
    { downtime: true, line: "restartAll.gap(api)" },
  ])("a restart says what the server answers: downtime $downtime", ({ downtime, line }) => {
    const rollout: Schemas.Rollout = { actions: ["roll"], downtime, workload: api }
    const d = describe(
      t,
      { changes: [{ op: "restart", workload: api }] },
      plan({
        objects: [templated("api")],
        impact: [api],
        risk: { level: "high", reasons: [{ reason: "interrupts", workloads: [api] }] },
        preview: { rollouts: [rollout] } as Schemas.Preview,
      }),
      pods({ api: { desired: 1, ready: 1 } }),
    )
    // Said once: the restart's own sentence, not again as a replaced template.
    expect(d.lines).toStrictEqual([line])
    expect(d.consequence).toBe(undefined)
    expect(d.action).toBe("action.restart")
  })

  test("a ConfigMap change names the readers that keep the old value and the others it affects", () => {
    const d = configMapEdit(t)
    expect(d.lines).toStrictEqual([
      "confirm.data(, , common.list([mode]), kind.ConfigMap, shop-config)",
      "confirm.readersKeepOld(common.list([api]), shop-config, 1)",
      "confirm.alsoReads(common.list([web, worker]), shop-config, 2)",
    ])
    expect(d.action).toBe("action.saveValues")
  })

  test("in English, names are joined into a list and counts agree with them", () => {
    expect(configMapEdit(english).lines).toStrictEqual([
      "Change mode in config file shop-config.",
      "api reads shop-config and keeps the old value until restarted.",
      "Also affects web and worker (they read shop-config).",
    ])
  })

  test("readers Reloader restarts get no restart warning; the plan says Reloader restarts them", () => {
    const d = describe(
      t,
      {
        changes: [
          {
            op: "data",
            kind: "ConfigMap",
            name: "shop-config",
            changes: [{ op: "set", key: "mode", value: "green" }],
          },
        ],
      },
      plan({
        impact: [api, web, worker],
        warnings: [
          { type: "reloaderRestarts", workloads: [web, worker], confirmed: true },
          { type: "restartNeeded", workloads: [api] },
        ],
      }),
      pods({}),
    )
    expect(d.lines).toStrictEqual([
      "confirm.data(, , common.list([mode]), kind.ConfigMap, shop-config)",
      "confirm.readersKeepOld(common.list([api]), shop-config, 1)",
      "confirm.reloaderRestarts(common.list([web, worker]), 2)",
    ])
  })

  test("turning Reloader on restarts nothing now", () => {
    const d = describe(
      t,
      { changes: [{ op: "configReload", workload: api, enabled: true }] },
      plan({ impact: [api] }),
      pods({}),
    )
    expect(d.lines).toStrictEqual(["confirm.configReloadOn(api)"])
    expect(d.action).toBe("action.turnOn")
  })

  test("variables replace the pods of their service", () => {
    const d = describe(
      t,
      {
        changes: [
          {
            op: "env",
            workload: api,
            changes: [
              { op: "set", name: "A", value: "1" },
              { op: "remove", name: "B" },
            ],
          },
        ],
      },
      plan({ objects: [templated("api")], impact: [api] }),
      pods({ api: { desired: 2, ready: 2 } }),
    )
    expect(d.lines).toStrictEqual([
      "confirm.env(common.list([B]), , common.list([A]), api)",
      "confirm.rolling(api)",
    ])
    expect(d.action).toBe("action.saveVariables")
  })

  test("replicas that all stop first are not said to be replaced one at a time", () => {
    const rollout: Schemas.Rollout = {
      actions: ["roll"],
      downtime: true,
      workload: api,
      fromReplicas: 2,
      strategy: "Recreate",
    }
    const described = (change: Schemas.Change) =>
      describe(
        translator(zhTW),
        { changes: [change] },
        plan({
          objects: [templated("api")],
          preview: { rollouts: [rollout] } as Schemas.Preview,
        }),
        pods({ api: { desired: 2, ready: 2 } }),
      )
    const stops = "api 會先停止再啟動，這段時間服務會中斷。"
    expect(described({ op: "restart", workload: api }).lines).toStrictEqual([stops])
    // The preview says it for the others, so they are not left out of it.
    const scaled = described({ op: "scale", workload: api, replicas: 3 })
    expect(scaled.lines).toStrictEqual(["把 api 從 2 個副本調整為 3 個。"])
    expect(scaled.said).toStrictEqual([])
  })

  test("a rollback says what is not rolled back, and its button names the revision", () => {
    const d = describe(
      t,
      { changes: [{ op: "rollback", workload: api, revision: 5 }] },
      plan({
        objects: [templated("api")],
        warnings: [{ type: "configNotRolledBack", workload: api }],
      }),
      pods({ api: { desired: 1, ready: 1 } }),
    )
    expect(d.lines).toStrictEqual([
      "confirm.rollback(5)",
      "confirm.notRolledBack",
      "confirm.rolling(api)",
    ])
    expect(d.consequence).toBe(undefined)
    expect(d.action).toBe("action.rollback(5)")
  })

  test("scaling names both counts as the plan has them, or the new one when it does not say", () => {
    const changes = [{ op: "scale", workload: api, replicas: 4 } as const]
    const preview: Schemas.Preview = {
      rollouts: [{ workload: api, actions: ["scale"], downtime: false, fromReplicas: 2 }],
      dataLoss: [],
      databases: [],
      deletedDatabases: [],
      domains: [],
      removals: [],
    }
    const stale = pods({ api: { desired: 0, ready: 0 } })
    const d = describe(t, { changes }, plan({ preview }), stale)
    expect(d.lines).toStrictEqual(["confirm.scale(api, 2, 4)"])
    expect(d.action).toBe("action.scale(4)")
    expect(describe(t, { changes }, plan(), stale).lines).toStrictEqual(["confirm.scaleTo(api, 4)"])
  })

  test("growing a volume states that it cannot shrink", () => {
    const d = describe(
      t,
      { changes: [{ op: "expandVolume", claim: "data", size: "20Gi" }] },
      plan(),
      pods({}),
    )
    // Said once, as what happens; the title already says the new size.
    expect(d.lines).toStrictEqual(["confirm.noShrink"])
    expect(d.consequence).toBe(undefined)
    expect(d.action).toBe("action.grow(20 GiB)")
  })

  test("a probe says what the plan leaves, though the change names one field", () => {
    const readinessProbe = {
      exec: { command: ["sh", "-c", "a && b"] },
      periodSeconds: 15,
    }
    const livenessProbe = { httpGet: { path: "/healthz", port: 80 }, failureThreshold: 5 }
    const set = { failureThreshold: 5 }
    const d = describe(
      t,
      {
        changes: [
          { op: "probe", workload: api, container: "web", probe: "readiness", set },
          { op: "probe", workload: api, probe: "liveness", set },
          { op: "probe", workload: api, probe: "startup" },
        ],
      },
      plan({
        objects: [
          plannedObject({
            target: { apiVersion: "apps/v1", plural: "deployments", ...api },
            after: kubeObject({
              spec: {
                template: {
                  spec: { containers: [{ name: "web", readinessProbe, livenessProbe }] },
                },
              },
            }),
          }),
        ],
      }),
      pods({}),
    )
    // Every 10 seconds and 3 failures in a row when unset.
    expect(d.lines).toStrictEqual([
      "confirm.probeSet.readiness(api, confirm.check.exec(sh -c 'a && b'), 15, 3)",
      "confirm.probeSet.liveness(api, confirm.check.http(80, /healthz), 10, 5)",
      "confirm.probeRemoved.startup(api)",
    ])
    expect(d.action).toBe("action.saveHealthChecks")
  })

  test("a start command is said by its form, with the command before and after", () => {
    const before: Schemas.StartCommand = { type: "shell", line: "npm start" }
    const said = (set?: Schemas.StartCommand) => {
      const changes = [{ op: "startCommand" as const, workload: api, set }]
      return describe(t, { changes }, plan(), pods({}), undefined, () => before)
    }
    const script: Schemas.StartCommand = { type: "shell", line: "set -e\nnpm start" }
    expect(said(script)).toMatchObject({
      lines: ["confirm.start.shell(api)"],
      commands: { "confirm.start.shell(api)": { before, after: script } },
    })
    expect(said({ type: "program", command: ["node"] }).lines).toEqual([
      "confirm.start.program(api)",
    ])
    expect(said({ type: "program", args: ["--debug"] }).lines).toEqual(["confirm.start.args(api)"])
    expect(said().commands).toEqual({ "confirm.start.own(api)": { before, after: undefined } })
  })

  test("a scheduled task's edit shows the command only when it changes", () => {
    const task = { op: "editTask" as const, cronJob: "nightly" }
    const said = (edit: Partial<Extract<Schemas.Change, { op: "editTask" }>>) =>
      describe(t, { changes: [{ ...task, ...edit }] }, plan(), pods({})).commands
    const command: Schemas.StartCommand = { type: "shell", line: "npm run cleanup" }
    expect(said({ command })).toEqual({ "confirm.editTask(nightly)": { after: command } })
    expect(said({ schedule: "0 3 * * *" })).toEqual({})
  })

  test("a warning that a command can leave the service down says what its rollout would", () => {
    const changes: Schemas.Change[] = [{ op: "startCommand", workload: api }]
    const rolls = plan({ objects: [templated("api")] })
    expect(describe(t, { changes }, rolls, pods({})).lines).toEqual([
      "confirm.start.own(api)",
      "confirm.rolling(api)",
    ])
    const warnings: Schemas.PlanWarning[] = [
      { type: "commandUnproven", workload: api, reason: "noReadinessProbe" },
    ]
    const warned = describe(t, { changes }, { ...rolls, warnings }, pods({}))
    expect(warned.lines).toEqual(["confirm.start.own(api)"])
    expect(warned.said).toContainEqual(api)
  })

  test("resources name the values they set", () => {
    const d = describe(
      t,
      {
        changes: [
          {
            op: "resources",
            workload: api,
            requests: { cpu: "100m", memory: "128Mi" },
            limits: { memory: "256Mi" },
          },
        ],
      },
      plan(),
      pods({}),
    )
    expect(d.lines).toStrictEqual([
      "confirm.resources(api, [[form.cpuRequest, usage.cores(0.1)], [form.memoryRequest, 128 MiB], [form.memoryLimit, 256 MiB]])",
    ])
  })

  test("removing a domain says what stops, once", () => {
    const d = describe(
      t,
      {
        changes: [
          {
            op: "removeDomain",
            hostname: "shop.example.com",
            route: { kind: "Ingress", name: "shop" },
          },
        ],
      },
      plan(),
      pods({}),
    )
    expect(d.lines).toStrictEqual(["confirm.removeDomain(shop.example.com, shop)"])
    expect(d.consequence).toBe(undefined)
  })

  test("pasted policies warn in the same place as other policies", () => {
    const target = {
      apiVersion: "networking.k8s.io/v1",
      kind: "NetworkPolicy",
      plural: "networkpolicies",
      name: "web",
    }
    for (const blocks of [true, false]) {
      const object = {
        apiVersion: target.apiVersion,
        kind: target.kind,
        metadata: { name: target.name },
        spec: { podSelector: {}, ingress: blocks ? [] : [{}] },
      }
      const other = { ...object, metadata: { name: "worker" } }
      for (const policies of [[object], [object, other]]) {
        const review = plan({
          objects: policies.map((after) =>
            plannedObject({ target: { ...target, name: after.metadata.name }, after }),
          ),
          risk: blocks
            ? { level: "high", reasons: [{ reason: "isolates" }] }
            : { level: "normal", reasons: [] },
        })
        const made: Schemas.Change[] = policies.map((policy) => ({ op: "create", object: policy }))
        const pasted: Schemas.Change[] = policies.map((policy) => ({
          op: "create",
          yaml: JSON.stringify(policy),
        }))
        const expected = describe(t, { changes: made }, review, pods({}))
        const actual = describe(t, { changes: pasted }, review, pods({}))
        expect(actual.consequence).toBe(expected.consequence)
        expect(actual.risk).toBe(expected.risk)
        expect(actual.action).toBe(expected.action)
      }
    }
  })

  test("an isolating policy states its consequence first, for the service it was asked from", () => {
    const policy = {
      apiVersion: "networking.k8s.io/v1",
      kind: "NetworkPolicy",
      metadata: { name: "zeabur-isolate-api" },
      spec: { policyTypes: ["Ingress", "Egress"] },
    }
    const d = describe(
      t,
      { changes: [{ op: "create", object: policy }], service: api },
      plan({ risk: { level: "high", reasons: [{ reason: "isolates" }] } }),
      pods({}),
    )
    expect(d.consequence).toBe("common.sentences([confirm.isolates(api)])")
    expect(d.lines).toStrictEqual(["confirm.create(NetworkPolicy, zeabur-isolate-api)"])
    expect(d.action).toBe("action.isolate")
  })

  test("isolating a project says what happens to other projects, and its button isolates", () => {
    const own = {
      apiVersion: "networking.k8s.io/v1",
      kind: "NetworkPolicy",
      metadata: { name: "zeabur-project" },
    }
    const d = describe(
      t,
      { changes: [{ op: "create", object: own }] },
      plan({ risk: { level: "high", reasons: [{ reason: "isolatesProject" }] } }),
      pods({}),
    )
    expect(d.consequence).toBe("common.sentences([confirm.isolatesProject])")
    expect(d.action).toBe("action.isolate")
  })
})

group("deletion", () => {
  test("deleting a Deployment says it cannot be undone, and its button deletes", () => {
    const d = describe(
      t,
      {
        changes: [
          {
            op: "delete",
            resource: { group: "apps", version: "v1", resource: "deployments" },
            name: "web",
          },
        ],
      },
      plan({ impact: [web] }),
      pods({}),
    )
    expect(d.lines).toStrictEqual(["confirm.delete(web)"])
    expect(d.consequence).toBe(undefined)
    expect(d.action).toBe("action.delete")
  })

  test("deleting a database the preview names says its data goes for good", () => {
    const preview = {
      rollouts: [],
      databases: [],
      deletedDatabases: ["db"],
      domains: [],
      dataLoss: [],
      removals: [],
    }
    const withPreview = plan({ preview })
    const resource = { group: "moco.cybozu.com", version: "v1beta2", resource: "mysqlclusters" }
    const ask = (name: string) => ({ changes: [{ op: "delete" as const, resource, name }] })
    expect(describe(t, ask("db"), withPreview, pods({})).lines).toStrictEqual([
      "confirm.deleteDatabase(db)",
    ])
    expect(describe(t, ask("other"), withPreview, pods({})).lines).toStrictEqual([
      "confirm.delete(other)",
    ])
  })
})

group("a group change", () => {
  test("says where the service moves and saves the group", () => {
    const set = { changes: [{ op: "group", workload: web, group: "shop" }] } as const
    const clear = { changes: [{ op: "group", workload: web }] } as const
    expect(
      describe(t, set, { objects: [], impact: [], warnings: [] }, pods({})).lines,
    ).toStrictEqual(["confirm.group(web, shop)"])
    expect(
      describe(t, clear, { objects: [], impact: [], warnings: [] }, pods({})).lines,
    ).toStrictEqual(["confirm.ungroup(web)"])
    expect(actionOf(t, set)).toBe("action.saveGroup")
  })
})

group("actionOf", () => {
  test("a port change has a button", () => {
    expect(actionOf(t, { changes: [{ op: "port", workload: api, from: 80, to: 8080 }] })).toBe(
      "action.save",
    )
  })

  test("several kinds apply, counted, whether a draft or a form asked", () => {
    expect(
      actionOf(t, {
        changes: [
          { op: "scale", workload: api, replicas: 2 },
          { op: "resources", workload: api },
        ],
      }),
    ).toBe("action.applyMany(2)")
    expect(
      actionOf(t, {
        changes: [
          { op: "restart", workload: api },
          { op: "addDomain", workload: api, hostname: "a" },
        ],
      }),
    ).toBe("action.applyMany(2)")
  })

  test("creates say how many objects, whether a form or YAML wrote them", () => {
    const object = (name: string) => ({ apiVersion: "v1", kind: "ConfigMap", metadata: { name } })
    const form: Schemas.Change[] = [
      { op: "create", object: object("a") },
      { op: "create", object: object("b") },
      { op: "create", object: object("c") },
    ]
    const yaml: Schemas.Change[] = ["a", "b", "c"].map((name) => ({
      op: "create",
      yaml: `kind: ConfigMap\nmetadata:\n  name: ${name}\n`,
    }))
    expect(actionOf(t, { changes: form })).toBe("create.buttonMany(3)")
    expect(actionOf(t, { changes: yaml })).toBe("create.buttonMany(3)")
    expect(actionOf(t, { changes: form.slice(0, 1) })).toBe("action.create")
    expect(actionOf(t, { changes: yaml.slice(0, 1) })).toBe("action.create")
  })

  test("several volume changes save the volumes, even of one kind", () => {
    const add = (mountPath: string): Schemas.Change => ({
      op: "addVolume",
      workload: api,
      volume: { mountPath, size: "1Gi" },
    })
    expect(actionOf(t, { changes: [add("/a")] })).toBe("action.addVolume")
    expect(actionOf(t, { changes: [add("/a"), add("/b")] })).toBe("action.saveVolumes")
    expect(
      actionOf(t, {
        changes: [add("/a"), { op: "removeVolume", workload: api, mountPath: "/b" }],
      }),
    ).toBe("action.saveVolumes")
  })
})

group("an image change", () => {
  const digest = (hex: string) => `sha256:${hex.repeat(64).slice(0, 64)}`
  const said = (before: string | undefined, after: string) => {
    const changes = before
      ? [{ path: "spec.template.spec.containers[name=web].image", before, after }]
      : []
    const ask: Schemas.Change = { op: "image", workload: web, image: after }
    return describe(
      translator(zhTW),
      { changes: [ask] },
      plan({ objects: [{ ...templated("web"), changes }] }),
      pods({}),
    ).lines[0]
  }

  test("names both images when the name changes", () => {
    expect(said("nginx", "kk")).toBe("web 的映像檔會從 nginx 換成 kk。")
    expect(said("localhost:5000/web", "ghcr.io/shop/web:1.2")).toBe(
      "web 的映像檔會從 localhost:5000/web 換成 ghcr.io/shop/web:1.2。",
    )
  })

  test("names the tags when only the tag changes", () => {
    expect(said("localhost:5000/web:1.2", "localhost:5000/web:1.3")).toBe(
      "web 的映像檔會從 1.2 換成 1.3。",
    )
  })

  test("names the image itself where one side has no tag", () => {
    expect(said("localhost:5000/web", "localhost:5000/web:1.3")).toBe(
      "web 的映像檔會從 localhost:5000/web 換成 localhost:5000/web:1.3。",
    )
  })

  test("tells two builds of one tag apart by their digests, shortened", () => {
    expect(said(`shop/web:main@${digest("a1")}`, `shop/web:main@${digest("b2")}`)).toBe(
      "web 的映像檔會從 main@sha256:a1a1a1a1a1a1 換成 main@sha256:b2b2b2b2b2b2。",
    )
  })

  test("names only the new image when the plan does not know the old one", () => {
    expect(said(undefined, "kk")).toBe("web 的映像檔會換成 kk。")
  })
})

group("what a review leaves out or puts in plain words", () => {
  const zh = translator(zhTW)

  test("a workload the change names is not said to be affected too", () => {
    const d = describe(
      zh,
      { changes: [{ op: "addDomain", workload: web, hostname: "shop.example.com" }] },
      plan({ impact: [web, api] }),
      pods({}),
    )
    expect(d.lines).toStrictEqual(["shop.example.com 會指向 web。", "也會影響 api。"])
  })

  test("an egress limit says once what it blocks", () => {
    const d = describe(
      zh,
      { changes: [{ op: "egressLimit", workload: web, enabled: true, cidrs: ["10.0.0.0/8"] }] },
      plan({ risk: { level: "high", reasons: [{ reason: "isolates" }] } }),
      pods({}),
    )
    expect(d.lines).toStrictEqual(["web 只能連到 10.0.0.0/8、同專案的服務和 DNS。"])
    expect(d.consequence).toBeUndefined()
  })

  test("a rollback lists the fields it removes, a change that names them does not", () => {
    const lists = (change: Schemas.Change) =>
      describe(zh, { changes: [change] }, plan(), pods({})).listsRemovals
    expect(lists({ op: "rollback", workload: web, revision: 3 })).toBe(true)
    expect(
      lists({
        op: "removeDomain",
        route: { kind: "Ingress", name: "web" },
        hostname: "shop.example.com",
      }),
    ).toBe(false)
  })
})

group("replaced", () => {
  test("only workloads whose template changes", () => {
    const configMap = {
      ...templated("shop-config"),
      target: { apiVersion: "v1", kind: "ConfigMap", plural: "configmaps", name: "shop-config" },
    }
    expect(replaced(plan({ objects: [templated("api"), configMap] }))).toStrictEqual([api])
  })
})

group("failureOf", () => {
  const problem = (kind: Schemas.Kind, extra: Partial<Schemas.Problem> = {}): Schemas.Problem => ({
    type: `/problems/${kind}`,
    title: "",
    status: 400,
    detail: "",
    fix: en[`problem.fix.${kind}`],
    kind,
    summary: { key: `problem.summary.${kind}` },
    ...extra,
  })

  test("a failed plan precondition says what changed and asks to review again", () => {
    const f = failureOf(
      english,
      "en",
      problem("changed", { summary: { key: "problem.summary.changed", params: { name: "web" } } }),
    )
    expect(f).toStrictEqual({
      title: "web changed after you reviewed it.",
      description: "Review again to start from its current state.",
      review: true,
    })
  })

  test("a conflict or a taken name does not say it changed, nor asks to review again", () => {
    for (const kind of ["conflict", "already-exists", "expired"] as const) {
      const f = failureOf(english, "en", problem(kind, { detail: "From kube-apiserver." }))
      expect(f.title).not.toMatch(/changed/)
      expect(f.review).toBe(false)
    }
  })

  test("a refusal names the refused request from the summary, not kube-apiserver's message", () => {
    const f = failureOf(
      english,
      "en",
      problem("forbidden", {
        summary: {
          key: "problem.summary.forbidden",
          params: { verb: "patch", name: "api", resource: "deployments" },
        },
        fixKey: { key: "problem.forbidden.fix.sendGrant" },
        kubernetes: {
          code: 403,
          reason: "Forbidden",
          message: 'User "ann" cannot patch resource "deployments" in API group "apps"',
        },
      }),
    )
    expect(f.title).toBe("You don't have permission to change api.")
    expect(f.description).toBe(
      "Send this to an admin. It grants only that permission, and only in this project.",
    )
    expect(f.review).toBe(false)
  })

  test("a quota's refusal gives the rule with its numbers, and leaves the evidence out", () => {
    const f = failureOf(
      english,
      "en",
      problem("quota-exceeded", {
        status: 403,
        summary: { key: "problem.summary.quota-exceeded", params: { name: "web" } },
        why: {
          key: "problem.why.quota-exceeded",
          params: { quota: "compute", resource: "requests.cpu", hard: "4", used: "3500m" },
        },
        fixKey: { key: "problem.quotaExceeded.fix.scale", params: { quota: "compute" } },
        evidence: [
          {
            kind: "ResourceQuota",
            name: "compute",
            fieldPath: "status.hard.requests.cpu",
            value: "4",
          },
        ],
      }),
    )
    expect(f.title).toBe("The change to web would go over the project's limit.")
    expect(f.description ?? "").toMatch(/allows 4 of requests\.cpu, and 3500m is already used/)
    expect(f.description ?? "").not.toMatch(/ResourceQuota/)
  })

  test("in another language the toast reads in it", () => {
    const f = failureOf(
      translator(zhTW),
      "zh-TW",
      problem("changed", { detail: "Already written: x" }),
    )
    expect(f.title).toBe("這個物件在你檢查之後又有變更。")
  })

  test("a refusal for a managing tool says where to change it, whatever the status and wording", () => {
    // The server's 409 names the tool in `managedBy`; the detail's wording is not read.
    const f = failureOf(t, "en", problem("managed", { detail: "Refused.", managedBy: "Argo CD" }))
    expect(f).toStrictEqual({
      title: "toast.managed(Argo CD)",
      description: "toast.managedGit(Argo CD)",
      review: false,
    })
    expect(failureOf(t, "en", problem("managed", { managedBy: "Helm" })).description).toBe(
      "toast.managedHelm",
    )
    // Prose alone is not a refusal for a tool.
    expect(
      failureOf(
        english,
        "en",
        problem("conflict", { detail: "Deployment api is managed by Flux." }),
      ).title,
    ).toBe("This conflicts with how things are now.")
  })
})

group("terminals", () => {
  test("a debug container says it stays, in plain sentences rather than warnings", () => {
    const said = describe(
      t,
      { changes: [{ op: "debugContainer", pod: "api-1" }] },
      plan({
        warnings: [
          {
            type: "debugContainerStays",
            container: "zeabur-debug-1",
            image: "busybox",
            pod: "api-1",
            target: "api",
          },
        ],
      }),
      pods({}),
    )
    expect(said.lines).toEqual(["confirm.debugContainer(api-1)", "confirm.debugStays"])
    expect(said.action).toBe("action.openDebugTerminal")
  })

  test("a tools pod says as whom it acts, when its credential runs out, and when it goes", () => {
    const expires = new Date(Date.now() + 29.5 * 60_000).toISOString()
    const said = describe(
      t,
      { changes: [{ op: "clusterTools" }] },
      plan({
        warnings: [
          {
            type: "toolsPod",
            credentialExpiresAt: expires,
            deadlineSeconds: 1800,
            graceSeconds: 60,
            image: "alpine/k8s",
            namespace: "shop",
            person: "alice",
          },
        ],
      }),
      pods({}),
    )
    expect(said.lines).toEqual([
      "confirm.clusterTools",
      "confirm.toolsActsAs(alice)",
      "confirm.toolsCredential(30)",
      "confirm.toolsStops(30, 1)",
    ])
  })
})

group("replaced by a creation", () => {
  test("a workload the plan creates starts replicas; it replaces none", () => {
    const created = plannedObject({
      target: { apiVersion: "apps/v1", kind: "Deployment", plural: "deployments", name: "web" },
      changes: [{ path: "spec.template.spec.containers", after: "[]" }],
      after: kubeObject(),
      write: { type: "create", body: kubeObject() },
    })
    expect(replaced(plan({ objects: [created] }))).toStrictEqual([])
    // A template's objects are created by an apply.
    const applied = { ...created, write: { type: "apply" as const, body: kubeObject() } }
    expect(replaced(plan({ objects: [applied] }))).toStrictEqual([])
  })
})

group("deploying from Git or an image", () => {
  const git: Schemas.Change[] = [
    {
      op: "createBuiltService",
      name: "site",
      build: {
        source: { type: "git", url: "git@github.com:acme/site.git", access: { type: "deployKey" } },
        method: "railpack",
      },
    },
  ]
  const image: Schemas.Change[] = [
    {
      op: "createImageService",
      name: "web",
      image: "nginx:1.27",
      secretVariables: true,
      replicas: 1,
      security: "baseline",
    },
  ]

  test("one sentence names the service, and the button creates", () => {
    expect(describe(t, { changes: git }, plan(), pods({})).lines).toContain(
      "confirm.createBuiltServiceGit(site)",
    )
    expect(describe(t, { changes: image }, plan(), pods({})).lines).toContain(
      "confirm.createImageService(web)",
    )
    expect(actionOf(t, { changes: git })).toBe("action.create")
    expect(actionOf(t, { changes: image })).toBe("action.create")
  })

  test("the review of an image service says whether it is public", () => {
    const sentence = (more: Partial<Schemas.ImageServiceChange>) =>
      describe(t, { changes: [{ ...image[0], ...more } as Schemas.Change] }, plan(), pods({})).lines
    expect(sentence({ port: 8080, host: "web.example.com" })).toContain(
      "confirm.createImageServicePublic(web, web.example.com)",
    )
    expect(sentence({ port: 8080 })).toContain("confirm.createImageServiceInside(web)")
  })
})

group("deploying an uploaded folder", () => {
  const changes: Schemas.Change[] = [
    {
      op: "createBuiltService",
      name: "site",
      build: { source: { type: "upload" }, method: "railpack" },
    },
  ]

  test("one sentence names the service, and the button creates", () => {
    const d = describe(t, { changes }, plan(), pods({}))
    expect(d.lines).toContain("confirm.createBuiltServiceUpload(site)")
    expect(actionOf(t, { changes })).toBe("action.create")
  })
})

group("changing or stopping a service's build", () => {
  const workload = { kind: "Deployment", name: "site" } as const
  const set = (source: Schemas.BuildSource): Schemas.Change[] => [
    { op: "setBuild", workload, build: { source, method: "railpack" } },
  ]
  const stop: Schemas.Change[] = [{ op: "removeBuild", workload }]

  test("the sentence names the source, and stopping says the Build goes", () => {
    const lines = (changes: Schemas.Change[]) => describe(t, { changes }, plan(), pods({})).lines
    expect(
      lines(set({ type: "git", url: "https://github.com/acme/site", access: { type: "public" } })),
    ).toContain("confirm.setBuild(site)")
    expect(lines(set({ type: "upload" }))).toContain("confirm.setBuildUpload(site)")
    expect(lines(stop)).toContain("confirm.removeBuild(site)")
    expect(actionOf(t, { changes: stop })).toBe("action.stopBuilding")
  })
})

test("the review of build options names the variables and says when a value is gone", () => {
  const changes: Schemas.Change[] = [
    {
      op: "buildOptions",
      build: "site",
      env: [
        { op: "remove", name: "OLD" },
        { op: "set", name: "TOKEN", value: "x" },
      ],
    },
  ]
  for (const reason of ["deletesKeys", "deletes"] as const) {
    const risk: Schemas.Risk = { level: "high", reasons: [{ reason }] }
    const d = describe(t, { changes }, plan({ risk }), pods({}))
    expect(d.lines.join()).toContain(
      "confirm.env(common.list([OLD]), , common.list([TOKEN]), site)",
    )
    expect(d.consequence).toContain("risk.deletesKeys")
  }
})

group("a deleted claim's data", () => {
  const warning = (
    reclaimPolicy?: string,
  ): Extract<Schemas.PlanWarning, { type: "claimDataMayBeLost" }> => ({
    type: "claimDataMayBeLost",
    claim: "web-data",
    volume: reclaimPolicy ? "pvc-1" : undefined,
    reclaimPolicy,
  })

  test("names the reclaim policy when it can be read", () => {
    expect(claimDataSaid(t, warning("Delete"))).toEqual({
      text: "warn.claimDataDeleted(web-data, pvc-1)",
      kept: false,
    })
    expect(claimDataSaid(t, warning("Retain"))).toEqual({
      text: "warn.claimDataRetained(web-data, pvc-1)",
      kept: true,
    })
  })

  test("says the files go with the claim when the policy was not read", () => {
    expect(claimDataSaid(t, warning("Recycle"))).toEqual(claimDataSaid(t, warning("Delete")))
    const said = claimDataSaid(t, warning())
    expect(said).toEqual({ text: "warn.claimDataUnlessRetained(web-data)", kept: false })
    expect(claimDataSaid(translator(zhTW), warning()).text).toBe(
      "讀不到磁碟 web-data 的回收政策。除非政策是 Retain，檔案會一起刪除。要保留檔案，就先複製出來。",
    )
  })
})

test("what several YAML edits put at risk is said once, above the lines", () => {
  const edit = (name: string): Schemas.Change => ({
    op: "edit",
    resource: { group: "", version: "v1", resource: "configmaps" },
    name,
    yaml: "",
  })
  const { risk, lines } = describe(
    t,
    { changes: [edit("shop-config"), edit("web-config")] },
    plan({ risk: { level: "high", reasons: [{ reason: "yamlEdit" }] } }),
    pods({}),
  )
  expect(risk).toContain("confirm.yamlAsIs")
  expect(lines).not.toContain("confirm.yamlAsIs")
})

test("a workload whose YAML is edited is not one that the plan also affects", () => {
  const edited = plannedObject({
    target: { apiVersion: "apps/v1", kind: "Deployment", plural: "deployments", name: "api" },
    changes: [{ path: "spec.replicas", before: "3", after: "2" }],
    after: kubeObject({ metadata: { name: "api" } }),
    write: { type: "patch", uid: "uid", operations: [] },
    change: 0,
  })
  const changes: Schemas.Change[] = [
    {
      op: "edit",
      resource: { group: "apps", version: "v1", resource: "deployments" },
      name: "api",
      yaml: "",
    },
  ]
  const lines = (impact: Plan["impact"]) =>
    describe(t, { changes }, plan({ objects: [edited], impact }), pods({})).lines
  expect(lines([api])).toStrictEqual(lines([]))
  expect(lines([api, web]).join()).toContain("confirm.alsoAffects")
})

test("a database removal identifies the resources and selector an administrator can list", () => {
  const [warning] = warningsSaid(english, [
    { type: "madeUnlisted", label: "app=db", resources: ["secrets", "deployments.apps"] },
  ])
  expect(warning?.text).toContain("secrets,deployments.apps -l app=db")
})

test("the disks that stay are named when the person can't list disks", () => {
  const [warning] = warningsSaid(english, [
    {
      type: "claimsUnlisted",
      target: { kind: "MariaDB", name: "db" },
      claims: ["storage-db-0", "storage-db-maxscale-0"],
    },
  ])
  expect(warning?.text).toContain("disks of db stay")
  expect(warning?.text).toContain("storage-db-0 and storage-db-maxscale-0")
})

test("a rolling deployment with no readiness probe can send traffic too soon", () => {
  const restart = (readinessProbe: boolean) =>
    describe(
      english,
      { changes: [{ op: "restart", workload: api }] },
      plan({
        objects: [templated("api")],
        preview: {
          rollouts: [
            { workload: api, actions: ["roll"], replicas: 1, downtime: false, readinessProbe },
          ],
        } as Schemas.Preview,
      }),
      pods({}),
    ).lines.join(" ")
  expect(restart(false)).toContain("without a readiness check")
  expect(restart(true)).toContain("keep the old replica")
})
