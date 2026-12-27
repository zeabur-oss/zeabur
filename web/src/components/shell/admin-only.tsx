import type { ReactNode } from "react"
import { Link } from "@tanstack/react-router"
import LockSimpleIcon from "~icons/ph/lock-simple"

import { buttonVariants } from "@zeabur-oss/design-system/components/button"

import { usePages } from "@/components/gate"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { EmptyPage } from "@/components/empty-page"
import { Column } from "@/components/page"
import { Problem } from "@/components/problem"
import { pagesOfRoute } from "@/model/pages"

/** The page at `route`, or the note when the server does not let the person open it. Nothing shows
 * until the server has answered. */
export function GatedPage({ route, children }: { route: string; children: ReactNode }) {
  const pages = pagesOfRoute(route)
  const access = usePages(pages ?? [])
  if (pages === undefined || access.open) return children
  if (access.pending) return null
  if (!access.error) return <AdminOnly />
  return (
    <Column>
      <Problem error={access.error} />
    </Column>
  )
}

/** What a member sees in place of a page that is only for cluster administrators. */
function AdminOnly() {
  const t = useT()
  return (
    <Column>
      <EmptyPage icon={LockSimpleIcon} title={t("shell.adminOnly")} text={t("shell.adminOnlyHint")}>
        <Link to="/projects" className={cn(buttonVariants({ variant: "secondary" }))}>
          {t("common.backToProjects")}
        </Link>
      </EmptyPage>
    </Column>
  )
}
