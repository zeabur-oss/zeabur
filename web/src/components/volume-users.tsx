// What still uses a disk, before a restore over it: each service with a way to stop it.
import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { volumeUsersQuery } from "@/api/queries"
import { GateTip, useGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { useT } from "@/i18n"
import { Button } from "@zeabur-oss/design-system/components/button"

/** Why the disk cannot be restored over now; nothing once no service and no pod uses it. */
export function useDiskInUse(project: string, claim: string, enabled: boolean) {
  const t = useT()
  const read = useQuery({ ...volumeUsersQuery(project, claim), enabled })
  if (!enabled) return undefined
  if (read.isPending)
    return <p className="type-body text-secondary">{t("restore.volume.checkingUse")}</p>
  if (read.error || read.data.errors.length > 0)
    return (
      <div className="flex flex-col gap-2 type-body text-main">
        {t("restore.volume.useUnread")}
        {read.error ? <Problem error={read.error} /> : <UnreadKinds errors={read.data.errors} />}
      </div>
    )
  if (read.data.items.length === 0) return undefined
  return (
    <ul className="flex flex-col gap-3">
      {read.data.items.map((user) => (
        <li key={`${user.kind}/${user.name}`}>
          <User project={project} user={user} />
        </li>
      ))}
    </ul>
  )
}

function User({ project, user }: { project: string; user: Schemas.ClaimUser }) {
  const t = useT()
  const { kind, name, replicas } = user
  const scales = kind === "Deployment" || kind === "StatefulSet"
  if (scales && replicas)
    return (
      <div className="flex items-center justify-between gap-3 type-body text-main">
        {t("restore.volume.inUse", name)}
        <Stop project={project} workload={{ kind, name }} />
      </div>
    )
  return (
    <p role="status" className="type-body text-main">
      {t(scales ? "restore.volume.stopping" : "restore.volume.inUseByOther", name)}
    </p>
  )
}

function Stop({ project, workload }: { project: string; workload: Schemas.WorkloadRef }) {
  const t = useT()
  const planner = usePlanner(project, undefined, true)
  const gate = useGate(project, "scale")
  const title = t("restore.volume.stopTitle", workload.name)
  return (
    <>
      <GateTip gate={gate}>
        <Button
          variant="secondary"
          size="sm"
          onClick={() => planner.plan({ title, changes: [{ op: "scale", workload, replicas: 0 }] })}
        >
          {title}
        </Button>
      </GateTip>
      {planner.dialog}
    </>
  )
}
