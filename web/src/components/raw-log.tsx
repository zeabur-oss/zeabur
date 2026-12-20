// A pod's log as it is, behind a button: the raw output under a page's own reading of it.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import { toProblem } from "@/api/client"
import { logsQuery } from "@/api/queries"
import { Segmented } from "@/components/bits"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

export function RawLog({
  project,
  pod,
  containers,
}: {
  project: string
  pod: string
  containers: string[]
}) {
  const t = useT()
  const [raw, setRaw] = useState(false)
  return (
    <>
      <Button variant="ghost" size="xs" className="-ml-2 self-start" onClick={() => setRaw(!raw)}>
        {t(raw ? "builds.hideRawLog" : "builds.rawLog")}
      </Button>
      {raw ? <PodLogs project={project} pod={pod} containers={containers} /> : null}
    </>
  )
}

function PodLogs({
  project,
  pod,
  containers,
}: {
  project: string
  pod: string
  containers: string[]
}) {
  const t = useT()
  const [container, setContainer] = useState(
    containers.includes("build") ? "build" : (containers.at(-1) ?? ""),
  )
  const logs = useQuery(
    logsQuery(project, pod, { container, tailLines: 2000, previous: false, timestamps: false }),
  )
  return (
    <div className="mt-2 flex min-w-0 flex-col gap-2">
      {containers.length > 1 ? (
        <Segmented
          label={t("builds.step")}
          value={container}
          options={containers.map((c) => ({ value: c, label: c }))}
          onChange={setContainer}
        />
      ) : null}
      {logs.isPending ? (
        <Skeleton variant="card" className="h-40 w-full" />
      ) : logs.isError ? (
        toProblem(logs.error).unavailableLog ? (
          <p className="text-sm text-secondary">{t("builds.noLogsYet")}</p>
        ) : (
          <Problem error={logs.error} />
        )
      ) : (
        <pre
          className="max-h-96 overflow-auto rounded-lg border border-main bg-muted p-3 font-mono text-xs leading-5 text-main"
          translate="no"
        >
          {logs.data.lines.join("\n") || t("builds.emptyLog")}
        </pre>
      )}
    </div>
  )
}
