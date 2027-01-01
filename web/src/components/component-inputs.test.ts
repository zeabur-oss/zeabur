import { describe, expect, test } from "bun:test"

import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { type ComponentProps, createElement } from "react"
import { renderToStaticMarkup } from "react-dom/server"

import type { Schemas } from "@/api/client"
import { storageQuery } from "@/api/queries/storage"
import {
  isOtherRefused,
  keepEdits,
  MainInputs,
  OtherInputs,
  suggestedDraft,
} from "@/components/component-inputs"
import { componentInputs } from "@/model/inputs"

const input = (name: string, schema: Schemas.InputSchema): Schemas.TemplateInput => ({
  name,
  label: "Label of " + name,
  description: "About " + name + ".",
  required: false,
  schema,
})

const generated = {
  ...input("token", { type: "string" }),
  secret: { name: "auth", key: "token" },
  generate: { bytes: 16, encoding: "hex" as const },
}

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
        input("memoryLimit", { type: "string", default: "1Gi" }),
        input("storageClass", { type: "string" }),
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

test("keeping edited SeaweedFS namespaces restores scoped RBAC and keeps the latest replicas", () => {
  const id = "seaweedfs-operator"
  const held = (watchNamespaces: string[], clusterWide: boolean, replicas: number) =>
    fields(
      release({
        component: id,
        release: id,
        layer: { watchNamespaces, rbac: { clusterWide }, replicas },
        patches: {
          watchNamespaces: [
            { path: ["watchNamespaces"], value: "$value" },
            { path: ["rbac", "clusterWide"], value: false },
          ],
          replicas: [{ path: ["replicas"], value: "$value" }],
        },
      }),
    )
  const base = held(["shop"], false, 1)
  const current = held([], true, 3)
  const layer = { watchNamespaces: ["blog"], rbac: { clusterWide: false }, replicas: 1 }
  const draft = { [id]: { releases: { [id]: layer } } }
  expect(keepEdits(base, draft, current)).toEqual({
    [id]: { releases: { [id]: { ...layer, replicas: 3 } } },
  })
})

const refusal = (at: string, what: string): Schemas.ReleaseProblem => ({
  at,
  detail: `${at}: ${what}`,
})

const draw = (
  form: typeof MainInputs | typeof OtherInputs,
  plan: ComponentProps<typeof MainInputs>["fields"],
  props: Partial<Pick<ComponentProps<typeof MainInputs>, "checked" | "values" | "focus">> = {},
  client = new QueryClient(),
) =>
  renderToStaticMarkup(
    createElement(
      QueryClientProvider,
      { client },
      createElement(form, {
        fields: plan,
        values: {},
        checked: false,
        ...props,
        onChange: () => undefined,
      }),
    ),
  )

const render = (
  shown: Schemas.ComponentRelease,
  checked = false,
  secrets: Schemas.ComponentSecret[] = [],
) => draw(MainInputs, fields(shown, secrets), { checked })
const renderOther = (
  shown: Schemas.ComponentRelease,
  checked = false,
  secrets: Schemas.ComponentSecret[] = [],
) => draw(OtherInputs, fields(shown, secrets), { checked })

describe("The form of a release with inputs", () => {
  test("shows each input by its label, with the value the cluster holds", () => {
    const html = render(release({ layer: { persistence: { defaultClass: true } } }))
    expect(html).toContain("Label of defaultClass")
    expect(html).toContain('aria-checked="true"')
    expect(html).toContain('placeholder="1"')
    expect(html).not.toContain("Left empty, it becomes")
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
    expect(draw(MainInputs, fields(held), { checked: true, values: changed })).not.toContain(
      "10 GiB",
    )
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

  test("masks missing Secret keys", () => {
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

  test("keeps a stored key in the form and accepts a blank replacement", () => {
    const token: Schemas.ComponentSecret = {
      component: "longhorn",
      key: "ns/auth/token",
      input: "token",
      state: "kept",
    }
    const html = render(release({}), true, [token])
    expect(html).toContain("Label of token")
    expect(html).toMatch(/<input[^>]*type="password"[^>]*value=""/)
    expect(html).toContain("About token. Set at the last install. Paste a new value to replace it.")
    expect(html).not.toContain('aria-invalid="true"')
    expect(renderOther(release({}), true, [token])).not.toContain("Label of token")
  })

  test("explains generation only until the Secret is set", () => {
    const shown = (state: Schemas.InputState) =>
      draw(
        MainInputs,
        {
          forms: { longhorn: { inputs: [generated], groups: [] } },
          releases: [],
          secrets: [{ component: "longhorn", key: "ns/auth/token", input: "token", state }],
        },
        { checked: true, focus: "token" },
      )
    expect(shown("generated")).toContain(
      "About token. If you leave it blank, a random value is generated.",
    )
    expect(shown("kept")).toContain("Paste a new value to replace it.")
    expect(shown("kept")).not.toContain("random value")
  })

  test("offers known storage classes with their own hint and keeps an unknown one editable", () => {
    const shown = (isDefault: boolean, name = "") => {
      const client = new QueryClient()
      client.setQueryData(storageQuery("kube-system").queryKey, {
        id: "kube-system",
        claims: { items: [] },
        errors: [],
        newDiskSize: "1Gi",
        classes: {
          items: [
            {
              name: "local",
              kind: "local",
              default: isDefault,
              provisioner: "local",
              reclaimPolicy: "Delete",
              origin: { apiVersion: "storage.k8s.io/v1", kind: "StorageClass", name: "local" },
              allowExpansion: false,
              ignoresSize: true,
            },
          ],
        },
      })
      const plan = fields(
        release({
          layer: { class: name },
          patches: { storageClass: [{ path: ["class"], value: "$value" }] },
        }),
      )
      return draw(MainInputs, plan, { focus: isDefault ? "storageClass" : undefined }, client)
    }
    expect(shown(false)).toContain("The cluster has no default storage class.")
    expect(shown(false)).not.toMatch(/Optional|More settings/)
    const selected = shown(true)
    expect(selected).toContain("Optional")
    expect(selected).toContain("kept on one server")
    expect(selected).not.toContain("About storageClass.")
    expect(shown(true, "unknown")).toContain("About storageClass.")
  })

  test("opens More settings for a focused or refused memory limit", () => {
    const memory = release({ patches: { memoryLimit: [{ path: ["limit"], value: "$value" }] } })
    expect(render(release({}))).not.toContain("More settings")
    expect(render(memory)).toContain("More settings")
    expect(render(memory)).not.toContain("Label of memoryLimit")
    expect(draw(MainInputs, fields(memory), { focus: "memoryLimit" })).toContain(
      "Label of memoryLimit",
    )
    const problem = {
      ...refusal("limit", "refused"),
      summary: { key: "problem.summary.diskFixed", params: { size: "1Gi", storageClass: "local" } },
    }
    expect(render({ ...memory, problems: [problem] }, true)).toContain("Label of memoryLimit")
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

  test("keeps upgrade instructions out of the editor and the refused field", () => {
    const held = release({
      problems: [
        {
          ...refusal("csi.replicas", "fallback"),
          summary: { key: "problem.summary.veleroLocation", params: {} },
        },
      ],
    })
    expect(render(held, true)).not.toContain("this update would stop your backups")
    expect(isOtherRefused(fields(held), {})).toBe(false)
  })

  test("offers one Traefik proxy field only when both ports have the same effective list", () => {
    const shown = (web: string[], websecure?: string[]) =>
      render(
        release({
          component: "traefik",
          release: "traefik",
          catalog: { ports: { websecure: { proxies: ["10.0.0.1"] } } },
          layer: { ports: { web: { proxies: web }, websecure: { proxies: websecure } } },
          patches: {
            proxies: ["web", "websecure"].map((k) => ({
              path: ["ports", k, "proxies"],
              value: "$value",
            })),
          },
        }),
      )
    expect(shown(["10.0.0.1"], ["10.0.0.2"])).not.toContain("Label of proxies")
    expect(shown(["10.0.0.2"], ["10.0.0.2"])).toContain("Label of proxies")
    expect(shown(["10.0.0.2"])).not.toContain("Label of proxies")
    expect(shown(["10.0.0.1"])).toContain("Label of proxies")
  })

  test("shows a list as lines and names a bad line", () => {
    const shown = (items: string[]) =>
      render(
        release({
          catalog: { web: { proxies: items }, websecure: { proxies: [] } },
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

test("the main form keeps required fields and storage when the cluster has no default", () => {
  const memory = input("memoryLimit", { type: "string" })
  const storage = input("storageClass", { type: "string" })
  const retention = input("retention", { type: "string" })
  const inputs = [memory, storage, retention, generated]
  expect(componentInputs(inputs, true)).toEqual({
    main: [retention],
    more: [memory, storage, generated],
  })
  expect(componentInputs(inputs, false)).toEqual({
    main: [storage, retention],
    more: [memory, generated],
  })
  const required = inputs.map((i) => ({ ...i, required: true }))
  expect(componentInputs(required, true).main).toEqual(required)
})
