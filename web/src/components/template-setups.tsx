// The setup Jobs of a project's templates that hold objects back, such as the Ingress of an app
// whose admin account the Job makes. A complete Job offers to open them, in a plan.
import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { projectQuery } from "@/api/queries"
import { usePlanner } from "@/components/plan/planner"
import { useT } from "@/i18n"
import {
  Alert,
  AlertAction,
  AlertDescription,
  AlertTitle,
} from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"

const variants = {
  running: "info",
  failed: "problem",
  complete: "info",
} as const

export function TemplateSetups({ project }: { project: string }) {
  const t = useT()
  const setups = useQuery(projectQuery(project)).data?.setups ?? []
  const { plan, dialog } = usePlanner(project, undefined, true)
  if (setups.length === 0) return null
  const open = (setup: Schemas.SetupView) =>
    plan({
      title: t("setup.planOpen", setup.template),
      changes: [{ op: "openGates", job: setup.job }],
    })
  return (
    <div className="flex flex-col gap-2">
      {setups.map((setup) => (
        <Alert
          key={setup.job}
          variant={variants[setup.state]}
          role={setup.state === "failed" ? "alert" : "status"}
        >
          <AlertTitle>{t(`setup.${setup.state}`, setup.template)}</AlertTitle>
          <AlertDescription>
            {t(`setup.${setup.state}Body`, setup.job, setup.closed.map((g) => g.name).join(", "))}
          </AlertDescription>
          {setup.state === "complete" ? (
            <AlertAction>
              <Button variant="outline" size="sm" onClick={() => open(setup)}>
                {t("setup.open")}
              </Button>
            </AlertAction>
          ) : null}
        </Alert>
      ))}
      {dialog}
    </div>
  )
}
