import { pullSecretsOf } from "@/model/pull-secrets"
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { type OpsOf, type SentencePlan } from "@/components/plan/ops/op"

type Objects = Pick<SentencePlan, "objects"> | undefined

export const plannedOf = (plan: Objects, kind: string, name: string) =>
  plan?.objects.find((o) => o.target.kind === kind && o.target.name === name)

/** The plan's field changes of one object. */
export const fieldsOf = (plan: Objects, kind: string, name: string) =>
  plannedOf(plan, kind, name)?.changes ?? []

/** Whether the plan's fields under an entry (`env[name=A]`, `data.A`) are all new. */
function isNew(fields: readonly Schemas.FieldChange[], under: (path: string) => boolean): boolean {
  const own = fields.filter((f) => under(f.path))
  return own.length > 0 && own.every((f) => f.before === undefined || f.before === null)
}

const below = (path: string, entry: string) => path === entry || path.startsWith(`${entry}.`)

/** Removed, added and changed names: the riskiest first. */
function sorted<E extends { op: string }>(
  edits: readonly E[],
  nameOf: (edit: E) => string,
  added: (name: string) => boolean,
): [string[], string[], string[]] {
  const removed = edits.filter((e) => e.op === "remove").map(nameOf)
  const set = edits.filter((e) => e.op !== "remove").map(nameOf)
  return [removed, set.filter(added), set.filter((n) => !added(n))]
}

const listOf = (t: Translate, items: string[]) => (items.length > 0 ? t("common.list", items) : "")

/** What `edits` do to the variables of `name`, whose planned fields are `fields`. */
export function envSentence(
  t: Translate,
  edits: readonly { op: string; name: string }[],
  fields: readonly Schemas.FieldChange[],
  name: string,
): string {
  const [removed, added, changed] = sorted(
    edits,
    (e) => e.name,
    (variable) => isNew(fields, (path) => path.includes(`.env[name=${variable}]`)),
  )
  return t("confirm.env", listOf(t, removed), listOf(t, added), listOf(t, changed), name)
}

export const objectOps: OpsOf<
  | "env"
  | "keepFile"
  | "stopKeepingFile"
  | "data"
  | "envImport"
  | "edit"
  | "create"
  | "delete"
  | "copyS3Keys"
> = {
  env: {
    sentence: (t, { changes, workload: { kind, name } }, plan) =>
      envSentence(t, changes, fieldsOf(plan, kind, name), name),
    action: (t) => t("action.saveVariables"),
  },
  keepFile: {
    sentence: (t, c) => t("files.keepReview", c.workload.name, c.path),
    action: (t, c) => t(c.secret ? "files.saveSecret" : "files.keep"),
  },
  stopKeepingFile: {
    sentence: (t, c) => t("files.deleteReview", c.path),
    action: (t) => t("files.delete"),
  },
  data: {
    sentence: (t, c, plan) => {
      const fields = fieldsOf(plan, c.kind, c.name)
      const [removed, added, changed] = sorted(
        c.changes,
        (e) => e.key,
        (key) =>
          isNew(fields, (path) => below(path, `data.${key}`) || below(path, `stringData.${key}`)),
      )
      const list = (items: string[]) => listOf(t, items)
      return t(
        "confirm.data",
        list(removed),
        list(added),
        list(changed),
        kindName(t, c.kind),
        c.name,
      )
    },
    action: (t) => t("action.saveValues"),
  },
  envImport: {
    sentence: (t, c) =>
      c.remove
        ? t("confirm.envImportOff", kindName(t, c.kind), c.name, c.workload.name)
        : t("confirm.envImport", kindName(t, c.kind), c.name, c.workload.name),
    action: (t) => t("action.saveVariables"),
  },
  edit: {
    sentence: (t, c) => {
      const logins = c.specOnly ? pullSecretsOf(c.yaml) : undefined
      if (!logins) return t("confirm.yamlAsIs")
      return logins.length > 0
        ? t("confirm.pullSecrets", c.name, t("common.list", logins))
        : t("confirm.noPullSecrets", c.name)
    },
    action: (t) => t("action.saveYaml"),
  },
  create: {
    sentence: (t, c) =>
      t("confirm.create", kindName(t, c.object?.kind ?? ""), c.object?.metadata.name ?? ""),
    action: (t, c, _, decision) => {
      if (c.object?.kind !== "NetworkPolicy" || !decision) return t("action.create")
      return decision.reasons.some((r) => r.reason === "isolates" || r.reason === "isolatesProject")
        ? t("action.isolate")
        : t("action.allow")
    },
  },
  delete: {
    sentence: (t, c, plan) =>
      plan?.preview?.deletedDatabases.includes(c.name)
        ? t("confirm.deleteDatabase", c.name)
        : t("confirm.delete", c.name),
    action: (t) => t("action.delete"),
  },
  copyS3Keys: {
    sentence: (t, c) => t("confirm.copyS3Keys", c.object.metadata.name ?? "", c.destination),
    action: (t) => t("action.create"),
  },
}
