// A row of the Deployments tab: a release or a build.
import { Fragment, type ReactNode } from "react"

import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import type { Health } from "@/model/service"

import { ListRow } from "@zeabur-oss/design-system/components/list-row"

export function Row({
  health,
  title,
  facts,
  aside,
  actions,
  listItem,
  children,
}: {
  health?: Health
  title: ReactNode
  /** What is known about it, in one small line. */
  facts?: readonly ReactNode[]
  /** After the facts, apart from them. */
  aside?: ReactNode
  actions?: ReactNode
  listItem?: boolean
  children?: ReactNode
}) {
  const t = useT()
  const said = facts?.filter(Boolean) ?? []
  const Item = listItem ? "li" : "div"
  return (
    <Item className="min-w-0">
      <ListRow
        as="div"
        leading={health ? <StatusDot health={health} /> : undefined}
        title={<span className="flex min-w-0 flex-wrap items-center gap-x-2">{title}</span>}
        actions={actions}
        description={
          said.length > 0 || aside ? (
            <>
              {said.map((fact, i) => (
                // oxlint-disable-next-line react/no-array-index-key -- The facts of a row keep their order.
                <Fragment key={i}>
                  {i > 0 ? t("common.sep") : null}
                  {fact}
                </Fragment>
              ))}
              {aside}
            </>
          ) : undefined
        }
      />
      {children ? (
        <div className="flex min-w-0 flex-col gap-2 px-4 pb-4 empty:hidden sm:pl-9">{children}</div>
      ) : null}
    </Item>
  )
}
