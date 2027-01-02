// Restoring a volume from its backups: into a new volume the service can switch to, or over the
// one a StatefulSet made for itself while it is stopped.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import { reading, type Schemas } from "@/api/client"
import { volumeRestoresQuery } from "@/api/queries/backups"
import { rules } from "@/api/rules"
import * as zeabur from "@/api/zeabur"
import { GateTip, useGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { UnreadKinds, UnreadList } from "@/components/refused"
import { Problem } from "@/components/problem"
import { RestoreForm } from "@/components/restore-form"
import { HideButton, RestoreRow, useShownRestores } from "@/components/restore-rows"
import { RestoreSource } from "@/components/restore-source"
import { useDiskInUse } from "@/components/volume-users"
import { type Translate, useI18n, useT } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { plainAmount } from "@/lib/quantity"
import { isRefused, unreadError } from "@/lib/status"
import { restoredName } from "@/model/database-restore"
import type { RestoreChoice, RestoreForm as Form } from "@/model/restore-form"
import { fits } from "@/model/rules"
import { swapToVolume } from "@/model/volume-backups"
import { placeOf, storedBackups, type StoredBackups } from "@/model/volume-restores"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"

type Service = Schemas.Service
type Restore = Schemas.VolumeRestore

const VOLUME_NAME = rules["VolumeRequest.name"]
const SHOWN = 5

interface VolumeProps {
  project: string
  /** Absent for a disk no service uses: it can only be restored into a new one. */
  service?: Service
  claim: string
}

/** Opens the restore form, once the volume has a backup to go back to. */
export function RestoreVolumeButton({
  project,
  service,
  claim,
  mount,
}: VolumeProps & { mount?: Schemas.Mount }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const gate = useGate(project, "restoreVolumes")
  const read = useQuery(volumeRestoresQuery(project, claim)).data
  if (!read || storedBackups(read).restorable.length === 0) return null
  return (
    <>
      <GateTip gate={gate}>
        <Button variant="outline" size="xs" onClick={() => setOpen(true)}>
          {t("restore.action")}
        </Button>
      </GateTip>
      {open ? (
        <VolumeRestore
          project={project}
          service={service}
          claim={claim}
          mount={mount}
          read={read}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </>
  )
}

/** Why some or all stored backups of a volume can't be restored now. */
export function NotRestorable({ stored }: { stored: StoredBackups | undefined }) {
  const t = useT()
  if (!stored) return null
  const reasons = [
    ...stored.earlier.map((e) => t("restore.volume.earlier", e.snapshots.length, e.place)),
    ...(stored.keysGone === undefined ? [] : [t("restore.volume.keysGone", stored.keysGone)]),
  ]
  return reasons.map((reason) => (
    <span key={reason} className="type-meta wrap-anywhere text-secondary">
      {reason}
    </span>
  ))
}

/** The restore form of a volume, once its stored backups are read; for a list, which does not
 * read them for each row. */
export function RestoreVolumeDrawer({
  read,
  error,
  onClose,
  ...props
}: VolumeProps & {
  mount?: Schemas.Mount
  read?: Schemas.VolumeRestores
  error: unknown
  onClose: () => void
}) {
  const t = useT()
  if (read && storedBackups(read).restorable.length > 0)
    return <VolumeRestore {...props} read={read} onClose={onClose} />
  if (!read && !error) return null
  const unread = unreadError(read)
  return (
    <Drawer
      open
      onOpenChange={(open) => (open ? undefined : onClose())}
      title={t("restore.title", props.service?.name ?? props.claim)}
      closeLabel={t("common.close")}
    >
      {error ? (
        <Problem error={error} />
      ) : unread ? (
        <UnreadList error={unread} />
      ) : (
        <div className="flex flex-col gap-2">
          <p className="type-body text-secondary">{t("volumeRestore.noSnapshot")}</p>
          <NotRestorable stored={read && storedBackups(read)} />
        </div>
      )}
    </Drawer>
  )
}

/** `own`: the service can only use its own disk, so it never switches to the new one. */
function stepsOf(t: Translate, claim: string, service: string | undefined, own: boolean) {
  return (when: string, into: Form["into"], name: string) => {
    const created = t("restore.volume.create", name, when)
    if (!service) return [created, t("restore.volume.sourceKept", claim)]
    if (into === "current")
      return [
        t("restore.volume.stop", service),
        t("restore.volume.clear", when),
        t("restore.volume.thenStart", service),
      ]
    return own
      ? [created, t("restore.volume.stopFirst", service)]
      : [created, t("restore.volume.unchanged", service), t("restore.volume.thenSwitch", service)]
  }
}

/** The choice of a service that only uses its `own` disk: a new one, or that one once it is free. */
function usePlaces(project: string, claim: string, own: Service | undefined) {
  const t = useT()
  const { held, users, dialog } = useDiskInUse(project, claim, !!own)
  const places = own && {
    newHint: t("restore.volume.newHint", own.name),
    currentHint:
      users.length > 0
        ? t("restore.volume.currentRunning", t("common.list", users))
        : t("restore.volume.currentHint"),
    understood: t("restore.understood", own.name),
    held,
  }
  return { places, dialog }
}

function usePlan(project: string, claim: string) {
  const t = useT()
  return async ({ backup, into }: RestoreChoice) => {
    const target: Schemas.RestoreTarget =
      into.type === "new" ? { type: "newClaim", name: into.name } : { type: "claim" }
    const { changes } = await zeabur.planVolumeRestore(project, claim, {
      snapshot: backup?.id ?? "",
      into: target,
    })
    // The form of a restore in place has its own tick for it.
    const says: Schemas.AskReason[] = into.type === "new" ? [] : ["losesData"]
    return {
      title: t(
        into.type === "new" ? "volumeRestore.newTitle" : "volumeRestore.inPlaceTitle",
        claim,
      ),
      changes,
      says,
      notes: [t("volumeRestore.asUser"), t("volumeRestore.warnRepo")],
    }
  }
}

const sizeHint = (t: Translate, mount: Schemas.Mount | undefined) =>
  mount?.size && mount.storageClass
    ? t("volumeRestore.sameAs", plainAmount(t, mount.size, "bytes"), mount.storageClass)
    : undefined

function VolumeRestore({
  project,
  service,
  claim,
  mount,
  read,
  start,
  into,
  onClose,
}: VolumeProps & {
  mount?: Schemas.Mount
  read: Schemas.VolumeRestores
  /** The backup chosen first, by its ID. */
  start?: string
  into?: Form["into"]
  onClose: () => void
}) {
  const t = useT()
  const { restorable, earlier } = storedBackups(read)
  const own = read.overClaim ? service : undefined
  const { places, dialog } = usePlaces(project, claim, own)
  const plan = usePlan(project, claim)
  return (
    <>
      <RestoreForm
        key={read.overClaim ? "stopped" : "new"}
        project={project}
        name={service?.name ?? claim}
        moments={restorable.map(momentOf)}
        place={restorable[0] && placeOf(restorable[0].repository)}
        earlier={earlier.map(({ place, snapshots }) => ({
          place,
          moments: snapshots.map(momentOf),
        }))}
        start={start}
        into={own ? into : undefined}
        places={places}
        note={(backup) =>
          restorable.find((s) => s.id === backup)?.beforeClaim
            ? t("restore.volume.beforeClaim", claim)
            : undefined
        }
        source={() => (read.schedule ? null : <StoppedSource read={read} />)}
        newName={{
          label: t("volumeRestore.name"),
          initial: restoredName(claim, new Date(), VOLUME_NAME.maxLength),
          hint: sizeHint(t, mount),
          problem: (name) =>
            fits(name, VOLUME_NAME) && name !== claim ? undefined : t("volumeRestore.badName"),
        }}
        steps={stepsOf(t, claim, service?.name, read.overClaim != null)}
        missing={(place) =>
          t(place === "current" ? "restore.volume.lost" : "restore.volume.missing")
        }
        plan={plan}
        onClose={onClose}
      />
      {dialog}
    </>
  )
}

const momentOf = (s: Schemas.VolumeSnapshot) => ({ id: s.id, at: s.takenAt })

/** Where the backups of a disk without a schedule are, and the Secret they are read with. */
function StoppedSource({ read }: { read: Schemas.VolumeRestores }) {
  const t = useT()
  const [newest] = storedBackups(read).restorable
  return (
    <RestoreSource
      place={newest && placeOf(newest.repository)}
      secret={read.keys?.secret}
      note={t("restore.volume.stoppedKeys")}
    />
  )
}

/** The rows of the restores of a volume that have something left to do, and the way back after a switch. */
export function VolumeRestores({ project, service, claim }: VolumeProps) {
  const read = reading(useQuery(volumeRestoresQuery(project, claim)))
  if (read.state === "loading") return null
  if (read.state === "failed")
    return (
      <li className="p-4">
        <Problem error={read.error} />
      </li>
    )
  return <VolumeRestoreRows project={project} service={service} claim={claim} data={read.data} />
}

export function VolumeRestoreRows({
  project,
  service,
  claim,
  data,
}: VolumeProps & { data?: Schemas.VolumeRestores }) {
  const restores = (data?.restores ?? []).filter((r) => r.into).slice(0, SHOWN)
  const { shown, hide } = useShownRestores(restores, (r) => `${project}/${r.name}`)
  const original = data?.restoredFrom
  const moved = useShownRestores(original ? [original] : [], () => `${project}/${claim}/moved`)
  if (!data) return null
  return (
    <>
      {data.error && data.error.code !== 404 ? (
        <li className="p-4">
          <UnreadList error={data.error} />
        </li>
      ) : null}
      {data.errors?.length ? (
        <li className="p-4">
          <UnreadKinds errors={data.errors} />
        </li>
      ) : null}
      {moved.shown.map((from) => (
        <MovedRow
          key={from}
          project={project}
          service={service}
          claim={claim}
          original={from}
          onHide={() => moved.hide(from)}
        />
      ))}
      {shown.map((r) => (
        <VolumeRow
          key={r.name}
          project={project}
          service={service}
          claim={claim}
          restore={r}
          read={data}
          onHide={() => hide(r)}
        />
      ))}
    </>
  )
}

const workloadOf = (service: Service) => ({ kind: service.kind, name: service.name })

type RowProps = VolumeProps & {
  restore: Restore
  read: Schemas.VolumeRestores
  onHide: () => void
}

function VolumeRow(props: RowProps) {
  const { restore, claim } = props
  const t = useT()
  if (restore.outcome === "running") return <RunningRow {...props} />
  if (restore.outcome === "failed" || restore.outcome === "partiallyFailed")
    return <FailedRow {...props} />
  if (restore.outcome === "unknown")
    return (
      <RestoreRow
        tone="warn"
        title={t("restore.volume.unknown", restore.into ?? restore.name)}
        sub={[restore.message, missingResult(t, restore)]}
      >
        <HideButton onHide={props.onHide} />
        {restore.finishedAt ? <RestoreAgain {...props} retry /> : null}
      </RestoreRow>
    )
  return restore.into === claim ? <DoneOverRow {...props} /> : <DoneNewRow {...props} />
}

function deniedLog(t: Translate, resource: string | undefined) {
  if (resource === "jobs" || resource === "pods") return t("restore.volume.listDenied", resource)
  return t("restore.volume.logDenied")
}

const lostLog = {
  NotFound: "restore.volume.logGone",
  LogLimit: "restore.volume.logLimit",
  LogLimitBytes: "restore.volume.logIncomplete",
} as const

/** Why the result is not known, and what helps. */
function missingResult(t: Translate, { logError, finishedAt }: Restore) {
  if (!logError) return t(finishedAt ? "restore.volume.logIncomplete" : "restore.volume.noStatus")
  if (isRefused(logError)) return deniedLog(t, logError.denied?.resource)
  const lost = Object.entries(lostLog).find(([reason]) => reason === logError.reason)?.[1]
  if (lost) return t(lost)
  return [t("restore.volume.logUnread"), logError.message].join(t("common.gap"))
}

/** The time the restored files are from, while the backup is still listed. */
function useFilesFrom({ read, restore }: RowProps) {
  const { t, locale } = useI18n()
  const takenAt = read.snapshots.find((s) => s.id === restore.snapshot)?.takenAt
  return takenAt && t("restore.volume.filesFrom", formatDayTime(takenAt, locale))
}

function RunningRow(props: RowProps) {
  const { service, claim, restore } = props
  const t = useT()
  const into = restore.into ?? restore.name
  const stopped = into === claim && service?.replicas?.desired === 0
  return (
    <RestoreRow
      tone="progress"
      title={t(into === claim ? "restore.volume.restoring" : "restore.volume.creating", into)}
      sub={[
        useFilesFrom(props),
        stopped && t("restore.volume.startAfter", service.name),
        t("restore.mayLeave"),
      ]}
    />
  )
}

function FailedRow(props: RowProps) {
  const { restore, onHide } = props
  const t = useT()
  return (
    <RestoreRow
      tone="fail"
      title={t("restore.volume.failed", restore.into ?? restore.name)}
      sub={[restore.message]}
    >
      <HideButton onHide={onHide} />
      <RestoreAgain {...props} retry />
    </RestoreRow>
  )
}

function newDiskHint(overClaim: Schemas.VolumeRestores["overClaim"]) {
  if (overClaim === false) return "restore.volume.stopFirst"
  return overClaim ? "restore.volume.onlyOwn" : "restore.volume.switch"
}

function DoneNewRow(props: RowProps) {
  const { project, service, claim, restore, read, onHide } = props
  const t = useT()
  const into = restore.into ?? restore.name
  const next = newDiskHint(read.overClaim)
  return (
    <RestoreRow
      tone="ok"
      title={t("restore.volume.done", into)}
      sub={[useFilesFrom(props), service && t(next, service.name)]}
    >
      <HideButton onHide={onHide} />
      {!service || read.overClaim === false ? null : read.overClaim ? (
        <RestoreAgain {...props} />
      ) : (
        <Swap
          project={project}
          service={service}
          from={claim}
          to={into}
          label={t("restore.move", [service.name])}
          primary
        />
      )}
    </RestoreRow>
  )
}

function RestoreAgain({
  project,
  service,
  claim,
  restore,
  read,
  retry,
}: RowProps & { retry?: boolean }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const gate = useGate(project, "restoreVolumes")
  if (!storedBackups(read).restorable.some((s) => s.id === restore.snapshot)) return null
  return (
    <>
      <GateTip gate={gate}>
        <Button size="sm" variant="secondary" onClick={() => setOpen(true)}>
          {t(retry ? "restore.volume.retry" : "restore.volume.over")}
        </Button>
      </GateTip>
      {open ? (
        <VolumeRestore
          project={project}
          service={service}
          claim={claim}
          read={read}
          start={restore.snapshot}
          into={retry && restore.into !== claim ? "new" : "current"}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </>
  )
}

function DoneOverRow(props: RowProps) {
  const { project, service, restore, onHide } = props
  const t = useT()
  const filesFrom = useFilesFrom(props)
  const stopped = service?.replicas?.desired === 0
  return (
    <RestoreRow
      tone="ok"
      title={
        service ? t("restore.volume.doneOver", service.name) : t("restore.volume.done", props.claim)
      }
      sub={[filesFrom, stopped && t("restore.volume.stopped", service.name)]}
    >
      {stopped && service ? (
        <StartAgain project={project} service={service} restore={restore} />
      ) : (
        <HideButton onHide={onHide} />
      )}
    </RestoreRow>
  )
}

/** After the switch: the original volume is still there, and the service can go back to it. */
function MovedRow({
  project,
  service,
  claim,
  original,
  onHide,
}: VolumeProps & { original: string; onHide: () => void }) {
  const t = useT()
  if (!service) return null
  return (
    <RestoreRow
      tone="ok"
      title={t("restore.moved", service.name, claim)}
      sub={[t("restore.volume.originalKept", original)]}
    >
      <HideButton onHide={onHide} />
      <Swap
        project={project}
        service={service}
        from={claim}
        to={original}
        label={t("restore.volume.moveBack")}
      />
    </RestoreRow>
  )
}

/** The steps after a restore plan at once: they sit on the volume's page, where a draft would hide them. */
export const useRestorePlanner = (project: string) => usePlanner(project, undefined, true)

function Swap({
  project,
  service,
  from,
  to,
  label,
  primary,
}: {
  project: string
  service: Service
  from: string
  to: string
  label: string
  primary?: boolean
}) {
  const t = useT()
  const planner = useRestorePlanner(project)
  const gate = useGate(project, "changeStorage")
  return (
    <>
      <GateTip gate={gate}>
        <Button
          size="sm"
          variant={primary ? "default" : "secondary"}
          onClick={() =>
            planner.plan({
              title: t("volumeRestore.swapTitle", service.name, to),
              changes: swapToVolume(workloadOf(service), from, to),
              notes: [t("volumeRestore.swapDowntime", service.name), t("volumeRestore.keep", from)],
            })
          }
        >
          {label}
        </Button>
      </GateTip>
      {planner.dialog}
    </>
  )
}

function StartAgain({
  project,
  service,
  restore,
}: {
  project: string
  service: Service
  restore: Restore
}) {
  const t = useT()
  const planner = useRestorePlanner(project)
  const gate = useGate(project, "scale")
  if ((service.replicas?.desired ?? 0) > 0) return null
  const start = () =>
    planner.plan({
      title: t("volumeRestore.startTitle", service.name),
      changes: [{ op: "scale", workload: workloadOf(service), replicas: restore.replicas ?? 1 }],
    })
  return (
    <>
      <GateTip gate={gate}>
        <Button size="sm" onClick={start}>
          {t("volumeRestore.startTitle", service.name)}
        </Button>
      </GateTip>
      {planner.dialog}
    </>
  )
}
