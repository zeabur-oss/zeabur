import type { Schemas } from "@/api/client"
import { useT } from "@/i18n"
import { gapText } from "@/lib/gap"

/** The fields of the operator's objects Zeabur could not use, so what needs them is not known. */
export function Gaps({ gaps }: { gaps: Schemas.ViewGap[] }) {
  const t = useT()
  if (gaps.length === 0) return null
  return (
    <div className="flex flex-col gap-1 border-t border-rule py-2.5">
      <p className="type-meta text-muted-foreground">{t("db.gap.title")}</p>
      <ul className="flex flex-col gap-0.5 text-sm wrap-anywhere">
        {gaps.map((gap) => (
          <li key={`${gap.object ?? ""}|${gap.path}|${gap.version}|${gap.reason.type}`}>
            {gapText(t, gap)}
          </li>
        ))}
      </ul>
    </div>
  )
}
