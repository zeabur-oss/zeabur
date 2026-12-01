import { describe, expect, test } from "bun:test"
import { readdirSync, readFileSync } from "node:fs"
import { resolve } from "node:path"

import {
  deployProblems,
  filterTemplates,
  generate,
  generateAll,
  inputProblem,
  inputWords,
  licenseNames,
  listed,
  riskWords,
  startValues,
  summaryWords,
  taglineWords,
  templateChanges,
  type AppTemplate,
  type TemplateInput,
} from "@/model/app-templates"
import { present } from "@/test/present"

/** The catalog's templates; the Nix dev shell sets the directory. */
const templates = resolve(process.env.ZEABUR_CATALOG ?? "", "templates")

interface CatalogInput {
  name: string
  generate?: { type: string; bytes?: number; encoding?: "base64url" | "hex" }
  validation?: { pattern?: string }
}

const catalogInputs = readdirSync(templates).flatMap((id) => {
  const file = Bun.YAML.parse(readFileSync(resolve(templates, id, "template.yaml"), "utf8")) as {
    inputs?: CatalogInput[]
  }
  return (file.inputs ?? []).map((input) => ({ template: id, input }))
})

/** The words cases of the catalog's `conformance/template/`; the Nix dev shell sets the directory. */
const cases = resolve(process.env.ZEABUR_CATALOG ?? "", "conformance/template")

type Words = { label: string; description: string }
type Risk = { risk: string; mitigation: string }

interface WordsCase {
  language: string
  template: {
    security?: {
      summary: string
      locales?: Record<string, { summary: string }>
      risks?: (Risk & { locales: Record<string, Risk> })[]
    }
    inputs?: (Words & { name: string; locales: Record<string, Words> })[]
  }
  want: { summary?: string; risks?: Risk[]; inputs?: Record<string, Words> }
}

const words = () =>
  readdirSync(cases)
    .map((file) => [file, Bun.YAML.parse(readFileSync(resolve(cases, file), "utf8"))] as const)
    .filter((entry): entry is readonly [string, WordsCase] => "language" in (entry[1] as object))

const input = (patch: Partial<TemplateInput> & { name: string }): TemplateInput => ({
  description: "",
  pattern: ".*",
  required: false,
  ...patch,
})

const password = (name: string, secret: string, key: string) =>
  input({
    name,
    pattern: "^[A-Za-z0-9_-]{43}$",
    generate: { bytes: 32, encoding: "base64url" },
    secret: { name: secret, key },
  })

const template = (patch: Partial<AppTemplate>): AppTemplate => ({
  id: "miniflux",
  name: "Miniflux",
  tagline: "An RSS reader.",
  license: "Apache-2.0",
  homepage: "https://miniflux.app/",
  version: "2.2.0",
  revision: "r1",
  labels: { "app.kubernetes.io/instance": "miniflux" },
  requires: [],
  services: [],
  requests: { cpuMillicores: 150, memoryBytes: 320 * 2 ** 20 },
  inputs: [],
  summary: "",
  risks: [],
  needsDomain: false,
  needsClusterIssuer: false,
  ...patch,
})

const shownWords = (c: WordsCase) => {
  const security = c.template.security
  const shown = template({
    summary: security?.summary ?? "",
    summaryLocales: Object.fromEntries(
      Object.entries(security?.locales ?? {}).map(([lang, l]) => [lang, l.summary]),
    ),
    risks: security?.risks ?? [],
    inputs: (c.template.inputs ?? []).map((i) => input(i)),
  })
  return {
    summary: summaryWords(shown, c.language)?.text,
    risks: shown.risks.map((r) => {
      const { risk, mitigation } = riskWords(r, c.language)
      return { risk, mitigation }
    }),
    inputs: Object.fromEntries(shown.inputs.map((i) => [i.name, inputWords(i, c.language)])),
  }
}

describe("app templates", () => {
  test("a generated value matches its input's pattern in every template", () => {
    const generated = catalogInputs.flatMap(({ template, input }) => {
      if (input.generate?.type !== "random") return []
      const name = `${template}.${input.name}`
      const generate = {
        bytes: present(input.generate.bytes, `${name} bytes`),
        encoding: present(input.generate.encoding, `${name} encoding`),
      }
      return [{ template, input, generate }]
    })
    expect(generated.length).toBeGreaterThan(0)
    const refused = generated
      .filter(({ input, generate: how }) => {
        const value = generate(how)
        return !new RegExp(input.validation?.pattern ?? "").test(value)
      })
      .map(({ template, input }) => `${template}.${input.name}`)
    expect(refused).toEqual([])
  })

  test("hex is two digits a byte and base64url has no padding", () => {
    expect(generate({ bytes: 16, encoding: "hex" })).toMatch(/^[0-9a-f]{32}$/)
    expect(generate({ bytes: 32, encoding: "base64url" })).toMatch(/^[A-Za-z0-9_-]{43}$/)
  })

  test("a value is checked against the whole pattern, and an empty one only when required", () => {
    const cidr = input({
      name: "storageCidr",
      required: true,
      pattern: "([0-9]{1,3}\\.){3}[0-9]{1,3}/([0-9]|[12][0-9]|3[0-2])",
    })
    expect(inputProblem(cidr, "")).toBe("empty")
    expect(inputProblem(cidr, "10.0.0.1")).toBe("invalid")
    expect(inputProblem(cidr, "x10.0.0.1/32")).toBe("invalid")
    expect(inputProblem(cidr, "10.0.0.1/32")).toBeUndefined()
    expect(inputProblem({ ...cidr, required: false }, "")).toBeUndefined()
  })

  test("a missing component, a missing issuer, the domain or an input stops the deploy", () => {
    const email = input({ name: "adminEmail", required: true })
    const ready = template({
      needsDomain: true,
      needsClusterIssuer: true,
      inputs: [email],
    })
    const filled = { adminEmail: "me@example.com" }
    expect(deployProblems(ready, filled, "rss.example.com", "letsencrypt").blocked).toBe(false)
    expect(deployProblems(ready, filled, "rss.example.com", null).blocked).toBe(true)
    expect(deployProblems(ready, filled, "", "letsencrypt")).toMatchObject({
      domain: "empty",
      blocked: true,
    })
    expect(
      deployProblems(ready, { adminEmail: "" }, "rss.example.com", "letsencrypt"),
    ).toMatchObject({ inputs: { adminEmail: "empty" }, blocked: true })
    const absent = template({
      requires: [
        {
          capability: "databases",
          component: "cloudnative-pg",
          name: "CloudNativePG",
          state: "missing",
        },
      ],
    })
    expect(deployProblems(absent, {}, "", null).blocked).toBe(true)
    expect(deployProblems(template({}), {}, "", null).blocked).toBe(false)
  })

  test("words are shown as the catalog's cases want", () => {
    const cases = words()
    expect(cases).not.toBeEmpty()
    for (const [file, c] of cases) {
      expect({ file, ...shownWords(c) }).toEqual({
        file,
        summary: c.want.summary,
        risks: c.want.risks ?? [],
        inputs: c.want.inputs ?? {},
      })
    }
  })

  test("an input without a label is shown by its name, and an empty summary not at all", () => {
    expect(inputWords(input({ name: "token" }), "en").label).toBe("token")
    expect(summaryWords(template({ summary: "" }), "en")).toBeUndefined()
  })

  test("a template's tagline is shown in the reader's language, else in English", () => {
    const ghost = template({ tagline: "A blog.", taglineLocales: { "zh-TW": "部落格。" } })
    expect(taglineWords(ghost, "zh-TW")).toBe("部落格。")
    expect(taglineWords(ghost, "zh-CN")).toBe("A blog.")
  })

  test("the form starts with every shown input empty", () => {
    const email = input({ name: "adminEmail", label: "Admin email" })
    expect(startValues(template({ inputs: [email] }))).toEqual({ adminEmail: "" })
  })

  test("generated values sharing a Secret go in one create, before the template", () => {
    const wordpress = template({
      id: "wordpress",
      needsDomain: true,
      inputs: [
        password("databasePassword", "wordpress-secrets", "database-password"),
        password("adminPassword", "wordpress-secrets", "admin-password"),
        password("apiKey", "api-secrets", "key"),
        input({ name: "adminEmail", required: true }),
        input({ name: "storageCidr" }),
      ],
    })
    const generated = generateAll(wordpress)
    const changes = templateChanges(
      wordpress,
      { adminEmail: "me@example.com", storageCidr: "" },
      generated,
      "blog.example.com",
    )
    expect<unknown>(changes).toEqual([
      {
        op: "create",
        object: {
          apiVersion: "v1",
          kind: "Secret",
          metadata: { name: "wordpress-secrets", labels: wordpress.labels },
          type: "Opaque",
          stringData: {
            "database-password": generated.databasePassword,
            "admin-password": generated.adminPassword,
          },
        },
      },
      {
        op: "create",
        object: {
          apiVersion: "v1",
          kind: "Secret",
          metadata: { name: "api-secrets", labels: wordpress.labels },
          type: "Opaque",
          stringData: { key: generated.apiKey },
        },
      },
      {
        op: "template",
        template: "wordpress",
        revision: "r1",
        inputs: { adminEmail: "me@example.com" },
        domain: "blog.example.com",
      },
    ])
  })

  test("a template that routes no domain is sent without one", () => {
    const changes = templateChanges(template({ needsDomain: false }), {}, {}, "x.example.com")
    expect<unknown>(changes).toEqual([
      { op: "template", template: "miniflux", revision: "r1", inputs: {} },
    ])
  })

  test("the list leaves out the page server and filters by name or tagline", () => {
    const items = [
      template({ id: "umami", name: "Umami", tagline: "Web analytics" }),
      template({ id: "error-pages", name: "Error pages" }),
      template({ id: "ghost", name: "Ghost", tagline: "Publishing" }),
    ]
    expect(listed(items).map((t) => t.id)).toEqual(["ghost", "umami"])
    expect(filterTemplates(listed(items), "ANALYTICS", "en").map((t) => t.id)).toEqual(["umami"])
  })
})

describe("licenseNames", () => {
  test("names the SPDX ids and the LicenseRef- ids in words", () => {
    expect(
      licenseNames("LicenseRef-n8n-sustainable-use AND PostgreSQL AND Apache-2.0"),
    ).toMatchObject({ names: ["n8n Sustainable Use", "PostgreSQL", "Apache 2.0"], joined: "and" })
  })

  test("keeps a choice and an exception", () => {
    expect(licenseNames("(MIT OR GPL-3.0-or-later)")).toMatchObject({
      names: ["MIT", "GPL 3.0 or later"],
      joined: "or",
    })
    expect(licenseNames("GPL-2.0-only WITH Classpath-exception-2.0").names).toStrictEqual([
      "GPL 2.0 with Classpath-exception-2.0",
    ])
  })

  test("a mix of AND and OR keeps the expression", () => {
    const mixed = licenseNames("MIT AND (Apache-2.0 OR GPL-3.0-only)")
    expect(mixed.joined).toBe("mixed")
    expect(mixed.text).toBe("MIT AND (Apache 2.0 OR GPL 3.0)")
  })
})
