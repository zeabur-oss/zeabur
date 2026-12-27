import { Link } from "@tanstack/react-router"

import { usePages } from "@/components/gate"
import { useT } from "@/i18n"
import { clusterPages } from "@/model/pages"

/** What to do before Zeabur Builder may build in the project. */
export function BuildsNotAllowed() {
  const t = useT()
  const mayOpen = usePages(clusterPages).open
  return (
    <p>
      {t("builds.reason.NamespaceNotAllowed")}
      {mayOpen ? (
        <>
          {" "}
          <Link
            to="/cluster"
            hash="cluster-gaps"
            className="font-medium underline underline-offset-2"
          >
            {t("suggestions.title")}
          </Link>
        </>
      ) : null}
    </p>
  )
}
