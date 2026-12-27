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

const input = (
  name: string,
  path: string[],
  schema: Schemas.InputSchema,
  required = false,
): Schemas.ReleaseInput => ({
  paths: [path],
  input: { name, label: `Label of ${name}`, description: `About ${name}.`, required, schema },
})

const release = (patch: Partial<Schemas.ComponentRelease>): Schemas.ComponentRelease => ({
  component: "longhorn",
  release: "longhorn",
  settingsVersion: null,
  inline: false,
  schema: {},
  catalog: { persistence: { defaultClass: false }, csi: { replicas: 1 } },
  layer: {},
  inputs: [
    input("defaultClass", ["persistence", "defaultClass"], { type: "boolean", default: false }),
    input("replicas", ["csi", "replicas"], { type: "integer", minimum: 1, default: 1 }),
  ],
  generated: [],
  write: false,
  problems: [],
  ...patch,
})

test("a suggestion keeps other choices and never replaces a saved value", () => {
  const draft = (layer: Schemas.ComponentRelease["layer"]) =>
    suggestedDraft({ releases: [release({ layer })], secrets: [] }, "longhorn", "replicas", 2)
  expect(draft({ csi: { replicas: 1 } })).toEqual({})
  expect(draft({ csi: { enabled: true } })).toEqual({
    longhorn: { releases: { longhorn: { csi: { enabled: true, replicas: 2 } } } },
  })
})

test("only edits survive a refresh, including a cleared value and a list", () => {
  const fields = (layer: Schemas.ComponentRelease["layer"]) => ({
    releases: [release({ layer })],
    secrets: [],
  })
  const base = fields({ csi: { replicas: 1, old: true }, labels: ["a"], untouched: 1 })
  const current = fields({ csi: { replicas: 3, old: true, added: 4 }, labels: ["c"], untouched: 3 })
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

const secret = (key: string, required: boolean): Schemas.ComponentSecret => ({
  component: "longhorn",
  key: `keys/${key}`,
  description: `About ${key}.`,
  locales: {},
  required,
  generated: false,
  state: required ? "missing" : "empty",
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
        fields: { releases: [shown], secrets },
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
    expect(html).toContain('value="1"')
    expect(render(release({}))).toContain('aria-checked="false"')
  })

  test("draws the chart's own settings with the others, each value once", () => {
    const schema = {
      properties: {
        csi: { properties: { replicas: { type: "integer", description: "The same value." } } },
        speed: { type: "integer", minimum: 1, description: "A setting." },
      },
    }
    const shown = release({ schema, catalog: { speed: 7 }, layer: { speed: 0 } })
    expect(render(shown)).not.toContain("A setting.")
    const other = renderOther(shown, true)
    expect(other).toContain("A setting.")
    expect(other).not.toContain("The same value.")
    expect(other).toContain("Enter a whole number")
    expect(renderOther(release({ schema, inline: true }))).not.toContain("A setting.")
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
    expect(isOtherRefused({ releases: [other], secrets: [] }, {})).toBe(true)
    const atField = release({
      layer: { csi: { replicas: 0 } },
      problems: [refusal("csi.replicas", "it is below the minimum")],
    })
    expect(isOtherRefused({ releases: [atField], secrets: [] }, {})).toBe(false)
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

  test("keeps the memory limit, the optional keys and the YAML with the other settings", () => {
    const shown = release({
      inputs: [
        input("retention", ["retention"], { type: "string", default: "14d" }),
        input("memoryLimit", ["memory"], { type: "string", default: "768Mi" }),
      ],
      catalog: { retention: "14d", memory: "768Mi" },
    })
    const secrets = [secret("token", true), secret("ca.crt", false)]
    const main = render(shown, false, secrets)
    expect(main).toContain("Label of retention")
    expect(main).toContain("About token.")
    expect(main).not.toMatch(/Label of memoryLimit|About ca\.crt|\(YAML\)/)
    const other = renderOther(shown, false, secrets)
    expect(other).toContain("Label of memoryLimit")
    expect(other).toContain("About ca.crt.")
    expect(other).toContain("(YAML)")
    expect(other).not.toMatch(/Label of retention|About token/)
  })

  test("names a secret by its label, else by its key", () => {
    const token = secret("token", true)
    expect(render(release({}), false, [token])).toContain(">token<")
    const named = render(release({}), false, [{ ...token, label: "OAuth client secret" }])
    expect(named).toContain("OAuth client secret")
    expect(named).not.toContain(">token<")
  })

  test("shows a list as lines, from the first place that has a value, and names a bad line", () => {
    const schema: Schemas.InputSchema = {
      type: "array",
      items: { type: "string", pattern: "^[0-9.]+$" },
      default: [],
    }
    const proxies = {
      ...input("proxies", [], schema),
      paths: [
        ["web", "proxies"],
        ["websecure", "proxies"],
      ],
    }
    const shown = (items: string[]) =>
      render(
        release({
          catalog: { web: { proxies: [] }, websecure: { proxies: [] } },
          layer: { websecure: { proxies: items } },
          inputs: [proxies],
        }),
        true,
      )
    expect(shown(["10.0.0.1", "10.0.0.2"])).toContain("10.0.0.1\n10.0.0.2</textarea>")
    expect(shown(["10.0.0.1"])).not.toContain("not in the right format")
    expect(shown(["10.0.0.1", "abc"])).toContain("“abc” isn&#x27;t in the right format.")
  })
})
