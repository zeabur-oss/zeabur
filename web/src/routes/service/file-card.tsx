import type { ReactNode } from "react"

import { useT, type Translate } from "@/i18n"
import { sourceOf, type Mount } from "@/routes/service/file-paths"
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

function noteOf(t: Translate, { kind, object, lost }: Mount): string {
  if (object && (kind === "claim" || kind === "configMap" || kind === "secret"))
    return t(`files.note.${kind}`, object)
  if (kind === "image") return t("files.note.image")
  return t(lost ? "files.note.emptyDir" : "files.note.other")
}

/** What happens to the files of a mount. */
export function FileNote({ mount }: { mount?: Mount }) {
  const t = useT()
  if (!mount) return null
  // A ConfigMap's and a Secret's files are read-only in every pod, and edited through the object.
  const readOnly = mount.readOnly && sourceOf(mount) === undefined
  return (
    <p className="px-1 type-meta text-secondary">
      {noteOf(t, mount)} {readOnly ? t("files.note.readOnly") : null}
    </p>
  )
}
