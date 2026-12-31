import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { More } from "@/components/bits"
import { NoticeRow } from "@/components/numbers/numbers"
import { StatusDot } from "@/components/status"
import { useSentence, useT } from "@/i18n"

/** One problem in a line, with the way to its diagnosis. */
export function ProblemNotice({
  d,
  onOpen,
  children,
}: {
  d: Schemas.Diagnosis
  onOpen: (d: Schemas.Diagnosis) => void
  /** What it says in place of the cause. */
  children?: ReactNode
}) {
  const t = useT()
  const write = useSentence()
  return (
    <NoticeRow
      dot={<StatusDot health={d.severity} />}
      action={<More onClick={() => onOpen(d)}>{t("overview.seeDiagnosis")}</More>}
    >
      {children ?? write(d.cause)}
    </NoticeRow>
  )
}
