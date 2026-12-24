// A row of the Deployments tab: a release, a build, or a warning.
import type { ReactNode } from "react"

import { Ago } from "@/components/bits"
import { StatusDot } from "@/components/status"
import type { Happening } from "@/model/changes"
import type { Health } from "@/model/service"

export const happeningKey = (happening: Happening) =>
  happening.kind === "warning"
    ? `warning/${happening.event.id}`
    : `${happening.entry.kind}/${happening.at}/${happening.entry.message.key}`

export function Row({
  health,
  title,
  at,
  before,
  meta,
  actions,
  children,
}: {
  health: Health
  title: ReactNode
  at?: string
  /** What the time is of, when it is not the time of the row. */
  before?: string
  meta?: ReactNode
  actions?: ReactNode
  children?: ReactNode
}) {
  return (
    <div className="flex min-w-0 gap-3 px-5 py-3.5">
      <span className="flex h-6 shrink-0 items-center">
        <StatusDot health={health} />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <div className="flex min-h-6 min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
          <span className="flex min-w-0 flex-wrap items-center gap-2 type-body font-medium text-main">
            {title}
          </span>
          {at ? (
            <span className="type-meta text-tertiary">
              {before} <Ago iso={at} />
            </span>
          ) : null}
          {actions ? <span className="ml-auto flex items-center gap-1">{actions}</span> : null}
        </div>
        {meta ? <span className="type-meta text-secondary empty:hidden">{meta}</span> : null}
        {children}
      </div>
    </div>
  )
}
