import { Card } from "@zeabur-oss/design-system/components/card"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { StatusDot } from "@/components/status"
import type { SummaryRow } from "@/components/plan/describe"

export function SummaryRows({ rows }: { rows: SummaryRow[] }) {
  if (rows.length === 0) return null
  const dots = rows.some((r) => r.warn)
  return (
    <Card>
      {rows.map(({ title, hint, warn }) => (
        <ListRow
          as="div"
          key={title}
          title={title}
          description={hint}
          leading={
            dots ? <StatusDot health="warn" className={warn ? undefined : "invisible"} /> : null
          }
        />
      ))}
    </Card>
  )
}
