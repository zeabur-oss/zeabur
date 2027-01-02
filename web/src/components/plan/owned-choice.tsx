// The objects a deletion offers to take with it, as a list the person chooses from.
import { keepPreviousData, useQuery } from "@tanstack/react-query"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import { projectPlanQuery } from "@/api/queries/projects"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Label } from "@zeabur-oss/design-system/components/label"
import { useI18n, useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { backupText } from "@/components/plan/deletion-rows"
import type { Open } from "@/components/plan/shell"
import {
  asChosen,
  offeredOf,
  toggled,
  withChosen,
  withoutOffered,
  type Offered,
} from "@/model/owned-choice"

/** The plan of `given` with what the person chose to delete with a service, and what it offers.
 * The plan is made again for each choice; the last plan shows while the next one is made, with
 * the new choice already ticked. The plan's warnings leave out the offered objects, which
 * `OwnedChoice` lists. */
export function useOwnedPlan({ project, ask: given, initial, attempt }: Open) {
  const [chosen, choose] = useState<Schemas.ObjectName[]>()
  const ask = chosen ? { ...given, changes: withChosen(given.changes, chosen) } : given
  // Planning writes nothing, so it is a query.
  const query = projectPlanQuery(project, ask)
  const plan = useQuery({
    ...query,
    queryKey: initial ? [...query.queryKey, String(attempt)] : query.queryKey,
    initialData: chosen ? undefined : initial,
    placeholderData: chosen ? keepPreviousData : undefined,
  })
  const offered = asChosen(offeredOf(ask.changes, plan.data), chosen)
  if (!plan.data || !offered) return { ask, plan, offered, choose }
  const data = { ...plan.data, warnings: withoutOffered(plan.data.warnings, offered) }
  // Only the data changes, so the result keeps its state.
  return { ask, plan: { ...plan, data } as typeof plan, offered, choose }
}

export function OwnedChoice({
  service,
  offered,
  data = [],
  disabled,
  onChoose,
}: {
  /** The deletion is of a service, not of a database or a store. */
  service: boolean
  /** Nothing to choose from shows nothing. */
  offered: Offered[] | undefined
  /** The size and the backup of each disk. */
  data?: Schemas.DataFacts[]
  disabled: boolean
  /** The objects now chosen. */
  onChoose: (chosen: Schemas.ObjectName[]) => void
}) {
  const t = useT()
  const { locale } = useI18n()
  if (!offered) return null
  return (
    <fieldset className="mt-4 flex flex-col gap-2" disabled={disabled}>
      <legend className="type-label">{t(service ? "plan.ownedChoice" : "plan.namedDisks")}</legend>
      <p className="type-meta text-muted-foreground">
        {t(service ? "plan.ownedChoiceHint" : "plan.namedDisksHint")}
      </p>
      <ul className="flex flex-col gap-1.5">
        {offered.map(({ object, selected, repositoryOnly }) => {
          const facts = data.find(
            (d) => d.object.kind === object.kind && d.object.name === object.name,
          )
          const id = `owned-${object.kind}-${object.name}`
          return (
            <li key={`${object.kind}/${object.name}`} className="flex items-center gap-2">
              <Checkbox
                id={id}
                checked={selected}
                disabled={disabled}
                onCheckedChange={(on) => onChoose(toggled(offered, object, on === true))}
              />
              <Label htmlFor={id} className="min-w-0 flex-1 flex-wrap">
                <span className="text-muted-foreground">{kindName(t, object.kind)}</span>{" "}
                <span className="font-mono break-all" translate="no">
                  {object.name}
                </span>
                {repositoryOnly ? (
                  <span className="type-meta text-muted-foreground">{t("builds.alsoPushes")}</span>
                ) : null}
                {facts ? (
                  <span className="type-meta text-muted-foreground">
                    {[facts.size, facts.lastBackup && backupText(t, locale, facts.lastBackup)]
                      .filter(Boolean)
                      .join(t("common.sep"))}
                  </span>
                ) : null}
              </Label>
            </li>
          )
        })}
      </ul>
    </fieldset>
  )
}
