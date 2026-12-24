// Templates of Zeabur Catalog deployed into a project. The server renders a template's objects
// from a `template` change; the browser creates the Secrets of the values the template marks
// `generate: random` in the same plan, and Zeabur makes those values at apply.
import type { Schemas } from "@/api/client"
import { secretName } from "@/model/env-sources"
import { hostProblem } from "@/model/image-service"
import { inputProblem, type TemplateInput } from "@/model/inputs"

type Change = Schemas.Change
export type AppTemplate = Schemas.TemplateView
export type TemplateRisk = Schemas.TemplateRisk
export type TemplateGroup = Schemas.TemplateGroup

/** The page server of the error pages, which a domain's settings deploy. */
const ELSEWHERE = new Set(["error-pages"])

/** The templates "App template" lists, by name. */
export const listed = (items: readonly AppTemplate[]) =>
  items.filter((t) => !ELSEWHERE.has(t.id)).sort((a, b) => a.name.localeCompare(b.name))

/** Templates whose name, id or tagline holds `query`, ignoring case; those named by it first. */
export function filterTemplates(items: readonly AppTemplate[], query: string, locale: string) {
  const q = query.trim().toLowerCase()
  if (!q) return [...items]
  const holds = (text: string) => text.toLowerCase().includes(q)
  const named = (t: AppTemplate) => holds(t.name) || holds(t.id)
  return [
    ...items.filter(named),
    ...items.filter((t) => !named(t) && holds(taglineWords(t, locale))),
  ]
}

/** The components the template needs that the cluster does not serve. */
export const missing = (template: AppTemplate) =>
  template.requires.filter((r) => r.state === "missing")

/** The inputs a person sees, in the catalogue's order. */
const shownInputs = (template: AppTemplate) => template.inputs.filter((i) => !i.generate)

/** A block of the deploy form: a group of the template, or none for the first block. */
export type InputBlock = { group?: TemplateGroup; inputs: TemplateInput[] }

/**
 * The shown inputs in blocks: those without a group, then each group in the template's order.
 * Required inputs come first in each block. Empty blocks are left out.
 */
export function inputBlocks(template: AppTemplate): InputBlock[] {
  const inputs = shownInputs(template)
  const block = (group: string | undefined) =>
    inputs
      .filter((i) => (i.group ?? undefined) === group)
      .sort((a, b) => Number(b.required) - Number(a.required))
  const blocks = [
    { inputs: block(undefined) },
    ...(template.groups ?? []).map((group) => ({ group, inputs: block(group.name) })),
  ]
  return blocks.filter((b) => b.inputs.length > 0)
}

/** A group that a person can skip: every input has a default or may stay empty. */
export const isSkippable = (block: InputBlock) =>
  !!block.group && block.inputs.every((i) => !i.required)

/** A group's label and description in `locale`, else in English. */
export function groupWords(group: TemplateGroup, locale: string) {
  const local = group.locales?.[locale]
  return {
    label: local?.label ?? group.label,
    description: local?.description ?? group.description,
  }
}

/** Values to start the form with: all empty, but a required input that names a Secret starts
 * with a new Secret of the suggested name, and a switch with what it shows. */
export const startValues = (template: AppTemplate) =>
  Object.fromEntries(
    shownInputs(template).map((i) => [
      i.name,
      i.namesSecret && i.required ? suggestedSecretName(template, i) : unsetValue(i),
    ]),
  )

/** The value of an input nobody set. A required switch without a default shows off, so it is off. */
const unsetValue = ({ required, schema }: TemplateInput) =>
  required && schema.type === "boolean" && schema.default == null ? "false" : ""

/** A Secret of the project: its name and keys, never its values. */
export type ProjectSecret = Schemas.SecretKeys

/** The values of the new Secrets the form makes, by key, by the input that names each. */
export type NewSecrets = Record<string, Record<string, string>>

/** New Secrets to start the form with: one for each required input that names a Secret. */
export const startSecrets = (template: AppTemplate): NewSecrets =>
  Object.fromEntries(
    shownInputs(template)
      .filter((i) => i.namesSecret && i.required)
      .map((i) => [i.name, emptySecret(i)]),
  )

/** A new Secret for `input`, with each of its keys empty. */
export const emptySecret = (input: TemplateInput) =>
  Object.fromEntries((input.secretKeys ?? []).map((key) => [key, ""]))

/** The name offered for a new Secret of `input`: the template's id, then the input's name without
 * a trailing `Secret`, in lowercase words joined by `-` (`hermes-agent-provider`). */
export function suggestedSecretName(template: AppTemplate, input: TemplateInput) {
  const words = input.name.replace(/Secret$/, "").replace(/([a-z0-9])([A-Z])/g, "$1-$2")
  return `${template.id}-${words}`
    .toLowerCase()
    .replace(/[^a-z0-9-]+/g, "-")
    .replace(/-+/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, 63)
    .replace(/-$/, "")
}

/** The Secrets of the project `input` can name: those that hold each of its keys. */
export const heldSecrets = (input: TemplateInput, secrets: readonly ProjectSecret[]) =>
  secrets
    .filter((s) => (input.secretKeys ?? []).every((k) => s.keys.includes(k)))
    .map((s) => s.name)

/** What the application is, in `locale`, else in English. */
export const taglineWords = (template: AppTemplate, locale: string) =>
  template.taglineLocales?.[locale] ?? template.tagline

/** The security summary in `locale`, else in English; `undefined` when the template has none. */
export function summaryWords(template: AppTemplate, locale: string) {
  const text = template.summaryLocales?.[locale] ?? template.summary
  return text ? { text, english: !template.summaryLocales?.[locale] } : undefined
}

/** A risk and its mitigation in `locale`, else in English. */
export function riskWords(risk: TemplateRisk, locale: string) {
  const local = risk.locales?.[locale]
  return {
    risk: local?.risk ?? risk.risk,
    mitigation: local?.mitigation ?? risk.mitigation,
    english: !local,
  }
}

/** Why the name of a new Secret is refused: empty, not a name Kubernetes takes, or the name of a
 * Secret the project holds. */
export function newSecretProblem(
  name: string,
  secrets: readonly string[],
): "empty" | "invalid" | "taken" | undefined {
  if (name === "") return "empty"
  if (!secretName.test(name) || name.length > 253) return "invalid"
  return secrets.includes(name) ? "taken" : undefined
}

/** What stops the deploy: a component the cluster lacks, no issuer when the template needs one,
 * the domain, an input, or a key of a new Secret left empty. `secrets` names the project's
 * Secrets, which a new one must not take the name of. */
export function deployProblems(
  template: AppTemplate,
  values: Record<string, string>,
  host: string,
  issuer?: string | null,
  fresh: NewSecrets = {},
  secrets: readonly string[] = [],
  existing: readonly string[] = [],
) {
  const domain = template.needsDomain ? hostProblem(host) : undefined
  const inputs = Object.fromEntries(
    shownInputs(template).map((i) => {
      const value = values[i.name] ?? ""
      if (i.name === "name" && existing.length && !i.namesSecret) {
        if (!value) return [i.name, "empty" as const]
        if (existing.includes(value)) return [i.name, "taken" as const]
      }
      return [i.name, fresh[i.name] ? newSecretProblem(value, secrets) : inputProblem(i, value)]
    }),
  )
  const emptyKeys = Object.fromEntries(
    Object.entries(fresh).map(([name, keys]) => [
      name,
      Object.keys(keys).filter((key) => keys[key] === ""),
    ]),
  )
  const requirements = missing(template).length > 0 || (template.needsClusterIssuer && !issuer)
  const blocked =
    requirements ||
    domain !== undefined ||
    Object.values(inputs).some((p) => p !== undefined) ||
    Object.values(emptyKeys).some((keys) => keys.length > 0)
  return { domain, inputs, emptyKeys, blocked }
}

/** Whether a deploy is refused for a group a person can skip: a value, or an empty key of a new
 * Secret. */
export const skippableRefused = (
  blocks: InputBlock[],
  { inputs, emptyKeys }: Pick<ReturnType<typeof deployProblems>, "inputs" | "emptyKeys">,
) =>
  blocks
    .filter(isSkippable)
    .some((b) => b.inputs.some((i) => inputs[i.name] || emptyKeys[i.name]?.length))

/** The names of the Secrets a plan generates values in, as the server rendered them. */
export const generatedSecrets = (objects: readonly Schemas.PlannedObject[]) => [
  ...new Set(
    objects.flatMap((o) =>
      o.target.kind === "Secret" && o.fills?.some((f) => f.type === "random")
        ? [o.target.name]
        : [],
    ),
  ),
]

/** The template change, after a create of each new Secret, named by its input's value and with
 * the template's labels. Empty optional values are left out, as the catalogue renders a missing
 * one as empty. Zeabur makes the generated values when the change is applied. */
export function templateChanges(
  template: AppTemplate,
  values: Record<string, string>,
  domain?: string,
  fresh: NewSecrets = {},
): Change[] {
  return [
    ...secretCreations(template, values, fresh),
    { op: "template", ...templateArgs(template, values, domain) },
  ]
}

function templateArgs(template: AppTemplate, values: Record<string, string>, domain?: string) {
  const inputs = Object.fromEntries(
    shownInputs(template).flatMap((i) => (values[i.name] ? [[i.name, values[i.name]]] : [])),
  )
  return {
    template: template.id,
    revision: template.revision,
    inputs,
    ...(template.needsDomain && domain ? { domain } : {}),
  }
}

/** Secret creation can share a deployment plan, but must precede an upgrade in its own plan. */
function secretCreations(
  template: AppTemplate,
  values: Record<string, string>,
  fresh: NewSecrets,
): Change[] {
  const instance = shownInputs(template).some((i) => i.name === "name" && !i.namesSecret)
    ? values.name
    : undefined
  return shownInputs(template).flatMap((i) => {
    const stringData = fresh[i.name]
    const name = values[i.name]
    if (!i.namesSecret || !stringData || !name) return []
    return [
      {
        op: "create" as const,
        object: {
          apiVersion: "v1",
          kind: "Secret",
          metadata: {
            name,
            labels: instance
              ? { ...template.labels, "app.kubernetes.io/instance": instance }
              : template.labels,
          },
          type: "Opaque",
          stringData,
        },
      },
    ]
  })
}

/** The planner accepts exactly one change when upgrading an installation. */
export function upgradeChanges(
  template: AppTemplate,
  values: Record<string, string>,
  domain?: string,
): Change[] {
  return [{ op: "upgradeTemplate", ...templateArgs(template, values, domain) }]
}

/** Values to start an upgrade's form with: what the install was given. */
export const deployedValues = (template: AppTemplate, deployed: Schemas.DeployedTemplate) =>
  Object.fromEntries(
    shownInputs(template).map((i) => [i.name, deployed.inputs[i.name] ?? unsetValue(i)]),
  )

/** The fields of the plan's objects that a person changed, each with whether the upgrade takes
 * the template's value. */
export function changedFields(objects: Schemas.PlannedObject[]) {
  return objects.flatMap((object) => {
    const taken = object.write.type === "apply" ? (object.write.take ?? []) : []
    return (object.conflicts ?? []).map((conflict) => ({
      kind: object.target.kind,
      name: object.target.name,
      conflict,
      taken: taken.includes(conflict.field),
    }))
  })
}

export type ChangedField = ReturnType<typeof changedFields>[number]

/** `changes` with the template's value taken for exactly the fields of `fields`. */
export function takingFields(changes: Change[], fields: ChangedField[]): Change[] {
  const take: Schemas.TakeOver[] = []
  for (const { kind, name, conflict } of fields) {
    const object = take.find((t) => t.kind === kind && t.name === name)
    if (object) object.fields.push(conflict.field)
    else take.push({ kind, name, fields: [conflict.field] })
  }
  return changes.map((change) => {
    if (change.op !== "upgradeTemplate") return change
    const { take: _, ...rest } = change
    return take.length > 0 ? { ...rest, take } : rest
  })
}

/** The licence names of an SPDX expression: `Apache-2.0` is `Apache 2.0`, and a `LicenseRef-` id
 * is its name in words. `joined` says how the names combine. A mix of `AND` and `OR` only the
 * expression can say, so `text` holds it with the names in words. */
export function licenseNames(expression: string): {
  names: string[]
  joined: "and" | "or" | "mixed"
  text: string
} {
  const tokens = expression
    .replace(/([()])/g, " $1 ")
    .split(/\s+/)
    .filter(Boolean)
  const names: string[] = []
  const written: string[] = []
  let id: string[] = []
  const flush = () => {
    if (id.length === 0) return
    const name = licenseName(id.join(" "))
    names.push(name)
    written.push(name)
    id = []
  }
  for (const token of tokens) {
    if (token === "AND" || token === "OR" || token === "(" || token === ")") {
      flush()
      written.push(token)
    } else id.push(token)
  }
  flush()
  const operators = new Set(tokens.filter((t) => t === "AND" || t === "OR"))
  const joined = operators.size > 1 ? "mixed" : operators.has("OR") ? "or" : "and"
  const text = written.join(" ").replace(/\( /g, "(").replace(/ \)/g, ")")
  return { names, joined, text }
}

function licenseName(id: string): string {
  const [base = id, ...exception] = id.split(/\s+WITH\s+/)
  const name = base.startsWith("LicenseRef-")
    ? base
        .slice("LicenseRef-".length)
        .split("-")
        .map((w) => (/\d/.test(w) ? w : w.charAt(0).toUpperCase() + w.slice(1)))
        .join(" ")
    : base
        .replace(/-only$/, "")
        .replace(/-or-later$/, " or later")
        .replace(/-(?=\d)/g, " ")
  return [name, ...exception].join(" with ")
}

/** Review one new Secret at a time before an upgrade so a partial failure cannot
 * leave the form retrying a creation that already succeeded. */
export function templateReview(
  template: AppTemplate,
  values: Record<string, string>,
  domain: string,
  fresh: NewSecrets,
  upgrading: boolean,
) {
  if (!upgrading) return { secret: "", changes: templateChanges(template, values, domain, fresh) }
  const secret = shownInputs(template).find((i) => i.namesSecret && fresh[i.name])?.name
  if (secret)
    return { secret, changes: secretCreations(template, values, { [secret]: fresh[secret] }) }
  return { secret: "", changes: upgradeChanges(template, values, domain) }
}
