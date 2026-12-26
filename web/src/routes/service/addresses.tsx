// Why a domain of a service waits.
import type { useT } from "@/i18n"
import type { Overview } from "@/model/overview"

export function waitingWords(
  t: ReturnType<typeof useT>,
  waits: ReturnType<Overview["waiting"]["get"]>,
  name: string,
): string | undefined {
  if (waits === "cause") return t("trace.waiting", name)
  if (waits === "stopped") return t("trace.stopped", name)
  return waits === "noReplica" ? t("trace.noReplica") : undefined
}
