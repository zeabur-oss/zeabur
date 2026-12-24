import { useRef, useState } from "react"
import CaretRightIcon from "~icons/ph/caret-right"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { VolumeBackups } from "@/components/volume-backups"
import {
  useVolumeFills,
  VolumeFullNote,
  VolumeUse,
  VolumeUseMissing,
} from "@/components/volume-use"
import { Amount, AmountInput } from "@/components/amount-input"
import { FormField } from "@/components/form-field"
import {
  kindWord,
  newDiskSize,
  placementWords,
  reclaimWords,
  StorageClassField,
  useStorage,
} from "@/components/storage-class"
import { useHold } from "@/components/plan/draft"
import { usePlanner } from "@/components/plan/planner"
import { SettingButton, SettingDrawer, SettingRow, useReadOnly } from "@/components/setting-rows"
import { StatusPill } from "@/components/status"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Switch } from "@zeabur-oss/design-system/components/switch"
import { ContainerField } from "@/routes/service/container-field"
import { useT, type Translate } from "@/i18n"
import { createdKey, entrance } from "@/lib/created"
import { plainAmount } from "@/lib/quantity"
import { cn } from "@/lib/utils"
import { claimOf, type Service } from "@/model/service"
import { claimMounts, type VolumeFill } from "@/model/volume-use"
import {
  canGrow,
  chosenClass,
  claimStorage,
  classNamed,
  copiesOf,
  placementOf,
  type ProjectStorage,
  someGrow,
} from "@/model/storage"
import {
  changesOf,
  claimNameOf,
  nameOf,
  problemsOf,
  rowState,
  type VolumeProblem,
  type VolumeRow,
} from "@/model/volume-edit"
import { accessModes } from "@/routes/service/volume"

type Mount = Schemas.Mount

const rowId = (container: string, mountPath: string) => `${container}/${mountPath}`

/** The volume as the cluster has it, to edit. */
const rowOf = (container: string, mount: Mount, multi: boolean): VolumeRow => {
  const was = {
    mountPath: mount.mountPath,
    size: mount.size ?? "",
    readOnly: mount.readOnly ?? false,
    claim: claimOf(mount),
  }
  return {
    ...was,
    id: rowId(container, mount.mountPath),
    container: multi ? container : undefined,
    was,
    removed: false,
    name: null,
    claimName: null,
    accessMode: "ReadWriteOnce",
  }
}

/** The volumes with their edits, which wait in the draft. */
function useVolumeEdits(service: Service, mounts: ReturnType<typeof claimMounts>, multi: boolean) {
  const t = useT()
  const readOnly = useReadOnly()
  const workload = { kind: service.kind, name: service.name }
  // Changed and added volumes only; the rest follow the cluster.
  const [all, setEdits] = useState<VolumeRow[]>([])
  // The edit of a volume that is gone goes with it.
  const mounted = new Set(mounts.map(({ container, mount }) => rowId(container, mount.mountPath)))
  const edits = all.filter((row) => !row.was || mounted.has(row.id))
  const save = (row: VolumeRow) =>
    setEdits((all) => [
      ...all.filter((r) => r.id !== row.id),
      ...(rowState(row) === "same" ? [] : [row]),
    ])
  const undo = (row: VolumeRow) => setEdits((all) => all.filter((r) => r.id !== row.id))
  const live = mounts.map(({ container, mount }) => ({
    mount,
    row:
      edits.find((r) => r.id === rowId(container, mount.mountPath)) ??
      rowOf(container, mount, multi),
  }))
  const added = edits.filter((r) => !r.was)
  const rows = [...live.map(({ row }) => row), ...added]
  const taken = new Set(otherMounts(service).map(({ mount }) => mount.mountPath))
  /** What is wrong with a volume as typed, beside the others. */
  const problemOf = (typed: VolumeRow) =>
    problemsOf([...rows.filter((r) => r.id !== typed.id), typed], taken).get(typed.id)
  const problems = edits.filter((row) => problemOf(row))
  const changes = readOnly ? [] : changesOf(edits, workload)
  useHold(
    "storage",
    changes.length > 0
      ? {
          changes,
          said: edits.map((row) => volumeSaid(t, row)),
          blocked: problems.length > 0 ? t("storage.blocked", problems.length) : undefined,
          scope: {
            ops: ["addVolume", "expandVolume", "editMount", "removeVolume"],
            workload,
          },
        }
      : undefined,
  )
  return { live, added, rows, problemOf, save, undo }
}

/** The service's volumes, each edited in a drawer, and the way to add one. */
export function StorageRows({ project, service }: { project: string; service: Service }) {
  const t = useT()
  const mounts = claimMounts(service)
  const volumes = useVolumeFills(
    project,
    service,
    mounts.map(({ mount }) => claimOf(mount)),
  )
  const storage = useStorage(project)
  const containers = service.containers.filter((c) => !c.init)
  const multi = containers.length > 1
  const { editable, addable } = rightsOver(service)
  const { live, added, rows, problemOf, save, undo } = useVolumeEdits(service, mounts, multi)
  const shared = { workload: service.name, storage, problemOf, onSave: save }
  return (
    <>
      <VolumesRow
        service={service}
        count={rows.length}
        containers={multi ? containers : undefined}
        {...shared}
      />
      {live.map(({ row, mount }) => (
        <VolumeSetting
          key={row.id}
          {...shared}
          project={project}
          service={service}
          row={row}
          mount={mount}
          fill={volumes.fill(claimOf(mount))}
          editable={editable}
          removable={addable}
          onUndo={() => undo(row)}
        />
      ))}
      {added.map((row) => (
        <VolumeSetting
          key={row.id}
          {...shared}
          project={project}
          service={service}
          row={row}
          containers={multi ? containers : undefined}
          editable
          removable
          onUndo={() => undo(row)}
        />
      ))}
      {volumes.missing ? (
        <div className="px-5 py-3">
          <VolumeUseMissing reason={volumes.missing} />
        </div>
      ) : null}
      {editable && !addable && mounts.length > 0 ? (
        <p className="px-5 py-3 type-meta text-secondary">{t("form.statefulVolumes")}</p>
      ) : null}
      <OtherMounts service={service} />
    </>
  )
}

/** A Job's template cannot change; a StatefulSet's volumes come from its claim templates. */
const rightsOver = ({ kind }: Service) => ({
  editable: kind !== "Job",
  addable: kind !== "Job" && kind !== "StatefulSet",
})

/** What volumes are for, and the way to add one. */
function VolumesRow({
  service,
  count,
  containers,
  ...editing
}: Editing & { service: Service; count: number; containers?: readonly { name: string }[] }) {
  const t = useT()
  const nextId = useRef(0)
  const [adding, setAdding] = useState<VolumeRow>()
  const { editable, addable } = rightsOver(service)
  if (count > 0 && !addable) return null
  const empty = editable ? "form.statefulVolumes" : "storage.emptyJob"
  const start = () =>
    setAdding({
      id: `new-${nextId.current++}`,
      container: containers?.[0]?.name,
      mountPath: "",
      size: newDiskSize(editing.storage),
      readOnly: false,
      removed: false,
      name: null,
      claimName: null,
      accessMode: "ReadWriteOnce",
    })
  return (
    <SettingRow
      label={t("storage.title")}
      hint={t(count > 0 ? "storage.about" : addable ? "storage.none" : empty)}
    >
      {addable ? <SettingButton onClick={start}>{t("form.addVolume")}</SettingButton> : null}
      {adding ? (
        <VolumeDrawer
          {...editing}
          row={adding}
          containers={containers}
          onClose={() => setAdding(undefined)}
        />
      ) : null}
    </SettingRow>
  )
}

/** The backups of the service's volumes, a section of their own. */
export function StorageBackups({ project, service }: { project: string; service: Service }) {
  const mounts = claimMounts(service).map(({ mount }) => mount)
  return (
    <VolumeBackups
      project={project}
      service={service}
      claims={mounts.map(claimOf)}
      mounts={Object.fromEntries(mounts.map((mount) => [claimOf(mount), mount]))}
    />
  )
}

const otherMounts = (service: Service) =>
  service.containers.flatMap((c) =>
    c.mounts
      .filter((m) => m.kind !== "PersistentVolumeClaim")
      .map((mount) => ({ container: c.name, mount })),
  )

/** Files that do not come from a volume of the service's own: its config files, Secrets and scratch space. */
function OtherMounts({ service }: { service: Service }) {
  const t = useT()
  const other = otherMounts(service)
  if (other.length === 0) return null
  return (
    <SettingRow
      label={t("storage.otherMounts")}
      hint={
        <span className="flex flex-col gap-1 pt-1">
          {other.map(({ container, mount }) => (
            <span key={rowId(container, mount.mountPath)} className="flex flex-wrap gap-x-2">
              <span className="type-mono text-main" translate="no">
                {mount.mountPath}
              </span>
              {mountWords(t, mount)}
            </span>
          ))}
        </span>
      }
    />
  )
}

/** A volume edit in a few words, for the bar that holds it. */
function volumeSaid(t: Translate, row: VolumeRow): string {
  const { was } = row
  const mountPath = row.mountPath.trim()
  if (!was) return t("storage.said.added", mountPath)
  if (row.removed) return t("storage.said.removed", was.mountPath)
  const size = (value: string) => plainAmount(t, value, "bytes")
  return t(
    "storage.said.changed",
    was.mountPath,
    t(
      "common.list",
      [
        mountPath !== was.mountPath &&
          t("draft.fromTo", t("storage.mountPath"), was.mountPath, mountPath),
        row.size.trim() !== was.size &&
          t("draft.fromTo", t("form.size"), size(was.size), size(row.size)),
        row.readOnly !== was.readOnly &&
          (row.readOnly ? t("storage.readOnly") : t("storage.writable")),
      ].filter((part) => part !== false),
    ),
  )
}

interface Editing {
  workload: string
  storage: ProjectStorage | undefined
  problemOf: (row: VolumeRow) => VolumeProblem | undefined
  onSave: (row: VolumeRow) => void
}

function VolumeSetting({
  project,
  service,
  row,
  mount,
  fill,
  containers,
  editable,
  removable,
  onUndo,
  ...editing
}: Editing & {
  project: string
  service: Service
  row: VolumeRow
  /** As in the cluster; absent for a volume the apply will add. */
  mount?: Mount
  fill?: VolumeFill
  containers?: readonly { name: string }[]
  editable: boolean
  removable: boolean
  onUndo: () => void
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const path = row.mountPath.trim()
  // An undo of another volume can take back the path this one was given.
  const problem = rowState(row) === "same" ? undefined : editing.problemOf(row)
  const size = <Amount value={row.size} dimension="bytes" fallback="—" />
  return (
    <SettingRow
      label={
        <span
          className={cn(
            "type-mono wrap-anywhere",
            row.removed && "line-through",
            mount &&
              entrance(
                createdKey.volume({ kind: service.kind, name: service.name }, mount.mountPath),
              ),
          )}
          translate="no"
        >
          {path}
        </span>
      }
      container={row.container}
      hint={
        <VolumeFacts
          service={service}
          row={row}
          mount={mount}
          fill={fill}
          storage={editing.storage}
        />
      }
      error={problem && t(`storage.problem.${problem}`)}
      value={size}
    >
      <div className="flex items-center gap-2">
        <span className="mr-1 type-body tabular-nums">{size}</span>
        {row.removed || !editable ? null : (
          <SettingButton label={`${t("common.edit")} ${path}`} onClick={() => setOpen(true)}>
            {t("common.edit")}
          </SettingButton>
        )}
        <VolumeRemoval
          project={project}
          service={service}
          row={row}
          mount={removable ? mount : undefined}
          onUndo={onUndo}
        />
      </div>
      {open ? (
        <VolumeDrawer
          {...editing}
          row={row}
          mount={mount}
          containers={containers}
          removable={removable}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </SettingRow>
  )
}

/** Takes back a volume that is added or unmounted, or deletes one the cluster has. */
function VolumeRemoval({
  project,
  service,
  row,
  mount,
  onUndo,
}: {
  project: string
  service: Service
  row: VolumeRow
  /** Absent for a volume that cannot be deleted here. */
  mount?: Mount
  onUndo: () => void
}) {
  const t = useT()
  const state = rowState(row)
  if (state === "removed" || state === "added")
    return (
      <Button variant="ghost" size="sm" onClick={onUndo}>
        {t(state === "removed" ? "vars.undo" : "storage.dropNew")}
      </Button>
    )
  // A claim that is not there has nothing to delete.
  if (!mount?.status) return null
  return (
    <DeleteVolume project={project} service={service} container={row.container} mount={mount} />
  )
}

const stateWord = {
  added: ["vars.state.added", "text-ok-strong"],
  changed: ["vars.state.changed", "text-warn-strong"],
  removed: ["storage.unmounts", "text-fail-strong"],
} as const

/** Every replica of a Deployment mounts its claims; a StatefulSet's replicas each have their own. */
const nodeOf = (service: Service) =>
  service.kind === "StatefulSet" ? undefined : (service.pods.find((p) => p.node)?.node ?? undefined)

/** Under a volume's path: what the draft does to it, where it is kept, and how full it is. */
function VolumeFacts({
  service,
  row,
  mount,
  fill,
  storage,
}: {
  service: Service
  row: VolumeRow
  mount?: Mount
  fill?: VolumeFill
  storage: ProjectStorage | undefined
}) {
  const t = useT()
  const state = rowState(row)
  const [word, tone] = state === "same" ? [] : stateWord[state]
  return (
    <span className="flex min-w-0 flex-col gap-1.5">
      {word ? <span className={tone}>{t(word)}</span> : null}
      {mount ? (
        <>
          <StorageLine mount={mount} storage={storage} podNode={nodeOf(service)} />
          {mount.status === "Bound" ? null : <Phase mount={mount} />}
        </>
      ) : null}
      {row.readOnly ? <span>{t("storage.readOnly")}</span> : null}
      {fill ? (
        <>
          <VolumeUse fill={fill} className="max-w-64" />
          <VolumeFullNote fill={fill} grows={canGrow(storage, mount?.storageClass)} />
        </>
      ) : null}
    </span>
  )
}

function DeleteVolume({
  project,
  service,
  container,
  mount,
}: {
  project: string
  service: Service
  container?: string
  mount: Mount
}) {
  const t = useT()
  const planner = usePlanner(project)
  const claim = claimOf(mount)
  const workload = { kind: service.kind, name: service.name }
  const label = t("storage.delete", mount.mountPath)
  return (
    <>
      <Button
        variant="muted"
        size="icon-sm"
        aria-label={label}
        title={label}
        onClick={() =>
          planner.plan({
            title: label,
            service: workload,
            changes: [
              { op: "removeVolume", workload, container, mountPath: mount.mountPath },
              {
                op: "delete",
                resource: { group: "", version: "v1", resource: "persistentvolumeclaims" },
                name: claim,
              },
            ],
            summary: {
              lines: [t("storage.deleteSaid", service.name, mount.mountPath, claim)],
              action: t("action.deleteVolume"),
            },
          })
        }
      >
        <TrashIcon aria-hidden="true" />
      </Button>
      {planner.dialog}
    </>
  )
}

function Phase({ mount }: { mount?: Mount }) {
  const t = useT()
  if (!mount?.status) return null
  return (
    <StatusPill health={mount.status === "Bound" ? "ok" : "warn"} size="sm">
      {phaseWord(mount.status, t)}
    </StatusPill>
  )
}

function StorageLine({
  mount,
  storage,
  podNode,
}: {
  mount: Mount
  storage: ProjectStorage | undefined
  podNode?: string
}) {
  const t = useT()
  const storageClass = classNamed(storage, mount.storageClass)
  const claim = claimStorage(storage, claimOf(mount))
  const placement = placementOf(claim, storageClass, podNode)
  const copies = copiesOf(claim)
  const parts = [
    storageClass
      ? t("storage.option", kindWord(t, storageClass), storageClass.name, false)
      : (mount.storageClass ?? undefined),
    copies && t("storage.copies", copies.ready, copies.wanted),
    placement ? placementWords(t, placement) : undefined,
    storageClass
      ? t(storageClass.allowExpansion ? "storage.canGrow" : "storage.cannotGrow")
      : undefined,
    storageClass ? reclaimWords(t, storageClass) : undefined,
  ].filter((part) => part !== undefined)
  if (parts.length === 0) return null
  return <span className="type-meta text-secondary">{parts.join(t("common.sep"))}</span>
}

function VolumeDrawer({
  row,
  mount,
  workload,
  storage,
  containers,
  removable = false,
  problemOf,
  onSave,
  onClose,
}: Editing & {
  row: VolumeRow
  mount?: Mount
  /** The containers a new volume can go into, when there are several. */
  containers?: readonly { name: string }[]
  removable?: boolean
  onClose: () => void
}) {
  const t = useT()
  const { was } = row
  return (
    <SettingDrawer
      title={was ? t("storage.editTitle", was.mountPath) : t("form.addVolume")}
      description={was ? undefined : t("storage.about")}
      initial={row}
      invalid={(value) => problemOf(value) !== undefined}
      onSave={onSave}
      onClose={onClose}
    >
      {(value, set, tried) => {
        const problem = problemOf(value)
        return (
          <>
            <VolumeFields
              value={value}
              set={set}
              storage={storage}
              mount={mount}
              problem={tried || value.mountPath.trim() !== "" ? problem : undefined}
            />
            {was ? null : (
              <>
                <NewVolumePlace row={value} storage={storage} containers={containers} set={set} />
                <Collapsible>
                  <CollapsibleTrigger variant="disclosure">
                    <CaretRightIcon aria-hidden="true" />
                    {t("form.advanced")}
                  </CollapsibleTrigger>
                  <CollapsibleContent>
                    <NewVolumeDetails row={value} workload={workload} problem={problem} set={set} />
                  </CollapsibleContent>
                </Collapsible>
              </>
            )}
            {was && removable ? (
              <div className="flex flex-col items-start gap-1.5 border-t border-v2-border pt-4">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => {
                    onSave({ ...row, removed: true })
                    onClose()
                  }}
                >
                  {t("storage.unmount")}
                </Button>
                <p className="type-meta text-secondary">{t("storage.unmountHint")}</p>
              </div>
            ) : null}
          </>
        )
      }}
    </SettingDrawer>
  )
}

/** The path, size and access of a volume. */
function VolumeFields({
  value,
  set,
  storage,
  mount,
  problem,
}: {
  value: VolumeRow
  set: (patch: Partial<VolumeRow>) => void
  storage: ProjectStorage | undefined
  mount?: Mount
  problem?: VolumeProblem
}) {
  const t = useT()
  const errors = (...kinds: VolumeProblem[]) =>
    problem && kinds.includes(problem) ? [t(`storage.problem.${problem}`)] : []
  const kept = mount ? classNamed(storage, mount.storageClass) : undefined
  const fixed = kept?.allowExpansion === false ? kept : undefined
  return (
    <>
      <FormField label={t("storage.mountPath")} errors={errors("badPath", "pathTaken")}>
        <Input
          size="sm"
          mono
          placeholder="/data"
          value={value.mountPath}
          autoComplete="off"
          onChange={(event) => set({ mountPath: event.target.value })}
        />
      </FormField>
      <FormField
        label={t("form.size")}
        hint={
          fixed
            ? t("storage.fixed", fixed.name, someGrow(storage))
            : value.was && t("form.sizeHint")
        }
        errors={errors("badSize", "shrinks")}
      >
        <AmountInput
          dimension="bytes"
          disabled={fixed !== undefined}
          value={value.size}
          onChange={(size) => set({ size })}
        />
      </FormField>
      {value.was ? (
        <label className="flex items-center justify-between type-body font-medium">
          {t("form.readOnly")}
          <Switch checked={value.readOnly} onCheckedChange={(readOnly) => set({ readOnly })} />
        </label>
      ) : null}
    </>
  )
}

/** The container and the storage class of a new volume. */
function NewVolumePlace({
  row,
  storage,
  containers = [],
  set,
}: {
  row: VolumeRow
  storage: ProjectStorage | undefined
  containers?: readonly { name: string }[]
  set: (patch: Partial<VolumeRow>) => void
}) {
  const t = useT()
  return (
    <>
      <ContainerField
        containers={containers}
        value={row.container ?? ""}
        label={t("storage.container")}
        onChange={(container) => set({ container })}
      />
      <StorageClassField
        storage={storage}
        value={row.storageClass}
        growth
        onChange={(name) => set({ storageClass: chosenClass(storage, name) })}
      />
    </>
  )
}

function NewVolumeDetails({
  row,
  workload,
  problem,
  set,
}: {
  row: VolumeRow
  workload: string
  problem?: VolumeProblem
  set: (patch: Partial<VolumeRow>) => void
}) {
  const t = useT()
  const errors = (...kinds: VolumeProblem[]) =>
    problem && kinds.includes(problem) ? [t(`storage.problem.${problem}`)] : []
  return (
    <div className="flex flex-col gap-4 pt-2">
      <FormField label={t("form.volumeName")} errors={errors("badName", "nameTaken")}>
        <Input
          size="sm"
          mono
          value={nameOf(row)}
          onChange={(event) => set({ name: event.target.value })}
        />
      </FormField>
      <FormField
        label={t("form.claimName")}
        hint={t("form.claimNameHint")}
        errors={errors("badClaimName")}
      >
        <Input
          size="sm"
          mono
          value={claimNameOf(workload, row)}
          onChange={(event) => set({ claimName: event.target.value })}
        />
      </FormField>
      <FormField label={t("form.accessMode")} hint={t("form.accessModeHint")}>
        <Select
          size="sm"
          value={row.accessMode}
          onValueChange={(accessMode) => set({ accessMode })}
          translate="no"
          items={accessModes.map((mode) => ({ value: mode, label: mode }))}
        />
      </FormField>
    </div>
  )
}

function phaseWord(phase: string, t: Translate): string {
  if (phase === "Bound") return t("storage.bound")
  if (phase === "Pending") return t("storage.pending")
  if (phase === "Lost") return t("storage.lost")
  return phase
}

function mountWords(t: Translate, mount: Mount): string {
  const name = mount.object?.name ?? mount.name
  switch (mount.kind) {
    case "ConfigMap":
      return t("storage.fromConfig", name)
    case "Secret":
      return t("storage.fromSecret", name)
    case "EmptyDir":
    case "Ephemeral":
      return t("storage.scratch")
    case "DownwardAPI":
    case "Projected":
      return t("storage.fromCluster")
    default:
      return mount.name
  }
}
