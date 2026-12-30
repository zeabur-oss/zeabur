// The logs around one request: which request it is, and the way back to the list.
import { Link } from "@tanstack/react-router"

import { useT } from "@/i18n"
import { around, type AroundRequest } from "@/model/request-log"
import { useRequestTimes } from "@/components/logs/request-format"
import { RequestStatus } from "@/components/logs/request-status"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Select } from "@zeabur-oss/design-system/components/select"

export function AroundNote({ request }: { request: AroundRequest }) {
  const t = useT()
  const time = useRequestTimes()
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-2 border-b border-main px-3 py-2 text-sm">
      <div className="min-w-0 flex-1 basis-64 text-secondary">
        <p className="flex gap-2 font-mono text-xs break-all" translate="no">
          <RequestStatus status={request.status} />
          {request.status == null ? "WebSocket" : request.method}
          <span className="text-main">{request.path}</span>
        </p>
        <p>
          {t(
            "logs.duringRequest",
            time("clock", request.startedAt),
            time("clock", request.endedAt),
          )}
        </p>
      </div>
      <Link
        from="/projects/$project/services/$kind/$name"
        to="."
        search={(search) => ({ ...search, source: "requests", request: undefined })}
        className={buttonVariants({ variant: "outline", size: "sm" })}
      >
        {t("logs.backToRequests")}
      </Link>
    </div>
  )
}

/** In place of the run: the time around the request, or a run to leave it for. */
export function AroundPicker<Run extends string>({
  request,
  runs,
  onLeave,
}: {
  request: AroundRequest
  runs: { value: Run; label: string }[]
  onLeave: (run: Run) => void
}) {
  const t = useT()
  const time = useRequestTimes()
  const { from, to } = around(request)
  return (
    <Select<Run | "around">
      size="sm"
      value="around"
      onValueChange={(value) => {
        if (value !== "around") onLeave(value)
      }}
      aria-label={t("logs.run")}
      items={[
        {
          value: "around",
          label: t("requests.between", time("clock", from), time("clock", to)),
        },
        ...runs,
      ]}
    />
  )
}
