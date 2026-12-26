import type { ReactNode } from "react"

import { ListRow } from "@/components/list-row"
import { useT } from "@/i18n"
import { hiddenRestores, hideRestore } from "@/lib/stores"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Container } from "@zeabur-oss/design-system/components/container"
import type { Tone } from "@zeabur-oss/design-system/variants/tone"

/** The restores still worth a look: each until the person hides it. */
export function useShownRestores<T>(restores: T[], keyOf: (restore: T) => string) {
  const hidden = hiddenRestores.useValue()
  return {
    shown: restores.filter((r) => !hidden.includes(keyOf(r))),
    hide: (restore: T) => hideRestore(keyOf(restore)),
  }
}

/** One card for how far each restore is and what is left to do, at the top of the page it started
 * on. Its rows decide for themselves whether there is something to say. */
export function RestoreRows({ children }: { children: ReactNode }) {
  const t = useT()
  return (
    <Container
      title={t("restore.action")}
      aria-label={t("restore.action")}
      variant="list"
      className="not-has-[li]:hidden"
    >
      <ul className="flex flex-col divide-y divide-main">{children}</ul>
    </Container>
  )
}

export function RestoreRow({
  tone,
  title,
  note,
  sub,
  children,
}: {
  tone: Tone
  title: string
  /** Whole sentences, on lines of their own. */
  note?: string
  /** Its parts, joined; the empty ones are left out. */
  sub: (string | false | null | undefined)[]
  children?: ReactNode
}) {
  const t = useT()
  return (
    <ListRow
      tone={tone}
      title={title}
      sub={
        <>
          {note ? <span className="block">{note}</span> : null}
          {sub.filter(Boolean).join(t("common.sep"))}
        </>
      }
    >
      {children}
    </ListRow>
  )
}

export function HideButton({ onHide }: { onHide: () => void }) {
  const t = useT()
  return (
    <Button variant="ghost" size="sm" onClick={onHide}>
      {t("restore.hide")}
    </Button>
  )
}
