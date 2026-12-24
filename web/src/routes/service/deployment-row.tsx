// A row of the Deployments tab: a release, a build, or a warning.
import { Fragment, type ReactNode } from "react"

import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import type { Happening } from "@/model/changes"
import type { Health } from "@/model/service"

export const happeningKey = (happening: Happening) =>
  happening.kind === "warning"
    ? `warning/${happening.event.id}`
    : `${happening.entry.kind}/${happening.at}/${happening.entry.message.key}`

export function Row({
  health,
  title,
  facts,
  aside,
  actions,
  children,
}: {
  health?: Health
  title: ReactNode
  /** What is known about it, in one small line. */
  facts?: readonly ReactNode[]
  /** After the facts, apart from them. */
  aside?: ReactNode
  actions?: ReactNode
  children?: ReactNode
}) {
  const t = useT()
  const said = facts?.filter(Boolean) ?? []
  return (
    <div className="flex min-w-0 flex-col">
      <div className="flex min-h-14 min-w-0 items-center gap-3 px-4 py-2.5">
        {health ? <StatusDot health={health} /> : null}
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="flex min-w-0 flex-wrap items-center gap-x-2 text-sm font-medium wrap-anywhere text-main">
            {title}
          </span>
          {said.length > 0 || aside ? (
            <span className="text-xs wrap-anywhere text-secondary">
              {said.map((fact, i) => (
                // oxlint-disable-next-line react/no-array-index-key -- The facts of a row keep their order.
                <Fragment key={i}>
                  {i > 0 ? t("common.sep") : null}
                  {fact}
                </Fragment>
              ))}
              {aside}
            </span>
          ) : null}
        </div>
        {actions ? <div className="flex shrink-0 items-center gap-1">{actions}</div> : null}
      </div>
      {children ? (
        <div className="flex min-w-0 flex-col gap-2 px-4 pb-4 empty:hidden sm:pl-9">{children}</div>
      ) : null}
    </div>
  )
}
