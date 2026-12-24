import type { Schemas } from "@/api/client"
import { GateTip, useGate } from "@/components/gate"
import { usePlanner, type PlanAsk } from "@/components/plan/planner"
import { useT, type Translate } from "@/i18n"
import type { Service } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"

/** The change that moves the service to the port its image declares. */
export const portAsk = (t: Translate, service: Service, fix: Schemas.PortFix): PlanAsk => ({
  title: t("wrongPort.plan", service.name, fix.to),
  service: { kind: service.kind, name: service.name },
  changes: [
    {
      op: "port",
      workload: { kind: service.kind, name: service.name },
      container: fix.container,
      from: fix.from,
      to: fix.to,
    },
  ],
})

export function PortFixButton({
  project,
  service,
  fix,
}: {
  project: string
  service: Service
  fix: Schemas.PortFix
}) {
  const t = useT()
  const planner = usePlanner(project)
  const gate = useGate(project, "changeServices")
  return (
    <>
      <GateTip gate={gate}>
        <Button
          variant="outline"
          size="sm"
          onClick={() => void planner.plan(portAsk(t, service, fix))}
        >
          {t("wrongPort.use", fix.to)}
        </Button>
      </GateTip>
      {planner.dialog}
    </>
  )
}
