import type { Dispatch, SetStateAction } from "react"
import XIcon from "~icons/ph/x"

import { GateTip } from "@/components/gate"
import { useT } from "@/i18n"
import type { Gate } from "@/components/gate"
import { Button } from "@zeabur-oss/design-system/components/button"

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
      icon
      variant="ghost"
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
        <Button variant="ghost" type="button" onClick={onCancel}>
          {t("clusterBackups.cancel")}
        </Button>
      ) : null}
      <GateTip gate={gate}>
        <Button type="submit">{t("edit.review")}</Button>
      </GateTip>
    </div>
  )
}
