import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import type { ComponentType, SVGProps } from "react"
import ArchiveIcon from "~icons/ph/archive"
import DatabaseIcon from "~icons/ph/database"
import GitBranchIcon from "~icons/ph/git-branch"
import PackageIcon from "~icons/ph/package"
import SquaresFourIcon from "~icons/ph/squares-four"
import StackIcon from "~icons/ph/stack"
import UploadSimpleIcon from "~icons/ph/upload-simple"

import { objectStorageQuery } from "@/api/queries"
import { addEntries, entryTestid, useAddChoices, type AddEntry } from "@/components/add/menu"
import { useOpenComponent } from "@/components/component-installs"
import { useT } from "@/i18n"
import { openAdd, type AddWhat } from "@/lib/adding"
import { cn } from "@/lib/utils"
import { ObjectStorageSection } from "@/routes/project/side"
import { ActionTile } from "@zeabur-oss/design-system/components/action-tile"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

const icons: Partial<Record<AddWhat, ComponentType<SVGProps<SVGSVGElement>>>> = {
  image: PackageIcon,
  git: GitBranchIcon,
  upload: UploadSimpleIcon,
  compose: StackIcon,
  template: SquaresFourIcon,
  objectStorage: ArchiveIcon,
}

/** An empty project: the same choices as "New", as tiles. */
export function NextStep({ project }: { project: string }) {
  const t = useT()
  const choices = useAddChoices(project)
  const onInstall = useOpenComponent()
  const stores = useQuery(objectStorageQuery(project)).data?.items.length ?? 0
  const entries = choices && !choices.none ? addEntries(choices, t).filter((e) => e.gate.open) : []
  const services = entries.filter((e) => e.group === "service")
  const data = entries.filter((e) => e.group !== "service")
  return (
    <PageColumn gap="md" className="mb-12">
      <Empty variant="outline">
        <EmptyHeader>
          <EmptyMedia>
            <Illustration kind="empty" seed="services" />
          </EmptyMedia>
          <EmptyTitle>{t("project.next.title")}</EmptyTitle>
          <EmptyDescription>
            {choices?.none ? t("add.viewer", project) : t("add.emptyBody")}
          </EmptyDescription>
        </EmptyHeader>
        <EmptyContent className="w-full max-w-2xl">
          <div className="flex w-full flex-col gap-6 text-left">
            {services.length ? (
              <TileGroup
                title={t("add.group.services")}
                entries={services}
                project={project}
                onInstall={onInstall}
              />
            ) : null}
            {data.length ? (
              <TileGroup
                title={t("add.group.data")}
                hint={t("add.group.dataHint")}
                entries={data}
                project={project}
                onInstall={onInstall}
              />
            ) : null}
            {choices?.yaml ? (
              <Link
                to="/projects/$project/create"
                params={{ project }}
                className={cn(buttonVariants({ variant: "outline", size: "sm" }), "self-start")}
              >
                {t("add.yaml")}
              </Link>
            ) : null}
          </div>
        </EmptyContent>
      </Empty>
      {stores ? <ObjectStorageSection project={project} /> : null}
    </PageColumn>
  )
}

function TileGroup({
  title,
  hint,
  entries,
  project,
  onInstall,
}: {
  title: string
  hint?: string
  entries: AddEntry[]
  project: string
  onInstall: (id: string) => void
}) {
  return (
    <section className="flex flex-col gap-3">
      <div className="flex flex-col gap-0.5">
        <h3 className="type-meta font-medium text-foreground">{title}</h3>
        {hint ? <p className="type-meta text-muted-foreground">{hint}</p> : null}
      </div>
      <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
        {entries.map((entry) => (
          <EntryTile
            key={entry.what}
            entry={entry}
            onClick={tileAction(entry, project, onInstall)}
          />
        ))}
      </div>
    </section>
  )
}

function tileAction(entry: AddEntry, project: string, onInstall: (id: string) => void) {
  const { install } = entry
  if (entry.why === undefined) return () => openAdd(project, entry.what)
  return install ? () => onInstall(install.id) : undefined
}

function EntryTile({ entry, onClick }: { entry: AddEntry; onClick?: () => void }) {
  const t = useT()
  const Icon = icons[entry.what] ?? DatabaseIcon
  const body = entry.why ?? t(`add.card.${entry.what}`)
  return (
    <ActionTile
      data-testid={`${entryTestid(entry.what)}-tile`}
      onClick={onClick}
      disabled={!onClick}
    >
      <Icon aria-hidden="true" />
      <span className="flex flex-col gap-1">
        <span className={cn(entry.why !== undefined && "text-muted-foreground")}>
          {entry.label}
        </span>
        {body ? <span className="type-meta font-normal text-muted-foreground">{body}</span> : null}
      </span>
    </ActionTile>
  )
}
