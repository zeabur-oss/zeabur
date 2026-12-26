// Adds a disk to a service: the folder its files are in, then where they are kept. What only some
// clusters or programs need is under Advanced.
import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import { nodesQuery } from "@/api/queries"
import { AmountInput } from "@/components/amount-input"
import { PlaceField } from "@/components/disks/place-field"
import { FormField } from "@/components/form-field"
import { useDeploy } from "@/components/plan/deploy"
import { useReplaceDowntime } from "@/components/plan/draft-words"
import { WhatHappens } from "@/components/plan/what-happens"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { newDiskSize, StorageClassField } from "@/components/storage-class"
import { useT } from "@/i18n"
import { newDiskClass } from "@/model/disk"
import type { Service } from "@/model/service"
import { chosenClass, classNamed, lacksClass, type ProjectStorage } from "@/model/storage"
import {
  changesOf,
  claimNameOf,
  freeName,
  nameOf,
  type VolumeProblem,
  type VolumeRow,
} from "@/model/volume-edit"
import { ContainerField } from "@/routes/service/container-field"
import { Advanced, DiskPathField, type SetRow, useProblems } from "@/routes/service/disk-fields"
import { accessModes } from "@/routes/service/volume"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"

const blankDisk = (container?: string): VolumeRow => ({
  id: "new",
  container,
  mountPath: "",
  size: "",
  readOnly: false,
  removed: false,
  name: null,
  claimName: null,
  accessMode: "ReadWriteOnce",
})

interface NewDiskProps {
  project: string
  service: Service
  storage: ProjectStorage | undefined
  /** The containers it can go into, when there are several. */
  containers?: readonly { name: string }[]
  problemOf: (row: VolumeRow) => VolumeProblem | undefined
  onClose: () => void
}

/** The disk as typed, on the class that suits the cluster until the person picks one. */
function useTypedDisk(storage: ProjectStorage | undefined, container?: string) {
  const servers = useQuery(nodesQuery).data?.items.length
  const [typed, setTyped] = useState(() => blankDisk(container))
  const [size, setSize] = useState<string>()
  const set: SetRow = (patch) => setTyped((v) => ({ ...v, ...patch }))
  // Picking the default names no class either.
  const storageClass = "storageClass" in typed ? typed.storageClass : newDiskClass(storage, servers)
  const picked = classNamed(storage, storageClass)
  const unlimited = picked?.ignoresSize ?? false
  // Asked only where it is a limit; the claim needs one all the same.
  const asked = unlimited ? undefined : size
  const row = { ...typed, storageClass, size: asked ?? newDiskSize(storage) }
  return { row, unlimited, grows: picked?.allowExpansion, set, setSize }
}

const isUntyped = (row: VolumeRow) => row.mountPath.trim() === ""

/** The disk with a volume name that the service has free, until the person types one. */
function namedDisk(service: Service, row: VolumeRow): VolumeRow {
  if (isUntyped(row) || row.name !== null) return row
  const taken = new Set(service.containers.flatMap((c) => c.mounts.map((m) => m.name)))
  return { ...row, name: freeName(row.mountPath, taken) }
}

/** The disk as typed, what is wrong with it, and its deploy. */
function useNewDisk({ project, service, storage, containers, problemOf, onClose }: NewDiskProps) {
  const t = useT()
  const typed = useTypedDisk(storage, containers?.[0]?.name)
  const row = namedDisk(service, typed.row)
  const [tried, setTried] = useState(false)
  const { deploy, ...deployment } = useDeploy(project, onClose)
  const blank = isUntyped(row)
  const noClass = lacksClass(storage, row.storageClass) ? "noClass" : undefined
  const wrong = blank ? "badPath" : (problemOf(row) ?? noClass)
  const problem = (blank || wrong === noClass) && !tried ? undefined : wrong
  const add = () => {
    setTried(true)
    if (deployment.deploying || wrong) return
    const workload = { kind: service.kind, name: service.name }
    void deploy({ title: t("disk.add"), changes: changesOf([row], workload) })
  }
  const errors = useProblems(problem)
  return { ...typed, row, problem, errors, add, ...deployment }
}

export function NewDiskDrawer(props: NewDiskProps) {
  const t = useT()
  const { project, service, storage, containers, onClose } = props
  const disk = useNewDisk(props)
  const { row, problem, unlimited, set, setSize, add, deploying, refusal, dialog } = disk
  return (
    <FormDrawer
      title={t("disk.add")}
      onClose={onClose}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={add}
          disabled={deploying}
          label={t("disk.add")}
        />
      }
    >
      <ReviewForm onReview={add}>
        <DiskPathField row={row} hint={t("disk.pathHint")} problem={problem} set={set} />
        <ContainerField
          containers={containers ?? []}
          value={row.container ?? ""}
          label={t("storage.container")}
          onChange={(container) => set({ container })}
        />
        <PlaceField
          storage={storage}
          value={row.storageClass}
          onChange={(name) => set({ storageClass: name })}
        />
        {unlimited ? null : (
          <FormField
            label={t("disk.size")}
            hint={t("disk.newSizeHint", disk.grows)}
            errors={disk.errors("badSize")}
          >
            <AmountInput dimension="bytes" value={row.size} onChange={setSize} />
          </FormField>
        )}
        <Effects project={project} service={service} row={row} unlimited={unlimited} />
        <Advanced refused={problem === "noClass" || problem === "nameTaken"}>
          <Details
            row={row}
            storage={storage}
            workload={service.name}
            problem={problem}
            set={set}
          />
        </Advanced>
        {refusal ? <Problem error={refusal} /> : null}
      </ReviewForm>
      {dialog}
    </FormDrawer>
  )
}

const desired = (service: Service) => service.replicas?.desired ?? 0

/** Whether replicas have to be on one server to use the same disk. */
const sharedByReplicas = (service: Service, { accessMode }: VolumeRow) =>
  service.kind === "Deployment" && desired(service) > 1 && accessMode === "ReadWriteOnce"

function Effects({
  project,
  service,
  row,
  unlimited,
}: {
  project: string
  service: Service
  row: VolumeRow
  unlimited: boolean
}) {
  const t = useT()
  const downtime = useReplaceDowntime(project, { kind: service.kind, name: service.name })
  const path = row.mountPath.trim()
  const lines = [
    service.kind === "CronJob" ? t("draft.nextRun") : undefined,
    downtime === undefined
      ? undefined
      : t(downtime ? "disk.new.interrupts" : "disk.new.rolls", service.name),
    t("disk.new.empty", path.startsWith("/") ? path : undefined),
    unlimited ? t("disk.new.shared") : undefined,
    sharedByReplicas(service, row) ? t("disk.new.sameServer", desired(service)) : undefined,
  ].filter((line) => line !== undefined)
  return <WhatHappens title={t("disk.new.happens")} lines={lines} />
}

/** The storage class, the names and the access mode of a new disk. */
function Details({
  row,
  storage,
  workload,
  problem,
  set,
}: {
  row: VolumeRow
  storage: ProjectStorage | undefined
  workload: string
  problem?: VolumeProblem
  set: SetRow
}) {
  const t = useT()
  const errors = useProblems(problem)
  return (
    <>
      <StorageClassField
        storage={storage}
        value={row.storageClass}
        onChange={(name) => set({ storageClass: chosenClass(storage, name) })}
        errors={errors("noClass")}
      />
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
      <FormField
        label={t("disk.volumeName")}
        hint={t("disk.volumeNameHint")}
        errors={errors("badName", "nameTaken")}
      >
        <Input
          size="sm"
          mono
          value={nameOf(row)}
          onChange={(event) => set({ name: event.target.value })}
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
    </>
  )
}
