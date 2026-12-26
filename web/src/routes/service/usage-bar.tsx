import { usageBar } from "@/model/usage"
import { Meter } from "@zeabur-oss/design-system/components/meter"

export function UsageBar({
  used,
  request,
  limit,
  label,
}: {
  used?: number
  request?: number
  limit?: number
  label: string
}) {
  const bar = usageBar({ used, request, limit })
  return (
    <Meter value={bar.share} mark={bar.mark} tone={bar.tone} unbounded={!limit} label={label} />
  )
}
