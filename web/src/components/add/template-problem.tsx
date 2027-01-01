import { useQuery } from "@tanstack/react-query"
import WarningIcon from "~icons/ph/warning"

import type { Schemas } from "@/api/client"
import { capabilitiesQuery } from "@/api/queries/cluster"
import { OpenComponentButton } from "@/components/component-installs"
import { useT } from "@/i18n"
import type { AppTemplate } from "@/model/app-templates"
import { missingTemplate, type TemplateFor, unfinishedRequirement } from "@/model/database-create"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"

type Problem =
  | { kind: "missing" }
  | { kind: "unfinished"; requirement: Schemas.Requirement }
  | undefined

/** Why the template of `engine` cannot make a database or a store that starts yet. */
export function useTemplateProblem(
  engine: TemplateFor,
  templates: readonly AppTemplate[],
): Problem {
  const installations = useQuery(capabilitiesQuery).data?.items.flatMap((c) => c.installations)
  if (missingTemplate(engine, templates)) return { kind: "missing" }
  const requirement = unfinishedRequirement(engine, templates, installations)
  return requirement ? { kind: "unfinished", requirement } : undefined
}

/** `name` is what the template makes, such as PostgreSQL. */
export function TemplateProblem({ problem, name: made }: { problem: Problem; name: string }) {
  const t = useT()
  if (!problem) return null
  const { component, name } = problem.kind === "unfinished" ? problem.requirement : {}
  return (
    <Alert variant="destructive" role="alert">
      <WarningIcon aria-hidden="true" />
      <AlertDescription>
        {problem.kind === "missing" ? t("db.noTemplate", made) : null}
        {name ? t("db.componentUnfinished", name) : null}
        {component && name ? (
          <>
            {t("common.gap")}
            <OpenComponentButton id={component} className="underline">
              {t("db.openComponent", name)}
            </OpenComponentButton>
          </>
        ) : null}
      </AlertDescription>
    </Alert>
  )
}
