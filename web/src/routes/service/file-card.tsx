import type { ReactNode } from "react"

import { useT, type Translate } from "@/i18n"
import type { Mount } from "@/routes/service/file-paths"
import { Card } from "@zeabur-oss/design-system/components/card"

export function FileCard({ children }: { children: ReactNode }) {
  const t = useT()
  return (
    <Card variant="list" role="region" aria-label={t("tab.files")}>
      {children}
    </Card>
  )
}

/** One sentence where the files would be. */
export const Say = ({ children }: { children: ReactNode }) => (
  <p className="px-4 py-12 text-center type-body text-secondary">{children}</p>
)

function noteOf(t: Translate, mount: Mount): string {
  const object = mount.object ?? undefined
  if (mount.kind === "configMap" && object) return t("files.note.configMap", object)
  if (mount.kind === "secret" && object) return t("files.note.secret", object)
  const from = mount.kind === "claim" && object ? t("files.note.claim", object) : undefined
  if (mount.readOnly)
    return [from, t("files.note.readOnly")].filter(Boolean).join(t("files.note.gap"))
  if (from) return from
  if (mount.kind === "image") return t("files.note.image")
  return t(mount.lost ? "files.note.emptyDir" : "files.note.other")
}

/** What happens to the files of a mount. */
export function FileNote({ mount }: { mount: Mount }) {
  const t = useT()
  return <p className="px-1 type-meta text-secondary">{noteOf(t, mount)}</p>
}
