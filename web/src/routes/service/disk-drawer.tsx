// One disk of a service: what it is, then what can change. Someone who can change nothing sees the
// same facts.
import type { ReactNode } from "react"

import { AmountInput } from "@/components/amount-input"
import { useDiskBackup } from "@/components/disks/backup"
import { DiskFacts, Fact } from "@/components/disks/facts"
import { FormField } from "@/components/form-field"
import { useReplacement } from "@/components/plan/draft-words"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { SettingDrawer } from "@/components/setting-rows"
import { kindWord } from "@/components/storage-class"
import { useI18n, useT } from "@/i18n"
import { formatDayTime } from "@/lib/format"
import { deleteHint, type Disk } from "@/model/disk"
import type { Service } from "@/model/service"
import { someGrow, type ProjectStorage } from "@/model/storage"
import type { VolumeProblem, VolumeRow } from "@/model/volume-edit"
import type { MissingReason } from "@/model/volume-use"
import { Advanced, DiskPathField, type SetRow, useProblems } from "@/routes/service/disk-fields"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Switch } from "@zeabur-oss/design-system/components/switch"

export interface Shown {
  project: string
  service: Service
  disk: Disk
  row: VolumeRow
  missing?: MissingReason
  /** To the service's backups, when the page shown is not the one that has them. */
  onBackups?: () => void
}

/** Its claim, or for several replicas the name their claims start with. */
const diskName = ({ disk, row }: Pick<Shown, "disk" | "row">) =>
  disk.claims.length === 1 ? (disk.claims[0] ?? "") : (row.was?.claim ?? "").replace(/-0$/, "")

export function DiskView({ onClose, ...shown }: Shown & { onClose: () => void }) {
  const t = useT()
  return (
    <FormDrawer
      title={diskName(shown)}
      onClose={onClose}
      footer={
        <div className="flex justify-end">
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("common.close")}
          </Button>
        </div>
      }
    >
      <div className="flex flex-col gap-4">
        <Facts {...shown} onLeave={onClose} />
        <Advanced>
          <Kept disk={shown.disk} />
        </Advanced>
      </div>
    </FormDrawer>
  )
}

export function DiskEdit({
  storage,
  problemOf,
  onSave,
  onUnmount,
  onDelete,
  onClose,
  saveLabel,
  ...shown
}: Shown & {
  saveLabel?: string
  storage: ProjectStorage | undefined
  problemOf: (row: VolumeRow) => VolumeProblem | undefined
  onSave: (row: VolumeRow) => void
  /** Absent where the disk stays with its service. */
  onUnmount?: () => void
  onDelete?: () => void
  onClose: () => void
}) {
  const t = useT()
  const { disk, project, service } = shown
  const replacement = useReplacement(project, { kind: service.kind, name: service.name })
  return (
    <SettingDrawer
      title={diskName(shown)}
      initial={shown.row}
      invalid={(value) => problemOf(value) !== undefined}
      saveLabel={saveLabel}
      onSave={onSave}
      onClose={onClose}
    >
      {(value, set) => {
        const problem = problemOf(value)
        return (
          <>
            <Facts {...shown} onLeave={onClose} />
            <SizeField disk={disk} storage={storage} value={value} problem={problem} set={set} />
            <DiskPathField
              row={value}
              hint={t("common.sentences", [t("disk.moveHint"), replacement?.line])}
              problem={problem}
              set={set}
            />
            <Advanced>
              <label className="flex items-center justify-between type-body font-medium">
                {t("form.readOnly")}
                <Switch
                  checked={value.readOnly}
                  onCheckedChange={(readOnly) => set({ readOnly })}
                />
              </label>
              <Kept disk={disk} />
            </Advanced>
            {onUnmount || onDelete ? (
              <div className="flex flex-col gap-3 border-t border-v2-border pt-4 type-body">
                {onUnmount ? (
                  <Leave hint={t("storage.unmountHint")}>
                    <Button type="button" variant="outline" size="sm" onClick={onUnmount}>
                      {t("storage.unmount")}
                    </Button>
                  </Leave>
                ) : null}
                {onDelete ? (
                  <Leave hint={deleteHint(t, disk.storageClass?.reclaimPolicy)}>
                    <Button
                      type="button"
                      variant="secondary-destructive"
                      size="sm"
                      onClick={onDelete}
                    >
                      {t("disk.delete")}
                    </Button>
                  </Leave>
                ) : null}
              </div>
            ) : null}
          </>
        )
      }}
    </SettingDrawer>
  )
}

const Leave = ({ hint, children }: { hint: string; children: ReactNode }) => (
  <div className="flex flex-wrap items-center justify-between gap-3">
    <span className="min-w-0 flex-1 basis-48 text-secondary">{hint}</span>
    {children}
  </div>
)

function Facts({
  project,
  service,
  disk,
  row,
  missing,
  onBackups,
  onLeave,
}: Shown & { onLeave: () => void }) {
  const { t, locale } = useI18n()
  const backup = useDiskBackup(project, disk.claims)
  const user = row.container && row.container !== service.name ? row.container : service.name
  return (
    <DiskFacts
      disk={disk}
      missing={missing}
      usedBy={t("disk.usedBy", user, row.was?.mountPath ?? row.mountPath)}
    >
      {backup ? (
        <Fact label={t("backups.title")}>
          <button
            type="button"
            className="text-left underline-offset-2 hover:underline"
            onClick={() => {
              onLeave()
              if (onBackups) return onBackups()
              document.getElementById("storage-backups")?.scrollIntoView({ block: "start" })
            }}
          >
            {backup.latest
              ? t("disk.latestBackup", formatDayTime(backup.latest, locale))
              : t("backups.none")}
          </button>
        </Fact>
      ) : null}
    </DiskFacts>
  )
}

/** Its size, where that is a limit and can grow; else how to get more room. */
function SizeField({
  disk,
  storage,
  value,
  problem,
  set,
}: {
  disk: Disk
  storage: ProjectStorage | undefined
  value: VolumeRow
  problem?: VolumeProblem
  set: SetRow
}) {
  const t = useT()
  const errors = useProblems(problem)("badSize", "shrinks")
  if (disk.unlimited) return null
  if (disk.storageClass?.allowExpansion === false)
    return <p className="type-body text-secondary">{t("disk.fixed", someGrow(storage))}</p>
  return (
    <FormField
      label={t("disk.size")}
      hint={
        errors.length > 0
          ? undefined
          : disk.storageClass
            ? t("disk.sizeHint")
            : t("disk.newSizeHint")
      }
      errors={errors}
    >
      <AmountInput dimension="bytes" value={value.size} onChange={(size) => set({ size })} />
    </FormField>
  )
}

/** The names the cluster knows it by, its storage class, and what that does with the data of a
 * deleted disk. */
export function Kept({ disk: { claims, storageClass } }: { disk: Disk }) {
  const t = useT()
  const reclaimPolicy = storageClass?.reclaimPolicy
  return (
    <dl className="type-body">
      <Fact label={t("disk.fact.names")}>
        {claims.map((claim) => (
          <span key={claim} className="block type-mono" translate="no">
            {claim}
          </span>
        ))}
      </Fact>
      {storageClass ? (
        <Fact label={t("storage.class")}>
          {t("storage.option", kindWord(t, storageClass), storageClass.name, storageClass.default)}
          {reclaimPolicy === "Delete" || reclaimPolicy === "Retain" ? (
            <span className="block text-secondary">
              {t("storage.defaultAfterDelete", reclaimPolicy === "Retain")}
            </span>
          ) : null}
        </Fact>
      ) : null}
    </dl>
  )
}
