import { Select } from "@zeabur-oss/design-system/components/select"
import type { DeployedTemplate } from "@/api/zeabur"
import { FormField } from "@/components/form-field"
import { useT } from "@/i18n"

/** The workload and recorded versions, with older versions available to restore. */
export function ReleaseSettings({
  installed,
  restore,
  onRestore,
}: {
  installed: DeployedTemplate
  restore: number
  onRestore: (value: number) => void
}) {
  const t = useT()
  const n = installed.releaseRevision
  if (!n) return null
  const workload = installed.workloadRevision
  const history = installed.releaseHistory ?? []
  return (
    <div className="flex flex-col gap-2">
      <p className="type-body">
        {workload && workload !== n
          ? t("add.releaseDifference", String(workload), String(n))
          : t("add.releaseVersion", String(n))}
      </p>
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
