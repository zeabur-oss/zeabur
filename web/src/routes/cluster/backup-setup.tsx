// Without Velero one form turns backups on: where they go. Installing Velero, setting the location
// and the daily schedule follow, each with its plan first.
import type { Schemas } from "@/api/client"
import { GateTip, type Gate } from "@/components/gate"
import { useT } from "@/i18n"
import { browserOffset, localWords } from "@/lib/backup-time"
import { timeZoneChoice } from "@/lib/stores"
import { locationForm, scheduleForm } from "@/model/cluster-backups"
import { LocationEditor } from "@/routes/cluster/backup-location"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"

export function TurnOn({
  velero,
  gate,
  onTurnOn,
}: {
  /** The component that installs Velero; absent when the person cannot see it. */
  velero: string | undefined
  gate: Gate
  onTurnOn: (location: Schemas.BackupsPlanRequest) => void
}) {
  const t = useT()
  const utc = timeZoneChoice.useValue() === "utc"
  const form = scheduleForm(undefined)
  const time = form.time && localWords(t, form.time, utc ? 0 : browserOffset())
  return (
    <Card>
      <section aria-label={t("clusterBackups.setup.title")} className="flex flex-col gap-5 p-5">
        <div className="flex flex-col gap-1">
          <h2 className="type-heading text-main">{t("clusterBackups.setup.title")}</h2>
          <p className="type-body text-secondary">{t("clusterBackups.setup.body")}</p>
        </div>
        <LocationEditor
          editing={false}
          initial={locationForm(undefined)}
          gate={gate}
          onReview={onTurnOn}
          footer={
            <div className="flex flex-wrap items-center justify-between gap-3 border-t border-main pt-4">
              <span className="type-body text-secondary">
                {t("clusterBackups.setup.installs", time ?? "", form.keepDays)}
              </span>
              <GateTip gate={gate}>
                <Button type="submit" size="sm" disabled={!velero}>
                  {t("clusterBackups.setup.title")}
                </Button>
              </GateTip>
            </div>
          }
        />
      </section>
    </Card>
  )
}
