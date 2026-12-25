import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"
import CaretUpDownIcon from "~icons/ph/caret-up-down"
import CheckIcon from "~icons/ph/check"
import MagnifyingGlassIcon from "~icons/ph/magnifying-glass"

import type { Schemas } from "@/api/client"
import { projectsQuery } from "@/api/queries"
import { ProjectGlyph } from "@/components/shell/project-glyph"
import { StatusDot } from "@/components/status"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@zeabur-oss/design-system/components/popover"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { useT } from "@/i18n"
import { loadedValue } from "@/lib/status"
import { cn } from "@/lib/utils"
import { projectTitle, readable, standing } from "@/model/project"

const triggerClass = "inline-flex shrink-0 items-center justify-center"

const optionClass =
  "flex w-full items-center gap-2 rounded-lg px-2 text-left outline-none hover:bg-muted focus-visible:bg-muted"

/** A project's worst health; none while it has no services or not all of it was read. */
function ProjectDot({ project }: { project: Schemas.ProjectSummary }) {
  const state = standing(project)
  if (!state || state === "unread" || state === "partial") return null
  if (loadedValue(project.workloads)?.health.services === 0) return null
  return <StatusDot health={state} className="shrink-0" />
}

export function ProjectSwitcher({ current }: { current: string }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  // Reads every project, so only once a person asks for the list.
  const projects = useQuery({ ...projectsQuery, enabled: open })
  const [filter, setFilter] = useState("")
  // Projects first, then namespaces, by name; system namespaces only when one is open.
  const items = readable(projects.data?.items ?? [])
    .filter((p) => !p.system || p.name === current)
    .filter((p) =>
      [p.name, p.displayName ?? ""].some((n) => n.toLowerCase().includes(filter.toLowerCase())),
    )
    .toSorted(
      (a, b) =>
        Number(b.adopted) - Number(a.adopted) ||
        projectTitle(a, a.name).localeCompare(projectTitle(b, b.name)),
    )
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger
        variant="ghost"
        className={cn(triggerClass, "size-7")}
        aria-label={t("shell.switchProject")}
        title={t("shell.switchProject")}
      >
        <CaretUpDownIcon className="size-3.5" aria-hidden="true" />
      </PopoverTrigger>
      <PopoverContent className="w-64">
        <PickerInput value={filter} onChange={setFilter} label={t("shell.findProject")} />
        {projects.isPending ? <LoadingProjects /> : null}
        {projects.isLoadingError ? (
          <p role="alert" className="flex items-center gap-2 px-2 pt-2 pb-1">
            <span className="flex-1 text-secondary">{t("shell.projectsUnread")}</span>
            <Button variant="outline" size="sm" onClick={() => void projects.refetch()}>
              {t("common.retry")}
            </Button>
          </p>
        ) : null}
        <ul className="flex max-h-72 flex-col overflow-y-auto py-1">
          {items.map((p) => (
            <li key={p.name}>
              <Link
                to="/projects/$project"
                params={{ project: p.name }}
                onClick={() => setOpen(false)}
                className={cn(optionClass, "h-8")}
              >
                <ProjectGlyph icon={p.icon} className="size-3.5" />
                <span className="truncate" translate="no">
                  {projectTitle(p, p.name)}
                </span>
                {p.adopted ? (
                  <ProjectDot project={p} />
                ) : (
                  <span className="type-meta text-muted-foreground">
                    {t("projects.namespaceOnly")}
                  </span>
                )}
                {p.name === current ? (
                  <CheckIcon className="ml-auto size-3.5" aria-hidden="true" />
                ) : null}
              </Link>
            </li>
          ))}
        </ul>
      </PopoverContent>
    </Popover>
  )
}

/** Rows as high as a project's, with a bar where its name goes. */
function LoadingProjects() {
  const t = useT()
  return (
    <output className="flex flex-col py-1" aria-live="polite">
      <span className="sr-only">{t("common.loading")}</span>
      {Array.from({ length: 4 }, (_, i) => (
        <span key={i} className="flex h-8 items-center px-2">
          <Skeleton className="h-3 w-28" />
        </span>
      ))}
    </output>
  )
}

function PickerInput({
  value,
  onChange,
  label,
}: {
  value: string
  onChange: (value: string) => void
  label: string
}) {
  return (
    <div className="flex items-center gap-2 border-b px-2 pb-1">
      <MagnifyingGlassIcon className="size-3.5 text-muted-foreground" aria-hidden="true" />
      <input
        value={value}
        onChange={(event) => onChange(event.target.value)}
        aria-label={label}
        className="h-8 w-full bg-transparent text-sm outline-none placeholder:text-muted-foreground"
      />
    </div>
  )
}
