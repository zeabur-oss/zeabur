import { useState } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import type { Schemas } from "@/api/client"
import { DiagnosisDrawer } from "@/components/diagnoses"
import { Hops } from "@/components/route-trace"
import { useT } from "@/i18n"
import type { Service } from "@/model/service"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"

export interface DomainWhyProps {
  project: string
  service: Service
  route: Schemas.RouteTraceView
  problem?: Schemas.Diagnosis
  /** Only this browser cannot reach it. */
  unreached: boolean
}

/** Beside the page: why people may not reach a domain, what to do, and each check on the way. */
export function DomainWhy({ project, service, route, problem, unreached }: DomainWhyProps) {
  const t = useT()
  const [open, setOpen] = useState(false)
  if (!problem && !unreached && route.status !== "unknown") return null
  const close = () => setOpen(false)
  return (
    <>
      <button
        type="button"
        className="ml-3 inline-flex items-center gap-0.5 rounded-sm font-medium text-main hover:underline"
        onClick={() => setOpen(true)}
      >
        {t("overview.why")}
        <span className="sr-only"> {route.address}</span>
        <CaretRightIcon aria-hidden="true" className="size-3.5 text-secondary" />
      </button>
      {open && problem ? (
        <DiagnosisDrawer
          d={problem}
          service={service}
          project={project}
          route={route}
          here="networking"
          onClose={close}
        />
      ) : null}
      {open && !problem ? (
        <Drawer
          open
          onOpenChange={(next) => (next ? undefined : close())}
          size="md"
          title={t("trace.title")}
          closeLabel={t("common.close")}
        >
          <div className="flex flex-col gap-3 type-body">
            {unreached ? (
              <p className="text-secondary">
                {t("common.sentences", [
                  t("browserCheck.unreachableHint"),
                  t("browserCheck.scope"),
                ])}
              </p>
            ) : null}
            <Hops route={route} />
          </div>
        </Drawer>
      ) : null}
    </>
  )
}
