import type { ComponentProps } from "react"

import type { Schemas } from "@/api/client"
import { GateTip, useGate } from "@/components/gate"
import { usePlanner, type PlanAsk } from "@/components/plan/planner"
import { useT, type Translate } from "@/i18n"
import type { Service } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"

/** How loud a fix is: among a cause's other actions, or the one next step of a page. */
export type ButtonLook = Pick<ComponentProps<typeof Button>, "variant" | "size">
export const quiet = { variant: "outline", size: "sm" } as const satisfies ButtonLook
export const nextStep = { variant: "default", size: "default" } as const satisfies ButtonLook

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
  look = quiet,
}: {
  project: string
  service: Service
  fix: Schemas.PortFix
  look?: ButtonLook
}) {
  const t = useT()
  const planner = usePlanner(project)
  const gate = useGate(project, "changeServices")
  return (
    <>
      <GateTip gate={gate}>
        <Button {...look} onClick={() => void planner.plan(portAsk(t, service, fix))}>
          {t("wrongPort.use", fix.to)}
        </Button>
      </GateTip>
      {planner.dialog}
    </>
  )
}
