// What the server concludes about the cluster's backups, in words.
import type { Schemas } from "@/api/client"
import type { Translate } from "@/i18n"

export function verdictWords(
  t: Translate,
  { state, location, schedule }: Schemas.BackupVerdict,
): string {
  switch (state) {
    case "locationUnavailable":
      return t(`clusterBackups.cause.${location?.problem ?? "other"}`, location?.name ?? "")
    case "timesUnknown":
      return t("clusterBackups.cause.timesUnknown", schedule ?? "")
    case "notInstalled":
      return t("clusterBackups.cause.unknown")
    default:
      return t(`clusterBackups.cause.${state}`)
  }
}
