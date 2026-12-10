// The fields a template upgrade finds changed since the deploy. Each keeps its value unless the
// person takes the template's; a choice plans the upgrade again.
import type { Schemas } from "@/api/client"
import type { PlanAsk } from "@/components/plan/planner"
import { Button } from "@zeabur-oss/design-system/components/button"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { changedFields, takingFields, type ChangedField } from "@/model/app-templates"

const same = (a: ChangedField, b: ChangedField) =>
  a.kind === b.kind && a.name === b.name && a.conflict.field === b.conflict.field

export function ChangedFields({
  ask,
  plan,
  reopen,
}: {
  ask: PlanAsk
  plan: Schemas.PlanResponse
  reopen: (ask: PlanAsk) => void
}) {
  const t = useT()
  const fields = changedFields(plan.objects)
  if (fields.length === 0) return null
  const taken = fields.filter((f) => f.taken)
  const take = (chosen: ChangedField[]) =>
    reopen({ ...ask, changes: takingFields(ask.changes, chosen) })
  const toggle = (field: ChangedField) =>
    take(field.taken ? taken.filter((f) => !same(f, field)) : [...taken, field])

  return (
    <section className="mt-4 flex flex-col gap-2">
      <h3 className="type-label">{t("plan.differentFields")}</h3>
      <p className="type-meta text-muted-foreground">{t("plan.differentFieldsBody")}</p>
      <ul className="flex flex-col divide-y rounded-md border">
        {fields.map((field) => (
          <li
            key={`${field.kind}/${field.name}${field.conflict.field}`}
            className="flex flex-wrap items-start justify-between gap-2 p-3"
          >
            <div className="flex min-w-0 flex-col gap-1">
              <p className="type-body">
                {kindName(t, field.kind)} <span translate="no">{field.name}</span>{" "}
                <code className="type-mono" translate="no">
                  {field.conflict.field}
                </code>
              </p>
              {field.conflict.now ? (
                <p className="type-meta break-all" translate="no">
                  {t("plan.fieldNow", field.conflict.now.trim())}
                </p>
              ) : null}
              {field.conflict.zeabur ? (
                <p className="type-meta break-all" translate="no">
                  {t("plan.fieldTemplate", field.conflict.zeabur.trim())}
                </p>
              ) : null}
              <p className="type-meta text-muted-foreground">
                {field.taken
                  ? t("plan.fieldTaken", field.conflict.manager)
                  : t("plan.fieldKept", field.conflict.manager)}
              </p>
            </div>
            <Button variant="outline" size="xs" onClick={() => toggle(field)}>
              {field.taken ? t("plan.keepCurrent") : t("plan.useTemplate")}
            </Button>
          </li>
        ))}
      </ul>
      {fields.length > 1 ? (
        <div className="flex flex-wrap gap-2">
          {taken.length < fields.length ? (
            <Button variant="ghost" size="sm" onClick={() => take(fields)}>
              {t("plan.useTemplateAll")}
            </Button>
          ) : null}
          {taken.length > 0 ? (
            <Button variant="ghost" size="sm" onClick={() => take([])}>
              {t("plan.keepCurrentAll")}
            </Button>
          ) : null}
        </div>
      ) : null}
    </section>
  )
}
