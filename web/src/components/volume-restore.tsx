// Restoring a volume from its backups: into a new volume the service can switch to, or over the
// current one while the service is stopped, for a volume the server says can be restored over.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import { isUnread, type Schemas } from "@/api/client"
import { volumeRestoresQuery } from "@/api/queries"
import { rules } from "@/api/rules"
import * as zeabur from "@/api/zeabur"
import { GateTip, useGate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { UnreadKinds, UnreadList } from "@/components/refused"
import { Problem } from "@/components/problem"
import { RestoreForm } from "@/components/restore-form"
import { HideButton, RestoreRow, RestoreRows, useShownRestores } from "@/components/restore-rows"
import { useDiskInUse } from "@/components/volume-users"
import { type Translate, useI18n, useT } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { plainAmount } from "@/lib/quantity"
import { unreadError } from "@/lib/status"
import { restoredName } from "@/model/database-restore"
import type { RestoreChoice, RestoreForm as Form } from "@/model/restore-form"
import { fits } from "@/model/rules"
import { swapToVolume } from "@/model/volume-backups"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"

type Service = Schemas.Service
type Restore = Schemas.VolumeRestore
type Restores = Schemas.VolumeRestores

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
  const data = useQuery(volumeRestoresQuery(project, claim)).data
  if (!data || data.snapshots.length === 0) return null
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
          stored={data}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </>
  )
}

/** The restore form of a volume, once its stored backups are read; for a list, which does not
 * read them for each row. */
export function RestoreVolumeDrawer({
  onClose,
  ...props
}: VolumeProps & { mount?: Schemas.Mount; onClose: () => void }) {
  const t = useT()
  const read = useQuery(volumeRestoresQuery(props.project, props.claim))
  if (read.data && read.data.snapshots.length > 0)
    return <VolumeRestore {...props} stored={read.data} onClose={onClose} />
  if (read.isPending) return null
  const unread = unreadError(read.data)
  return (
    <Drawer
      open
      onOpenChange={(open) => (open ? undefined : onClose())}
      title={t("restore.title", props.service?.name ?? props.claim)}
      closeLabel={t("common.close")}
    >
      {isUnread(read) ? (
        <Problem error={read.error} />
      ) : unread ? (
        <UnreadList error={unread} />
      ) : (
        <p className="type-body text-secondary">{t("volumeRestore.noSnapshot")}</p>
      )}
    </Drawer>
  )
}

function stepsOf(t: Translate, service: string | undefined) {
  return (when: string, into: Form["into"], name: string) => {
    if (!service) return [t("restore.volume.create", name, when), t("restore.volume.checkNew")]
    return into === "current"
      ? [
          t("restore.volume.stop", service),
          t("restore.volume.clear", when),
          t("restore.volume.checkStart", service),
        ]
      : [
          t("restore.volume.create", name, when),
          t("restore.volume.unchanged", service),
          t("restore.volume.check"),
        ]
  }
}

/** Each stored backup, with why one in another place cannot be restored. */
const momentsOf = (t: Translate, snapshots: Schemas.VolumeSnapshot[]) =>
  snapshots.map(({ id, takenAt, repository, elsewhere }) => ({
    id,
    at: takenAt,
    refused: elsewhere ? t("restore.volume.elsewhere", repository.replace(/^s3:/, "")) : undefined,
  }))

/** The name of the new volume, which is as large as the one it is restored from. */
const newNameOf = (t: Translate, claim: string, mount: Schemas.Mount | undefined) => ({
  label: t("volumeRestore.name"),
  initial: restoredName(claim, new Date(), VOLUME_NAME.maxLength),
  hint:
    mount?.size && mount.storageClass
      ? t("volumeRestore.sameAs", plainAmount(t, mount.size, "bytes"), mount.storageClass)
      : undefined,
  problem: (name: string) =>
    fits(name, VOLUME_NAME) && name !== claim ? undefined : t("volumeRestore.badName"),
})

function VolumeRestore({
  project,
  service,
  claim,
  mount,
  stored,
  onClose,
}: VolumeProps & {
  mount?: Schemas.Mount
  stored: Restores
  onClose: () => void
}) {
  const t = useT()
  const over = stored.overClaim ? service : undefined
  const { held, dialog } = useDiskInUse(project, claim, over !== undefined)
  // Stopping the service here must not lose how many replicas it had.
  const [replicas] = useState(service?.replicas?.desired)
  const plan = async ({ backup, into }: RestoreChoice) => {
    const target: Schemas.RestoreTarget =
      into.type === "new" ? { type: "newClaim", name: into.name } : { type: "claim", replicas }
    const { changes } = await zeabur.planVolumeRestore(project, claim, {
      snapshot: backup?.id ?? "",
      into: target,
    })
    return {
      title: t(
        into.type === "new" ? "volumeRestore.newTitle" : "volumeRestore.inPlaceTitle",
        claim,
      ),
      changes,
      notes: [t("volumeRestore.asUser"), t("volumeRestore.warnRepo")],
    }
  }
  return (
    <>
      <RestoreForm
        project={project}
        name={service?.name ?? claim}
        moments={momentsOf(t, stored.snapshots)}
        over={over && { understood: t("restore.understood", over.name), held }}
        note={() => (over ? t("restore.volume.clearsNow") : undefined)}
        newName={newNameOf(t, claim, mount)}
        steps={stepsOf(t, service?.name)}
        missing={(into) => t(into === "current" ? "restore.volume.lost" : "restore.volume.missing")}
        plan={plan}
        onClose={onClose}
      />
      {dialog}
    </>
  )
}

/** The restores of a volume that have something left to do, and the way back after a switch. */
export function VolumeRestores({ project, service, claim }: VolumeProps) {
  const data = useQuery(volumeRestoresQuery(project, claim)).data
  const restores = (data?.restores ?? []).filter((r) => r.into).slice(0, SHOWN)
  const { shown, hide } = useShownRestores(restores, (r) => `${project}/${r.name}`)
  const original = data?.restoredFrom
  const moved = useShownRestores(original ? [original] : [], () => `${project}/${claim}/moved`)
  if (!data || data.error) return null
  return (
    <>
      <UnreadKinds errors={data.errors} />
      <RestoreRows>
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
            overClaim={data.overClaim}
            takenAt={data.snapshots.find((s) => s.id === r.snapshot)?.takenAt}
            onHide={() => hide(r)}
          />
        ))}
      </RestoreRows>
    </>
  )
}

const workloadOf = (service: Service) => ({ kind: service.kind, name: service.name })

type RowProps = VolumeProps & {
  restore: Restore
  overClaim?: boolean
  takenAt?: string
  onHide: () => void
}

function VolumeRow(props: RowProps) {
  const { restore, claim } = props
  if (restore.outcome === "running" || restore.outcome === "unknown")
    return <RunningRow {...props} />
  if (restore.outcome !== "succeeded") return <FailedRow {...props} />
  return restore.into === claim ? <DoneOverRow {...props} /> : <DoneNewRow {...props} />
}

function useDataFrom(takenAt: string | undefined) {
  const { t, locale } = useI18n()
  return takenAt && t("restore.dataFrom", formatDayTime(takenAt, locale))
}

function RunningRow({ service, claim, restore, takenAt }: RowProps) {
  const t = useT()
  const into = restore.into ?? restore.name
  const stopped = into === claim && service?.replicas?.desired === 0
  return (
    <RestoreRow
      tone="progress"
      title={t(into === claim ? "restore.volume.restoring" : "restore.volume.creating", into)}
      sub={[
        useDataFrom(takenAt),
        stopped && t("restore.volume.startAfter", service.name),
        t("restore.mayLeave"),
      ]}
    />
  )
}

function FailedRow({ project, service, claim, restore, onHide }: RowProps) {
  const t = useT()
  const into = restore.into ?? restore.name
  return (
    <RestoreRow tone="fail" title={t("restore.volume.failed", into)} sub={[restore.message]}>
      <HideButton onHide={onHide} />
      {into === claim && service ? (
        <StartAgain project={project} service={service} restore={restore} />
      ) : null}
    </RestoreRow>
  )
}

function DoneNewRow({ project, service, claim, restore, overClaim, takenAt, onHide }: RowProps) {
  const t = useT()
  const into = restore.into ?? restore.name
  return (
    <RestoreRow
      tone="ok"
      title={t("restore.volume.done", into)}
      sub={[
        useDataFrom(takenAt),
        service && t("restore.volume.stillOriginal", service.name),
        t("volumeRestore.check"),
      ]}
    >
      <HideButton onHide={onHide} />
      {/* A service whose volume can be restored over can use no other. */}
      {!service || overClaim ? null : (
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

function DoneOverRow({ project, service, restore, takenAt, onHide }: RowProps) {
  const t = useT()
  if (!service) return null
  const stopped = !service.replicas?.desired
  return (
    <RestoreRow
      tone="ok"
      title={t("restore.volume.doneOver")}
      sub={[
        useDataFrom(takenAt),
        stopped && t("restore.volume.stillStopped", service.name),
        t("volumeRestore.check"),
      ]}
    >
      {stopped ? (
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
        label={t("restore.moveBack")}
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
