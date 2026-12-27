import type { saveProblem } from "@/components/data-object"
import { useT } from "@/i18n"

/** Why the editor's changes cannot be saved, once the read has ended. */
export function SaveProblem({
  problem,
  data: { pending, error },
}: {
  problem: ReturnType<typeof saveProblem>
  data: { pending: boolean; error: unknown }
}) {
  const t = useT()
  if (!problem || pending || error) return null
  return (
    <p role="alert" className="text-sm text-secondary">
      {problem === "stale"
        ? `${t("sentence.files.file_changed")} ${t("sentence.files.file_changed.fix")}`
        : t("data.unavailable")}
    </p>
  )
}
