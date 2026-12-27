import { Card } from "@zeabur-oss/design-system/components/card"
import { GroupRow } from "@/components/group"
import { StatusDot } from "@/components/status"
import type { SummaryRow } from "@/components/plan/describe"

export function SummaryRows({ rows }: { rows: SummaryRow[] }) {
  if (rows.length === 0) return null
  const dots = rows.some((r) => r.warn)
  return (
    <Card variant="list">
      {rows.map(({ title, hint, warn }) => (
        <GroupRow
          key={title}
          title={title}
          sub={hint}
          lead={
            dots ? <StatusDot health="warn" className={warn ? undefined : "invisible"} /> : null
          }
        />
      ))}
    </Card>
  )
}
