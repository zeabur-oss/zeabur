import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"
import { fixed, type OpsOf, type SentencePlan } from "@/components/plan/ops/op"

/** The plan's field changes of one object. */
export const fieldsOf = (
  plan: Pick<SentencePlan, "objects"> | undefined,
  kind: string,
  name: string,
) => plan?.objects.find((o) => o.target.kind === kind && o.target.name === name)?.changes ?? []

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

const secretName = (object: unknown): string => {
  const meta = (object as { metadata?: { name?: unknown } }).metadata
  return typeof meta?.name === "string" ? meta.name : ""
}

export const objectOps: OpsOf<
  "env" | "data" | "envImport" | "edit" | "create" | "delete" | "copyS3Keys"
> = {
  env: {
    sentence: (t, c, _, plan) => {
      const fields = fieldsOf(plan, c.workload.kind, c.workload.name)
      const [removed, added, changed] = sorted(
        c.changes,
        (e) => e.name,
        (name) => isNew(fields, (path) => path.includes(`.env[name=${name}]`)),
      )
      const list = (items: string[]) => listOf(t, items)
      return t("confirm.env", list(removed), list(added), list(changed), c.workload.name)
    },
    action: (t) => t("action.saveVariables"),
  },
  data: {
    sentence: (t, c, _, plan) => {
      const fields = fieldsOf(plan, c.kind, c.name)
      const [removed, added, changed] = sorted(
        c.changes,
        (e) => e.key,
        (key) =>
          isNew(fields, (path) => below(path, `data.${key}`) || below(path, `stringData.${key}`)),
      )
      const list = (items: string[]) => listOf(t, items)
      return t("confirm.data", list(removed), list(added), list(changed), c.kind, c.name)
    },
    action: (t) => t("action.saveValues"),
  },
  envImport: {
    sentence: (t, c) =>
      c.remove
        ? t("confirm.envImportOff", c.kind, c.name, c.workload.name)
        : t("confirm.envImport", c.kind, c.name, c.workload.name),
    action: (t) => t("action.saveVariables"),
  },
  edit: fixed("confirm.yamlAsIs", "action.saveYaml"),
  create: {
    sentence: (t, c) => {
      const object = (c.object ?? {}) as { kind?: unknown; metadata?: { name?: unknown } }
      const kind = typeof object.kind === "string" ? object.kind : ""
      const name = typeof object.metadata?.name === "string" ? object.metadata.name : ""
      return t("confirm.create", kind, name)
    },
    action: (t, c, _, risk) => {
      if ((c.object as { kind?: unknown } | null)?.kind !== "NetworkPolicy" || !risk)
        return t("action.create")
      return risk.reasons.some((r) => r.reason === "isolates")
        ? t("action.isolate")
        : t("action.allow")
    },
  },
  delete: {
    sentence: (t, c, _, plan) =>
      plan?.preview?.deletedDatabases.includes(c.name)
        ? t("confirm.deleteDatabase", c.name)
        : t("confirm.delete", c.name),
    action: (t) => t("action.delete"),
  },
  copyS3Keys: {
    sentence: (t, c) => t("confirm.copyS3Keys", secretName(c.object), c.destination),
    action: (t) => t("action.create"),
  },
}
