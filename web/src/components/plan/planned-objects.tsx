import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { YamlDiff } from "@/components/yaml"
import { useT } from "@/i18n"

/** The YAML of what `changes` would write, planned when it opens. */
export function PlannedYaml({ project, changes }: { project: string; changes: Schemas.Change[] }) {
  const t = useT()
  const plan = useQuery({
    queryKey: ["planned-yaml", project, changes],
    queryFn: async ({ signal }) => await zeabur.planProject(project, { changes }, { signal }),
    staleTime: 0,
    gcTime: 0,
    retry: false,
  })
  if (plan.isError) return <Problem error={plan.error} />
  if (plan.isPending) return <LoadingRows label={t("common.loading")} rows={4} />
  return plannedObjects(plan.data.objects)
}

/** The YAML of each object, or nothing when the plan writes none. */
export function plannedObjects(writes: Schemas.PlannedObject[]) {
  // The second apply shares ownership of fields already shown in the full template object.
  const objects = writes.filter(
    (o) =>
      !(
        o.write.type === "apply" &&
        !o.write.fieldManager &&
        o.beforeYaml != null &&
        o.beforeYaml === o.afterYaml &&
        writes.some(
          (first) =>
            (first.write.type === "apply" || first.write.type === "create") &&
            first.write.fieldManager === "zeabur-catalog" &&
            first.target.apiVersion === o.target.apiVersion &&
            first.target.kind === o.target.kind &&
            first.target.name === o.target.name,
        )
      ),
  )
  if (objects.length === 0) return undefined
  return (
    <div className="flex flex-col gap-4">
      {objects.map((object) => (
        <PlannedObject
          key={`${object.target.kind}/${object.target.name}`}
          object={object}
          named={objects.length > 1}
        />
      ))}
    </div>
  )
}

function PlannedObject({ object, named }: { object: Schemas.PlannedObject; named: boolean }) {
  const t = useT()
  const before = object.beforeYaml ?? ""
  const after = object.afterYaml ?? ""
  const owned = object.owners.filter((o) =>
    o.managers.some((m) => m !== "zeabur" && m !== "zeabur-catalog"),
  )
  return (
    <section
      aria-label={`${object.target.kind}/${object.target.name}`}
      className="flex flex-col gap-2"
    >
      {named ? (
        <header className="flex flex-wrap items-center gap-2">
          <span className="font-mono text-sm font-medium" translate="no">
            {object.target.kind}/{object.target.name}
          </span>
          {object.before ? null : (
            <span className="type-meta text-muted-foreground">{t("plan.create")}</span>
          )}
          {object.write.type === "delete" ? (
            <span className="type-meta text-muted-foreground">{t("plan.delete")}</span>
          ) : null}
          {object.waits ? (
            <span className="type-meta text-muted-foreground">{t("trace.hop.unknown")}</span>
          ) : null}
        </header>
      ) : null}
      {owned.length > 0 ? (
        <p className="type-meta text-muted-foreground">
          {t("plan.owners")}
          {t("common.colon")}
          <span className="font-mono" translate="no">
            {owned.map((o) => `${o.path} (${o.managers.join(", ")})`).join(t("common.sep"))}
          </span>
        </p>
      ) : null}
      <YamlDiff before={before} after={after} />
    </section>
  )
}
