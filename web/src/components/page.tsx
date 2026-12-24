import { Link } from "@tanstack/react-router"
import type { ComponentProps, ReactNode } from "react"

import { useT } from "@/i18n"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import {
  Empty,
  EmptyContent,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

export function LoadingRows({
  rows = 3,
  label,
  delay,
}: {
  rows?: number
  label: string
  delay?: ComponentProps<typeof Skeleton>["delay"]
}) {
  return (
    <output className="flex flex-col gap-2" aria-live="polite">
      <span className="sr-only">{label}</span>
      {Array.from({ length: rows }, (_, i) => (
        <Skeleton key={i} delay={delay} className="h-10 w-full" />
      ))}
    </output>
  )
}

/** A page whose object does not exist: what is missing, and the way back. */
function Missing({ title, back }: { title: string; back: ReactNode }) {
  return (
    <Empty>
      <EmptyHeader>
        <EmptyMedia>
          <Illustration kind="empty" seed="projects" />
        </EmptyMedia>
        <EmptyTitle>{title}</EmptyTitle>
      </EmptyHeader>
      <EmptyContent>{back}</EmptyContent>
    </Empty>
  )
}

const back = buttonVariants({ variant: "outline" })

export function MissingProject({ project }: { project: string }) {
  const t = useT()
  return (
    <Missing
      title={t("project.notFound", project)}
      back={
        <Link to="/projects" className={back}>
          {t("deleting.toProjects")}
        </Link>
      }
    />
  )
}

/** Something a project does not have. */
export function MissingIn({ project, title }: { project: string; title: string }) {
  const t = useT()
  return (
    <Missing
      title={title}
      back={
        <Link to="/projects/$project" params={{ project }} className={back}>
          {t("project.back")}
        </Link>
      }
    />
  )
}

/** The page's column, for what shows before a page has its data: loading, an error, not found. */
export function Column({ children }: { children: ReactNode }) {
  return (
    <PageColumn width="content" className="my-6 md:my-8">
      {children}
    </PageColumn>
  )
}
