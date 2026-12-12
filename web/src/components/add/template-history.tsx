import { useId } from "react"
import { Switch } from "@zeabur-oss/design-system/components/switch"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Label } from "@zeabur-oss/design-system/components/label"
import type { DeployedTemplate } from "@/api/zeabur"
import { FormField } from "@/components/form-field"
import { useT } from "@/i18n"

export function releaseBlocked(installed?: DeployedTemplate) {
  return installed?.releasePending || installed?.releaseRevision === 0
}

export function ReleaseSettings({
  installed,
  record,
  onRecord,
  restore,
  onRestore,
}: {
  installed?: DeployedTemplate
  record: boolean
  onRecord: (value: boolean) => void
  restore: number
  onRestore: (value: number) => void
}) {
  const t = useT()
  const id = useId()
  if (!installed)
    return (
      <div className="flex flex-col gap-1">
        <div className="flex items-center gap-2">
          <Switch size="sm" id={id} checked={record} onCheckedChange={onRecord} />
          <Label htmlFor={id}>{t("add.recordRelease")}</Label>
        </div>
        <p className="type-meta text-secondary">{t("add.recordNote")}</p>
      </div>
    )
  if (releaseBlocked(installed))
    return (
      <p role="alert" className="type-body">
        {t("add.releaseBlocked")}
      </p>
    )
  const n = installed.releaseRevision
  if (!n) return null
  const history = installed.releaseHistory ?? []
  return (
    <div className="flex flex-col gap-2">
      <p className="type-body">{t("add.releaseVersion", String(n))}</p>
      {(installed.releaseLatest ?? n) > n ? (
        <p role="alert" className="type-body">
          {t("add.releaseFailed")}
        </p>
      ) : null}
      {history.length ? (
        <FormField label={t("add.releaseAction")}>
          <Select
            size="sm"
            value={String(restore)}
            onValueChange={(value) => onRestore(Number(value))}
            items={[
              { value: "0", label: t("add.updateCopy") },
              ...history.map((v) => ({
                value: String(v),
                label: t("add.restoreTitle", String(v)),
              })),
            ]}
          />
        </FormField>
      ) : null}
      <p className="type-meta text-secondary">
        {t(restore ? "add.restoreNote" : "add.replayNote")}
      </p>
    </div>
  )
}
