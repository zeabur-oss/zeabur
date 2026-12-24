import { describe, expect, test } from "bun:test"

import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import type { Schemas } from "@/api/client"
import { fieldsOf, InputsForm } from "@/components/component-inputs"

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

const secret = (key: string, required: boolean): Schemas.ComponentSecret => ({
  component: "longhorn",
  key: `keys/${key}`,
  description: `About ${key}.`,
  locales: {},
  required,
  generated: false,
  state: required ? "missing" : "empty",
})

const render = (
  shown: Schemas.ComponentRelease,
  checked = false,
  secrets: Schemas.ComponentSecret[] = [],
) =>
  renderToStaticMarkup(
    createElement(
      QueryClientProvider,
      { client: new QueryClient() },
      createElement(InputsForm, {
        fields: { releases: [shown], secrets },
        values: {},
        checked,
        onChange: () => undefined,
      }),
    ),
  )

describe("The form of a release with inputs", () => {
  test("shows each input by its label, with the value the cluster holds", () => {
    const html = render(release({ layer: { persistence: { defaultClass: true } } }))
    expect(html).toContain("Label of defaultClass")
    expect(html).toContain('aria-checked="true"')
    expect(html).toContain('value="1"')
    expect(render(release({}))).toContain('aria-checked="false"')
  })

  test("draws no field from the settings when it has inputs", () => {
    const schema = { properties: { other: { type: "boolean", description: "A setting." } } }
    expect(render(release({ schema }))).not.toContain("A setting.")
    expect(render(release({ schema, inputs: [] }))).toContain("A setting.")
  })

  test("says a refused value once, at its field, and the other problems at the editor", () => {
    const html = render(
      release({
        layer: { csi: { replicas: 0 } },
        problems: ["csi.replicas: it is below the minimum", "other: is refused"],
      }),
      true,
    )
    expect(html).toContain("Enter a whole number")
    expect(html).not.toContain("it is below the minimum")
    expect(html).toContain("other: is refused")
  })

  test("says at the switch that the editor holds no boolean", () => {
    const html = render(
      release({
        layer: { persistence: { defaultClass: "yes" } },
        problems: ["persistence.defaultClass: it is not of the type Boolean"],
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

  test("folds the YAML away, unless it is all there is to set or holds a problem", () => {
    const yaml = "Other settings (YAML)"
    expect(render(release({}))).not.toContain(yaml)
    expect(render(release({ inputs: [] }))).toContain(yaml)
    expect(render(release({ problems: ["other: is refused"] }), true)).toContain(yaml)
  })

  test("asks for a required key first, and folds the optional ones away", () => {
    const html = render(release({}), false, [secret("token", true), secret("ca.crt", false)])
    expect(html).toContain("About token.")
    expect(html).not.toContain("About ca.crt.")
  })

  test("asks to fill in only what is missing, not a refused value", () => {
    const ask = "Fill in"
    expect(render(release({}), false, [secret("token", true)])).toContain(ask)
    expect(render(release({ problems: ["csi.replicas: is refused"] }), true)).not.toContain(ask)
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
    expect(shown(["10.0.0.1", "abc"])).toContain("“abc” is not in the right format.")
  })

  test("gives the plan's own arrays, so a render of the same plan changes nothing", () => {
    const plan = { releases: [release({})], secrets: [secret("token", true)] }
    expect(fieldsOf(plan).releases).toBe(plan.releases)
    expect(fieldsOf(plan).secrets).toBe(plan.secrets)
  })
})
