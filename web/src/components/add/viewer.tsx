import LockSimpleIcon from "~icons/ph/lock-simple"

import { EmptyPage } from "@/components/empty-page"
import { useT } from "@/i18n"

/** In place of a form, for someone whose role adds nothing to the project. */
export function Viewer({ project }: { project: string }) {
  const t = useT()
  return (
    <EmptyPage
      icon={LockSimpleIcon}
      title={t("add.viewer.title", project)}
      text={t("add.viewer.ask")}
    />
  )
}
