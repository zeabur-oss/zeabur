import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"
import SquaresFourIcon from "~icons/ph/squares-four"

import { objectStorageQuery } from "@/api/queries"
import { EntryTile, useChoose } from "@/components/add/entry-tile"
import { addEntries, useAddChoices, type AddEntry } from "@/components/add/menu"
import { useT } from "@/i18n"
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

/** An empty project: the ways to deploy as tiles; the app templates are on "Create service". */
export function NextStep({ project }: { project: string }) {
  const t = useT()
  const choices = useAddChoices(project)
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
              <TileGroup title={t("add.group.services")} entries={services} project={project}>
                <ActionTile
                  render={<Link to="/projects/$project/create" params={{ project }} />}
                  data-testid="add-template-tile"
                >
                  <SquaresFourIcon aria-hidden="true" />
                  <span className="flex flex-col gap-1">
                    <span>{t("add.template")}</span>
                    <span className="type-meta font-normal text-muted-foreground">
                      {t("add.card.template")}
                    </span>
                  </span>
                </ActionTile>
              </TileGroup>
            ) : null}
            {data.length ? (
              <TileGroup
                title={t("add.group.data")}
                hint={t("add.group.dataHint")}
                entries={data}
                project={project}
              />
            ) : null}
            {choices?.yaml ? (
              <Link
                to="/projects/$project/create/yaml"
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
  children,
}: {
  title: string
  hint?: string
  entries: AddEntry[]
  project: string
  children?: ReactNode
}) {
  const choose = useChoose(project)
  return (
    <section className="flex flex-col gap-3">
      <div className="flex flex-col gap-0.5">
        <h3 className="type-meta font-medium text-foreground">{title}</h3>
        {hint ? <p className="type-meta text-muted-foreground">{hint}</p> : null}
      </div>
      <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
        {entries.map((entry) => (
          <EntryTile key={entry.what} entry={entry} onClick={choose(entry)} />
        ))}
        {children}
      </div>
    </section>
  )
}
