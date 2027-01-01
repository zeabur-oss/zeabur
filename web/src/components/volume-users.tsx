// What still uses a disk, before a restore over it: each service with a way to stop it.
import { useQuery, type UseQueryResult } from "@tanstack/react-query"

import { isUnread, type Schemas } from "@/api/client"
import { volumeUsersQuery } from "@/api/queries/backups"
import { GateTip, useGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { useT } from "@/i18n"
import { Button } from "@zeabur-oss/design-system/components/button"

/** Why the disk cannot be restored over now, `held`: nothing once no service and no pod uses it.
 * `users` names what uses it, once that is read.
 * `dialog` is the plan that stops a service. It stays while the list under it changes. */
export function useDiskInUse(project: string, claim: string, enabled: boolean) {
  const read = useQuery({ ...volumeUsersQuery(project, claim), enabled })
  const planner = usePlanner(project, undefined, true)
  const held =
    enabled && (!read.data || read.data.errors.length > 0 || read.data.items.length > 0) ? (
      <InUse project={project} read={read} onStop={planner.plan} />
    ) : undefined
  return { held, users: read.data?.items.map((user) => user.name) ?? [], dialog: planner.dialog }
}

type OnStop = ReturnType<typeof usePlanner>["plan"]

function InUse({
  project,
  read,
  onStop,
}: {
  project: string
  read: UseQueryResult<Schemas.ClaimUsers>
  onStop: OnStop
}) {
  const t = useT()
  if (read.isPending)
    return <p className="type-body text-secondary">{t("restore.volume.checkingUse")}</p>
  if (isUnread(read) || read.data.errors.length > 0)
    return (
      <div className="flex flex-col gap-2 type-body text-main">
        {t("restore.volume.useUnread")}
        {isUnread(read) ? (
          <Problem error={read.error} />
        ) : (
          <UnreadKinds errors={read.data.errors} />
        )}
      </div>
    )
  return (
    <ul className="flex flex-col divide-y divide-v2-border rounded-lg border border-v2-border">
      {read.data.items.map((user) => (
        <li key={`${user.kind}/${user.name}`} className="px-3 py-2.5">
          <User project={project} user={user} onStop={onStop} />
        </li>
      ))}
    </ul>
  )
}

function User({
  project,
  user,
  onStop,
}: {
  project: string
  user: Schemas.ClaimUser
  onStop: OnStop
}) {
  const t = useT()
  const gate = useGate(project, "scale")
  const { kind, name, replicas } = user
  const scales = kind === "Deployment" || kind === "StatefulSet"
  if (!scales || !replicas)
    return (
      <p role="status" className="type-body text-main">
        {t(scales ? "restore.volume.stopping" : "restore.volume.inUseByOther", name)}
      </p>
    )
  const title = t("restore.volume.stopTitle", name)
  const stop = () =>
    onStop({ title, changes: [{ op: "scale", workload: { kind, name }, replicas: 0 }] })
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-2 type-body text-main">
      <span className="min-w-0 flex-1 basis-52">{t("restore.volume.inUse", name)}</span>
      <GateTip gate={gate}>
        <Button variant="secondary" size="sm" onClick={stop}>
          {title}
        </Button>
      </GateTip>
    </div>
  )
}
