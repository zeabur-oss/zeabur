import { describe, expect, test } from "bun:test"

import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { type ComponentProps, createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import type { Schemas } from "@/api/client"
import {
  isOtherRefused,
  keepEdits,
  MainInputs,
  OtherInputs,
  suggestedDraft,
} from "@/components/component-inputs"

const input = (name: string, schema: Schemas.InputSchema): Schemas.TemplateInput => ({
  name,
  label: "Label of " + name,
  description: "About " + name + ".",
  required: false,
  schema,
})

const release = (patch: Partial<Schemas.ComponentRelease>): Schemas.ComponentRelease => ({
  component: "longhorn",
  release: "longhorn",
  settingsVersion: null,
  inline: false,
  catalog: { persistence: { defaultClass: false }, csi: { replicas: 1 } },
  layer: {},
  patches: {
    defaultClass: [{ path: ["persistence", "defaultClass"], value: "$value" }],
    replicas: [{ path: ["csi", "replicas"], value: "$value" }],
  },
  generated: [],
  write: false,
  problems: [],
  ...patch,
})
const fields = (shown: Schemas.ComponentRelease, secrets: Schemas.ComponentSecret[] = []) => ({
  forms: {
    [shown.component]: {
      inputs: [
        input("defaultClass", { type: "boolean", default: false }),
        input("replicas", { type: "integer", minimum: 1, default: 1 }),
        input("proxies", { type: "array", items: { type: "string", pattern: "^[0-9.]+$" } }),
        input("watchNamespaces", { type: "array", items: { type: "string", format: "namespace" } }),
        ...secrets.map((s) => ({
          ...input(s.input, { type: "string" }),
          secret: { name: "auth", key: s.input },
          required: true,
        })),
      ],
      groups: [],
    },
  },
  releases: [shown],
  secrets,
})

test("a suggestion keeps other choices and never replaces a saved value", () => {
  const draft = (layer: Schemas.ComponentRelease["layer"]) =>
    suggestedDraft(fields(release({ layer })), "longhorn", "replicas", 2)
  expect(draft({ csi: { replicas: 1 } })).toEqual({})
  expect(draft({ csi: { enabled: true } })).toEqual({
    longhorn: { releases: { longhorn: { csi: { enabled: true, replicas: 2 } } } },
  })
})

test("only edits survive a refresh, including a cleared value and a list", () => {
  const held = (layer: Schemas.ComponentRelease["layer"]) => fields(release({ layer }))
  const base = held({ csi: { replicas: 1, old: true }, labels: ["a"], untouched: 1 })
  const current = held({ csi: { replicas: 3, old: true, added: 4 }, labels: ["c"], untouched: 3 })
  const secrets = { key: "typed" }
  const draft = {
    longhorn: {
      secrets,
      releases: { longhorn: { csi: { replicas: 2 }, labels: ["b"], untouched: 1 } },
    },
  }
  expect(keepEdits(base, draft, current)).toEqual({
    longhorn: {
      secrets,
      releases: { longhorn: { csi: { replicas: 2, added: 4 }, labels: ["b"], untouched: 3 } },
    },
  })
  expect(draft.longhorn.releases.longhorn.untouched).toBe(1)
})

const refusal = (at: string, what: string): Schemas.ReleaseProblem => ({
  at,
  detail: `${at}: ${what}`,
})

const draw = (
  form: typeof MainInputs | typeof OtherInputs,
  shown: Schemas.ComponentRelease,
  checked = false,
  secrets: Schemas.ComponentSecret[] = [],
  values: ComponentProps<typeof MainInputs>["values"] = {},
) =>
  renderToStaticMarkup(
    createElement(
      QueryClientProvider,
      { client: new QueryClient() },
      createElement(form, {
        fields: fields(shown, secrets),
        values,
        checked,
        onChange: () => undefined,
      }),
    ),
  )

const render = (...args: Parameters<typeof draw> extends [unknown, ...infer Rest] ? Rest : never) =>
  draw(MainInputs, ...args)
const renderOther = (...args: Parameters<typeof render>) => draw(OtherInputs, ...args)

describe("The form of a release with inputs", () => {
  test("shows each input by its label, with the value the cluster holds", () => {
    const html = render(release({ layer: { persistence: { defaultClass: true } } }))
    expect(html).toContain("Label of defaultClass")
    expect(html).toContain('aria-checked="true"')
    expect(html).toContain('placeholder="1"')
    expect(render(release({}))).toContain('aria-checked="false"')
  })

  test("says a refused value once, at its field, and the other problems at the editor", () => {
    const refused = release({
      layer: { csi: { replicas: 0 } },
      problems: [
        refusal("csi.replicas", "it is below the minimum"),
        refusal("other", "is refused"),
      ],
    })
    expect(render(refused, true)).toContain("Enter a whole number")
    const other = renderOther(refused, true)
    expect(other).not.toContain("it is below the minimum")
    expect(other).toContain("other: is refused")
  })

  test("knows a problem that only the other settings show", () => {
    const other = release({ problems: [refusal("other", "is refused")] })
    expect(isOtherRefused(fields(other), {})).toBe(true)
    const atField = release({
      layer: { csi: { replicas: 0 } },
      problems: [refusal("csi.replicas", "it is below the minimum")],
    })
    expect(isOtherRefused(fields(atField), {})).toBe(false)
  })

  test("says at its field why the server refuses a value that fits, until the value changes", () => {
    const held = release({
      layer: { csi: { replicas: 3 } },
      problems: [
        {
          ...refusal("csi.replicas", "is refused"),
          summary: { key: "problem.summary.diskShrinks", params: { size: "10Gi" } },
        },
      ],
    })
    expect(render(held, true)).toContain("The disk is 10 GiB")
    expect(renderOther(held, true)).not.toContain("10 GiB")
    const changed = { longhorn: { releases: { longhorn: { csi: { replicas: 4 } } } } }
    expect(draw(MainInputs, held, true, [], changed)).not.toContain("10 GiB")
  })

  test("says at the switch that the editor holds no boolean", () => {
    const html = render(
      release({
        layer: { persistence: { defaultClass: "yes" } },
        problems: [refusal("persistence.defaultClass", "it is not of the type Boolean")],
      }),
      true,
    )
    expect(html).toContain("must be true or false")
    expect(html).not.toContain("it is not of the type")
  })

  test("offers the default again only for a value that differs from it", () => {
    expect(render(release({}))).not.toContain("Use the default")
    expect(render(release({ layer: { csi: { replicas: 3 } } }))).toContain("Use the default")
  })

  test("asks only for missing Secret keys and masks them", () => {
    const token: Schemas.ComponentSecret = {
      component: "longhorn",
      key: "ns/auth/token",
      input: "token",
      state: "missing",
    }
    const html = render(release({}), false, [token])
    expect(html).toContain("Label of token")
    expect(html).toContain('type="password"')
    expect(renderOther(release({}), false, [token])).not.toContain("Label of token")
  })

  test("puts a stored key under the other settings, where a person can replace it", () => {
    const token: Schemas.ComponentSecret = {
      component: "longhorn",
      key: "ns/auth/token",
      input: "token",
      state: "kept",
    }
    expect(render(release({}), false, [token])).not.toContain("Label of token")
    const other = renderOther(release({}), true, [token])
    expect(other).toContain("Label of token")
    expect(other).toContain('type="password"')
    expect(other).toContain("Paste a new value to replace it.")
    expect(other).not.toContain('aria-invalid="true"')
  })

  test("shows SeaweedFS watching only its own namespace without broadening access", () => {
    const held = release({
      component: "seaweedfs-operator",
      release: "seaweedfs-operator",
      patches: { watchNamespaces: [{ path: ["watchNamespaces"], value: "$value" }] },
      layer: { rbac: { clusterWide: false }, watchNamespaces: [] },
    })
    expect(render(held)).toContain(">seaweedfs-operator<")
    expect(render({ ...held, layer: { rbac: { clusterWide: false } } })).toContain(
      ">seaweedfs-operator<",
    )
    expect(render({ ...held, layer: { rbac: { clusterWide: true } } })).not.toContain(
      ">seaweedfs-operator<",
    )
    expect(
      render({ ...held, layer: { rbac: { clusterWide: false }, watchNamespaces: ["shop"] } }),
    ).toContain(">shop<")
  })

  test("shows the Velero upgrade warning before editing, even without a field", () => {
    const held = release({
      component: "velero",
      release: "velero",
      patches: {},
      problems: [
        {
          ...refusal("configuration.backupStorageLocation", "fallback"),
          summary: { key: "problem.summary.veleroLocation", params: {} },
        },
      ],
    })
    expect(render(held)).toContain("this update would stop your backups")
    expect(render(held)).toContain(
      'href="https://oss.zeabur.com/docs/zeabur/upgrade/catalog-v4/#velero"',
    )
    expect(isOtherRefused(fields(held), {})).toBe(false)
  })

  test("links to the steps that keep the AI builder", () => {
    const held = release({
      component: "zeabur-builder",
      release: "builder",
      patches: {},
      problems: [
        {
          ...refusal("agent.enabled", "fallback"),
          summary: { key: "problem.summary.builderAgent", params: {} },
        },
      ],
    })
    expect(render(held)).toContain(
      'href="https://oss.zeabur.com/docs/builder/operations/upgrade-ai-builder/"',
    )
  })

  test("shows a generated address as text", () => {
    const html = render(
      release({
        component: "zeabur-builder",
        release: "zot",
        patches: {},
        layer: { service: { clusterIP: "10.43.0.7" } },
        generated: ["service.clusterIP"],
      }),
    )
    expect(html).toContain(">10.43.0.7</code>")
    expect(html).not.toContain("<input")
  })

  test("shows a list as lines, from the first place that has a value, and names a bad line", () => {
    const shown = (items: string[]) =>
      render(
        release({
          catalog: { web: { proxies: [] }, websecure: { proxies: [] } },
          layer: { websecure: { proxies: items } },
          patches: {
            proxies: ["web", "websecure"].map((k) => ({ path: [k, "proxies"], value: "$value" })),
          },
        }),
        true,
      )
    expect(shown(["10.0.0.1", "10.0.0.2"])).toContain("10.0.0.1\n10.0.0.2</textarea>")
    expect(shown(["10.0.0.1"])).not.toContain("not in the right format")
    expect(shown(["10.0.0.1", "abc"])).toContain("“abc” isn&#x27;t in the right format.")
  })
})
