import { cn } from "@/lib/utils"

const tone = (status: number) =>
  status >= 500 ? "text-fail" : status >= 400 ? "text-warn-strong" : "text-main"

/** The status code; a WebSocket connection has none. */
export function RequestStatus({ status }: { status?: number | null }) {
  if (status == null) return null
  return <span className={cn("font-medium", tone(status))}>{status}</span>
}
