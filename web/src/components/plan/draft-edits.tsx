import type { SaidEdit } from "@/components/plan/draft"
import { useT } from "@/i18n"

/** Edits in one line. A phone has room for their names only. */
export function DraftEdits({ edits }: { edits: readonly SaidEdit[] }) {
  const t = useT()
  return (
    <span className="max-sm:whitespace-normal">
      {edits.map(({ name, value }, index) => (
        <span key={name}>
          {index > 0 ? t("common.sep") : null}
          <span className="font-medium text-main">{name}</span>
          {value ? <span className="font-normal max-sm:hidden"> {value}</span> : null}
        </span>
      ))}
    </span>
  )
}
