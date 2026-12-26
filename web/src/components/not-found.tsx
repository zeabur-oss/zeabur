import { Link } from "@tanstack/react-router"
import MagnifyingGlassIcon from "~icons/ph/magnifying-glass"

import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { EmptyPage } from "@/components/empty-page"
import { Column } from "@/components/page"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"

export function NotFound() {
  const t = useT()
  return (
    <Column>
      <EmptyPage icon={MagnifyingGlassIcon} title={t("common.notFound")}>
        <Link to="/projects" className={cn(buttonVariants({ variant: "secondary" }))}>
          {t("common.backToProjects")}
        </Link>
      </EmptyPage>
    </Column>
  )
}
