import { describe, expect, test } from "bun:test"
import { readdirSync, readFileSync } from "node:fs"
import { resolve } from "node:path"

import type { Schemas } from "@/api/client"
import {
  changedFields,
  deployedValues,
  deployProblems,
  filterTemplates,
  generatedSecrets,
  groupWords,
  inputBlocks,
  inputProblem,
  inputWords,
  licenseNames,
  listed,
  riskWords,
  startValues,
  summaryWords,
  taglineWords,
  takingFields,
  templateChanges,
  upgradeChanges,
  type AppTemplate,
  type TemplateInput,
} from "@/model/app-templates"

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
  schema: { type: "string" },
  required: false,
  ...patch,
})

const password = (name: string, secret: string, key: string) =>
  input({
    name,
    schema: { type: "string", pattern: "^[A-Za-z0-9_-]{43}$" },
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
  requests: { cpu: "150m", memory: "320Mi" },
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
  test("a value is checked against its schema, and an empty one only when required", () => {
    const cidr = input({
      name: "storageCidr",
      required: true,
      schema: {
        type: "string",
        pattern: "^([0-9]{1,3}\\.){3}[0-9]{1,3}/([0-9]|[12][0-9]|3[0-2])$",
      },
    })
    expect(inputProblem(cidr, "")).toBe("empty")
    expect(inputProblem(cidr, "10.0.0.1")).toBe("invalid")
    expect(inputProblem(cidr, "x10.0.0.1/32")).toBe("invalid")
    expect(inputProblem(cidr, "10.0.0.1/32")).toBeUndefined()
    expect(inputProblem({ ...cidr, required: false }, "")).toBeUndefined()

    const contains = input({
      name: "tag",
      schema: { type: "string", pattern: "[a-z]", maxLength: 3 },
    })
    expect(inputProblem(contains, "1a1")).toBeUndefined()
    expect(inputProblem(contains, "1a11")).toBe("invalid")

    const members = input({ name: "members", schema: { type: "integer", minimum: 1, maximum: 5 } })
    expect(inputProblem(members, "3")).toBeUndefined()
    expect(inputProblem(members, "6")).toBe("invalid")
    expect(inputProblem(members, "2.5")).toBe("invalid")

    const version = input({ name: "version", schema: { type: "integer", enum: [16, 17, 18] } })
    expect(inputProblem(version, "17")).toBeUndefined()
    expect(inputProblem(version, "15")).toBe("invalid")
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

  test("the form shows the inputs without a group, then each group, required first", () => {
    const email = {
      name: "email",
      label: "Email",
      description: "The SMTP server.",
      locales: { "zh-TW": { label: "寄信", description: "SMTP 伺服器。" } },
    }
    const groups = [
      { name: "resources", label: "Resources", description: "CPU and memory." },
      email,
      { name: "unused", label: "Unused", description: "Only a generated input." },
    ]
    const shown = template({
      groups,
      inputs: [
        input({ name: "smtpPort", group: "email" }),
        input({ name: "smtpHost", group: "email", required: true }),
        input({ name: "memory", group: "resources" }),
        input({ name: "title" }),
        input({ name: "ownerEmail", required: true }),
        { ...password("key", "s", "k"), group: "unused" },
      ],
    })
    const blocks = inputBlocks(shown).map((b) => [b.group?.name, b.inputs.map((i) => i.name)])
    expect(blocks).toEqual([
      [undefined, ["ownerEmail", "title"]],
      ["resources", ["memory"]],
      ["email", ["smtpHost", "smtpPort"]],
    ])
    expect(groupWords(email, "zh-TW")).toEqual({ label: "寄信", description: "SMTP 伺服器。" })
    expect(groupWords(email, "zh-CN").label).toBe("Email")
  })

  test("a template without groups is one block in the catalog's order, required first", () => {
    const shown = template({
      inputs: [input({ name: "a" }), input({ name: "b", required: true }), input({ name: "c" })],
    })
    const blocks = inputBlocks(shown).map((b) => [b.group, b.inputs.map((i) => i.name)])
    expect(blocks).toEqual([[undefined, ["b", "a", "c"]]])
  })

  test("the form starts with every shown input empty", () => {
    const email = input({ name: "adminEmail", label: "Admin email" })
    expect(startValues(template({ inputs: [email] }))).toEqual({ adminEmail: "" })
  })

  test("a deploy sends the template with the given inputs, and no generated value", () => {
    const wordpress = template({
      id: "wordpress",
      needsDomain: true,
      inputs: [
        password("adminPassword", "wordpress-secrets", "admin-password"),
        input({ name: "adminEmail", required: true }),
        input({ name: "storageCidr" }),
      ],
    })
    const changes = templateChanges(
      wordpress,
      { adminEmail: "me@example.com", storageCidr: "" },
      "blog.example.com",
    )
    expect<unknown>(changes).toEqual([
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
    const changes = templateChanges(template({ needsDomain: false }), {}, "x.example.com")
    expect<unknown>(changes).toEqual([
      { op: "template", template: "miniflux", revision: "r1", inputs: {} },
    ])
  })

  test("an upgrade starts from what the install was given and sends the new revision", () => {
    const miniflux = template({ inputs: [input({ name: "adminEmail" })] })
    const values = deployedValues(miniflux, {
      template: "miniflux",
      instance: "miniflux",
      revision: "r0",
      inputs: { adminEmail: "me@example.com" },
    })
    expect<unknown>(upgradeChanges(miniflux, values)).toEqual([
      {
        op: "upgradeTemplate",
        template: "miniflux",
        revision: "r1",
        inputs: { adminEmail: "me@example.com" },
      },
    ])
  })

  test("an upgrade takes the template's value for exactly the chosen fields", () => {
    const conflict = (field: string) => ({ field, manager: "kubectl", controller: false })
    const object: Schemas.PlannedObject = {
      target: {
        apiVersion: "apps/v1",
        kind: "Deployment",
        name: "miniflux",
        plural: "deployments",
      },
      write: { type: "apply", body: {}, take: [".spec.replicas"] },
      changes: [],
      owners: [],
      conflicts: [conflict(".spec.replicas"), conflict(".spec.paused")],
    }
    const fields = changedFields([object])
    expect(fields.filter((f) => f.taken).map((f) => f.conflict.field)).toEqual([".spec.replicas"])

    const changes = upgradeChanges(template({}), {})
    const paused = fields.filter((f) => f.conflict.field === ".spec.paused")
    expect<unknown>(takingFields(changes, paused)[0]).toMatchObject({
      take: [{ kind: "Deployment", name: "miniflux", fields: [".spec.paused"] }],
    })
    expect(takingFields(changes, [])[0]).not.toHaveProperty("take")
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

describe("generatedSecrets", () => {
  test("names the Secrets the plan generates values in, as the server named them", () => {
    const planned = (kind: string, name: string, fills: Schemas.Fill[]) =>
      ({
        target: { apiVersion: "v1", kind, name, plural: `${kind.toLowerCase()}s` },
        changes: [],
        owners: [],
        fills,
        write: { type: "create", body: {} },
      }) as Schemas.PlannedObject
    const random: Schemas.Fill = {
      type: "random",
      values: { password: { bytes: 32, encoding: "base64url" } },
    }
    expect(
      generatedSecrets([
        planned("Secret", "cache-auth", [random]),
        planned("Secret", "settings", []),
        planned("Dragonfly", "cache", []),
      ]),
    ).toEqual(["cache-auth"])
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
