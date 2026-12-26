// Restoring a volume from its backups: into a new volume the service can switch to, or over the
// current one while the service is stopped.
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

/** The backups to choose from: one in an earlier place cannot be restored. */
const restorable = (read: Schemas.VolumeRestores | undefined) =>
  read?.schedule ? read.snapshots.filter((s) => !s.elsewhere) : []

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
  const snapshots = restorable(useQuery(volumeRestoresQuery(project, claim)).data)
  if (snapshots.length === 0) return null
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
          snapshots={snapshots}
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
  const snapshots = restorable(read.data)
  if (snapshots.length > 0)
    return <VolumeRestore {...props} snapshots={snapshots} onClose={onClose} />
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

/** Which of the two places a kind of service can restore into. A StatefulSet's volumes come from its
 * claim templates, so a new one cannot take their place; only a service with replicas can stop. */
function placesOf(t: Translate, service: Service | undefined) {
  if (!service) return { noCurrent: t("restore.volume.noService"), understood: "" }
  return {
    noNew: service.kind === "StatefulSet" ? t("restore.volume.fixed") : undefined,
    noCurrent:
      service.kind === "StatefulSet" || service.kind === "Deployment"
        ? undefined
        : t("restore.volume.cannotStop"),
    understood: t("restore.understood", service.name),
  }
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

function VolumeRestore({
  project,
  service,
  claim,
  mount,
  snapshots,
  onClose,
}: VolumeProps & {
  mount?: Schemas.Mount
  snapshots: Schemas.VolumeSnapshot[]
  onClose: () => void
}) {
  const t = useT()
  const places = placesOf(t, service)
  const { held, dialog } = useDiskInUse(project, claim, !places.noCurrent)
  // Stopping the service here must not lose how many replicas it had.
  const [replicas] = useState(service?.replicas?.desired)
  const plan = async ({ backup, into }: RestoreChoice) => {
    const target: Schemas.RestoreTarget =
      into.type === "new" || !service
        ? { type: "newClaim", name: into.type === "new" ? into.name : claim }
        : { type: "claim", replicas }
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
        moments={snapshots.map((s) => ({ id: s.id, at: s.takenAt }))}
        places={{ ...places, held }}
        newName={{
          label: t("volumeRestore.name"),
          initial: restoredName(claim, new Date(), VOLUME_NAME.maxLength),
          hint:
            mount?.size && mount.storageClass
              ? t("volumeRestore.sameAs", plainAmount(t, mount.size, "bytes"), mount.storageClass)
              : undefined,
          problem: (name) =>
            fits(name, VOLUME_NAME) && name !== claim ? undefined : t("volumeRestore.badName"),
        }}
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
            takenAt={data.snapshots.find((s) => s.id === r.snapshot)?.takenAt}
            onHide={() => hide(r)}
          />
        ))}
      </RestoreRows>
    </>
  )
}

const workloadOf = (service: Service) => ({ kind: service.kind, name: service.name })

type RowProps = VolumeProps & { restore: Restore; takenAt?: string; onHide: () => void }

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

function DoneNewRow({ project, service, claim, restore, takenAt, onHide }: RowProps) {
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
      {/* A StatefulSet always mounts the volumes its claim templates made. */}
      {!service || service.kind === "StatefulSet" ? null : (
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
