import { Link } from "@tanstack/react-router"

import { usePages } from "@/components/gate"
import { useT } from "@/i18n"
import { clusterPages } from "@/model/pages"

/** What to do before Zeabur Builder may build in the project; the page's name leads there. */
export function BuildsNotAllowed() {
  const t = useT()
  const mayOpen = usePages(clusterPages).open
  const text = t("builds.reason.NamespaceNotAllowed")
  const name = t("suggestions.title")
  const at = text.indexOf(name)
  if (!mayOpen || at < 0) return <p>{text}</p>
  return (
    <p>
      {text.slice(0, at)}
      <Link to="/cluster" hash="cluster-gaps" className="font-medium underline underline-offset-2">
        {name}
      </Link>
      {text.slice(at + name.length)}
    </p>
  )
}
