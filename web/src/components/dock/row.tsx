import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import type { ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { useT } from "@/i18n"
/** Something a terminal can open in; without `onConnect` it only says what it is. */
export function ConnectRow({
  onConnect,
  action,
  children,
}: {
  onConnect?: () => void
  /** Beside the row, which is a button itself. */
  action?: ReactNode
  children: ReactNode
}) {
  const t = useT()
  return (
    <ListRow
      as="div"
      actions={action}
      title={
        onConnect ? (
          <button
            type="button"
            onClick={onConnect}
            className="flex w-full items-center gap-3 text-left after:absolute after:inset-0 hover:text-main"
          >
            {children}
            <span className="ml-auto flex shrink-0 items-center gap-1 text-xs font-medium text-secondary">
              {t("dock.connect")}
              <CaretRightIcon aria-hidden="true" className="size-3.5" />
            </span>
          </button>
        ) : (
          children
        )
      }
    />
  )
}

/** A name with what is known of it, on a second line where there is no room beside it. */
export function RowText({ name, children }: { name: ReactNode; children?: ReactNode }) {
  return (
    <span className="flex min-w-0 flex-wrap items-baseline gap-x-3">
      <span className="max-w-full truncate text-sm font-medium text-main">{name}</span>
      <span className="flex min-w-0 flex-wrap gap-x-3 type-meta text-secondary">{children}</span>
    </span>
  )
}
