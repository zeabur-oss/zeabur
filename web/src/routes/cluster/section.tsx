// A section of the cluster page: a heading with its count and an action at the right, then the
// section's own content, loading, empty or permission state.
import type { Dispatch, ReactNode, Ref, SetStateAction } from "react"
import XIcon from "~icons/ph/x"

import { GateTip } from "@/components/gate"
import { useT } from "@/i18n"
import type { Gate } from "@/components/gate"
import { Button } from "@zeabur-oss/design-system/components/button"

export function Section({
  id,
  title,
  count,
  action,
  children,
  ref,
}: {
  id: string
  title: ReactNode
  count?: ReactNode
  action?: ReactNode
  children: ReactNode
  ref?: Ref<HTMLElement>
}) {
  return (
    <section ref={ref} id={id} aria-labelledby={`${id}-title`} className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-x-2.5 gap-y-2">
        <h2 id={`${id}-title`} className="type-heading">
          {title}
        </h2>
        {count !== undefined ? (
          <span className="type-meta text-muted-foreground">{count}</span>
        ) : null}
        {action ? <div className="ml-auto flex items-center">{action}</div> : null}
      </div>
      {children}
    </section>
  )
}

/** The button that removes row `index` of a section form's list. */
export function RemoveRowButton<Row>({
  label,
  index,
  setRows,
}: {
  label: string
  index: number
  setRows: Dispatch<SetStateAction<Row[]>>
}) {
  return (
    <Button
      type="button"
      size="icon-xs"
      variant="muted"
      aria-label={label}
      title={label}
      onClick={() => setRows((list) => list.filter((_, i) => i !== index))}
    >
      <XIcon aria-hidden="true" />
    </Button>
  )
}

/** A section form's buttons: cancel, when it can be closed, and review. */
export function FormButtons({ gate, onCancel }: { gate: Gate; onCancel?: () => void }) {
  const t = useT()
  return (
    <div className="flex justify-end gap-2">
      {onCancel ? (
        <Button size="sm" variant="ghost" type="button" onClick={onCancel}>
          {t("clusterBackups.cancel")}
        </Button>
      ) : null}
      <GateTip gate={gate}>
        <Button size="sm" type="submit">
          {t("edit.review")}
        </Button>
      </GateTip>
    </div>
  )
}
