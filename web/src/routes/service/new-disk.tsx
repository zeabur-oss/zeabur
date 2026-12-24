// Adds a disk to a service: the folder its files are in, then where they are kept. What only some
// clusters or programs need is under Advanced.
import { useState } from "react"

import { AmountInput } from "@/components/amount-input"
import { optionWords } from "@/components/disks/words"
import { FormField } from "@/components/form-field"
import { useDeploy } from "@/components/plan/deploy"
import { useReplaceDowntime } from "@/components/plan/draft-words"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { newDiskSize, StorageClassField } from "@/components/storage-class"
import { useT } from "@/i18n"
import { placeKey, placeOptions, type PlaceOption } from "@/model/disk"
import type { Service } from "@/model/service"
import { chosenClass, classNamed, type ProjectStorage } from "@/model/storage"
import {
  changesOf,
  claimNameOf,
  nameOf,
  type VolumeProblem,
  type VolumeRow,
} from "@/model/volume-edit"
import { ContainerField } from "@/routes/service/container-field"
import { Advanced, DiskPathField, type SetRow, useProblems } from "@/routes/service/disk-fields"
import { accessModes } from "@/routes/service/volume"
import { Input } from "@zeabur-oss/design-system/components/input"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"
import { Select } from "@zeabur-oss/design-system/components/select"

const blankDisk = (storage: ProjectStorage | undefined, container?: string): VolumeRow => ({
  id: "new",
  container,
  mountPath: "",
  size: "",
  readOnly: false,
  removed: false,
  name: null,
  claimName: null,
  accessMode: "ReadWriteOnce",
  // Without a default class a claim that names none waits for ever.
  storageClass: classNamed(storage, undefined)
    ? undefined
    : placeOptions(storage)[0]?.storageClass.name,
})

export function NewDiskDrawer({
  project,
  service,
  storage,
  containers,
  problemOf,
  onClose,
}: {
  project: string
  service: Service
  storage: ProjectStorage | undefined
  /** The containers it can go into, when there are several. */
  containers?: readonly { name: string }[]
  problemOf: (row: VolumeRow) => VolumeProblem | undefined
  onClose: () => void
}) {
  const t = useT()
  const [typed, setTyped] = useState(() => blankDisk(storage, containers?.[0]?.name))
  const [size, setSize] = useState<string>()
  const [tried, setTried] = useState(false)
  const { deploy, deploying, refusal, dialog } = useDeploy(project, onClose)
  const set: SetRow = (patch) => setTyped((v) => ({ ...v, ...patch }))
  const storageClass = classNamed(storage, typed.storageClass)
  const unlimited = storageClass?.ignoresSize ?? false
  // Asked only where it is a limit; the claim needs one all the same.
  const asked = unlimited ? undefined : size
  const row = { ...typed, size: asked ?? newDiskSize(storage) }
  const problem = tried || row.mountPath.trim() !== "" ? problemOf(row) : undefined
  const errors = useProblems(problem)
  const workload = { kind: service.kind, name: service.name }
  const add = () => {
    setTried(true)
    if (deploying || row.mountPath.trim() === "" || problemOf(row)) return
    void deploy({ title: t("disk.add"), changes: changesOf([row], workload) })
  }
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
        <DiskPathField
          row={row}
          hint={t("disk.pathHint")}
          problem={tried && row.mountPath.trim() === "" ? "badPath" : problem}
          set={set}
        />
        <ContainerField
          containers={containers ?? []}
          value={row.container ?? ""}
          label={t("storage.container")}
          onChange={(container) => set({ container })}
        />
        <PlaceField storage={storage} row={row} set={set} />
        {unlimited ? null : (
          <FormField
            label={t("disk.size")}
            hint={t("disk.newSizeHint", storageClass?.allowExpansion)}
            errors={errors("badSize")}
          >
            <AmountInput dimension="bytes" value={row.size} onChange={setSize} />
          </FormField>
        )}
        <WhatHappens project={project} service={service} row={row} unlimited={unlimited} />
        <Advanced>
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

/** Where the files are kept, in plain words; nothing to ask in a cluster with one place. */
function PlaceField({
  storage,
  row,
  set,
}: {
  storage: ProjectStorage | undefined
  row: VolumeRow
  set: SetRow
}) {
  const t = useT()
  const options = placeOptions(storage)
  if (options.length < 2) return null
  const chosen = classNamed(storage, row.storageClass)
  const choose = (option: PlaceOption | undefined) =>
    option && set({ storageClass: chosenClass(storage, option.storageClass.name) })
  return (
    <div className="flex flex-col gap-2">
      <span id="disk-place" className="type-body font-medium text-main">
        {t("disk.fact.place")}
      </span>
      <RadioGroup
        aria-labelledby="disk-place"
        value={chosen ? placeKey(chosen) : ""}
        onValueChange={(key) => choose(options.find((option) => option.key === key))}
      >
        {options.map((option) => (
          <RadioOption key={option.key} value={option.key} {...optionWords(t, option)} />
        ))}
      </RadioGroup>
    </div>
  )
}

function WhatHappens({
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
  const replicas = service.replicas?.desired ?? 0
  const path = row.mountPath.trim()
  const lines = [
    service.kind === "CronJob" ? t("draft.nextRun") : undefined,
    downtime === undefined
      ? undefined
      : t(downtime ? "disk.new.interrupts" : "disk.new.rolls", service.name),
    t("disk.new.empty", path.startsWith("/") ? path : undefined),
    unlimited ? t("disk.new.shared") : undefined,
    service.kind === "Deployment" && replicas > 1 && row.accessMode === "ReadWriteOnce"
      ? t("disk.new.sameServer", replicas)
      : undefined,
  ].filter((line) => line !== undefined)
  return (
    <section aria-label={t("disk.new.happens")} className="flex flex-col gap-2">
      <span className="type-body font-medium text-main">{t("disk.new.happens")}</span>
      <ul className="flex list-disc flex-col gap-2 pl-5 type-body text-main marker:text-tertiary">
        {lines.map((line) => (
          <li key={line}>{line}</li>
        ))}
      </ul>
    </section>
  )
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
