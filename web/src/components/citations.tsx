import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"

import type { Schemas } from "@/api/client"
import { useT } from "@/i18n"

/** Where a rule comes from. */
export function Citations({ gap }: { gap: Schemas.Gap }) {
  const t = useT()
  return gap.citations.map((c) => (
    <a
      key={c.url}
      href={c.url}
      target="_blank"
      rel="noreferrer noopener"
      className="inline-flex items-center gap-1 type-body text-main underline"
    >
      {c.title}
      <ArrowSquareOutIcon className="size-3.5" aria-hidden="true" />
      <span className="sr-only">{t("settings.opensInNewTab")}</span>
    </a>
  ))
}
