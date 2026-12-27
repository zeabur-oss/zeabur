// Every way to deploy a service, with one search over them. Choosing one opens its form.
import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link, type LinkProps } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { shownData, unreadWhy } from "@/api/client"
import { deployedTemplatesQuery, templatesQuery } from "@/api/queries"
import { EntryTile, useChoose } from "@/components/add/entry-tile"
import { addEntries, entryTestid, useAddChoices, type AddEntry } from "@/components/add/menu"
import { Viewer } from "@/components/add/viewer"
import { CatalogCopy } from "@/components/component-notices"
import { GateNote } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { ProjectDeleting, useDeletion } from "@/components/project-deleting"
import { useI18n, useT } from "@/i18n"
import { memoryOf, millicoresOf } from "@/lib/amount"
import { useQuantityFormat } from "@/lib/quantity"
import {
  filterTemplates,
  listed,
  missing,
  taglineWords,
  type AppTemplate,
} from "@/model/app-templates"
import { pasted, type Pasted } from "@/model/pasted"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Input } from "@zeabur-oss/design-system/components/input"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"

const route = getRouteApi("/projects/$project/create")

export function CreateServicePage() {
  const { project } = route.useParams()
  const t = useT()
  const choices = useAddChoices(project)
  const deleting = useDeletion(project)
  if (deleting) return <ProjectDeleting key={project} project={project} />
  return (
    <PageColumn width="content" gap="lg" className="my-6 md:my-8">
      <PageHeader title={t("project.entry.create")} />
      {!choices ? (
        <LoadingRows label={t("common.loading")} rows={4} />
      ) : choices.none ? (
        <Viewer project={project} />
      ) : (
        <>
          <Ways
            project={project}
            entries={addEntries(choices, t)}
            unread={choices.unread}
            mayDeploy={choices.image}
          />
          {choices.yaml ? <FromYaml project={project} /> : null}
        </>
      )}
    </PageColumn>
  )
}

/** The search, and what it finds. Its text stays out of the URL: a pasted address can hold a
 * token. */
function Ways({
  project,
  entries,
  unread,
  mayDeploy,
}: {
  project: string
  entries: AddEntry[]
  unread?: Error
  mayDeploy: boolean
}) {
  const t = useT()
  const choose = useChoose(project)
  const [query, setQuery] = useState("")
  const address = pasted(query)
  const target = address && entries.find((entry) => entry.what === address.what)
  return (
    <>
      <form
        role="search"
        onSubmit={(event) => {
          event.preventDefault()
          if (target) choose(target, address.start)?.()
        }}
      >
        <Input
          type="search"
          value={query}
          aria-label={t("createService.search")}
          placeholder={t("createService.search")}
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          enterKeyHint={target ? "go" : "search"}
          autoFocus
          onChange={(event) => setQuery(event.target.value)}
        />
      </form>
      {target ? (
        <PastedTile project={project} entry={target} pasted={address} />
      ) : (
        <Found
          project={project}
          entries={entries}
          unread={unread}
          mayDeploy={mayDeploy}
          query={query.trim()}
        />
      )}
    </>
  )
}

function PastedTile({
  project,
  entry,
  pasted: { start },
}: {
  project: string
  entry: AddEntry
  pasted: Pasted
}) {
  const choose = useChoose(project)
  return (
    <div className="flex flex-col gap-3">
      <ClosedNote entries={[entry]} />
      <EntryTile entry={entry} detail={start} onClick={choose(entry, start)} />
    </div>
  )
}

/** Every way to deploy, or those that hold the words of `query`. */
function Found({
  project,
  entries,
  unread,
  mayDeploy,
  query,
}: {
  project: string
  entries: AddEntry[]
  /** Why databases or object storage may be missing among the entries. */
  unread?: Error
  mayDeploy: boolean
  query: string
}) {
  const t = useT()
  const choose = useChoose(project)
  const templates = useFoundTemplates(query)
  const words = query.toLowerCase()
  const found = entries.filter((entry) =>
    [entry.what, entry.label, t(`add.card.${entry.what}`)].some((text) =>
      text.toLowerCase().includes(words),
    ),
  )
  const services = found.filter((entry) => entry.group === "service")
  const data = found.filter((entry) => entry.group !== "service")
  const nothing =
    found.length === 0 &&
    !unread &&
    !templates.error &&
    templates.items.length === 0 &&
    !templates.waiting
  return (
    <>
      {services.length > 0 ? (
        <Group id="create-code" title={t("createService.code")}>
          <ClosedNote entries={services} />
          <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
            {services.map((entry) => (
              <EntryTile key={entry.what} entry={entry} onClick={choose(entry)} />
            ))}
          </div>
        </Group>
      ) : null}
      <DataGroup project={project} entries={data} unread={unread} />
      <TemplateGroup project={project} templates={templates} query={query} mayDeploy={mayDeploy} />
      <p role="status" className="type-body text-secondary empty:hidden">
        {nothing ? t("createService.nothing", query) : null}
      </p>
    </>
  )
}

function TemplateGroup({
  project,
  templates,
  query,
  mayDeploy,
}: {
  project: string
  templates: ReturnType<typeof useFoundTemplates>
  query: string
  mayDeploy: boolean
}) {
  const t = useT()
  if (!templates.items.length && !templates.error && (query || templates.waiting)) return null
  return (
    <Group
      id="create-apps"
      title={t("createService.apps")}
      count={templates.error ? undefined : templates.items.length}
    >
      <CatalogCopy />
      {templates.error ? <Problem error={templates.error} /> : null}
      <Apps project={project} items={templates.items} open={mayDeploy} />
    </Group>
  )
}

/** The databases and object storage, with why some may be missing. */
function DataGroup({
  project,
  entries,
  unread,
}: {
  project: string
  entries: AddEntry[]
  unread?: Error
}) {
  const t = useT()
  const choose = useChoose(project)
  if (entries.length === 0 && !unread) return null
  return (
    <Group id="create-data" title={t("add.group.data")}>
      <ClosedNote entries={entries} />
      {unread ? <Problem error={unread} /> : null}
      <Cards>
        {entries.map((entry) => (
          <ChoiceCard
            key={entry.what}
            testid={`${entryTestid(entry.what)}-tile`}
            title={entry.label}
            onClick={choose(entry)}
          >
            <span className="type-meta text-secondary">{t(`add.card.${entry.what}`)}</span>
            {entry.why ? <Lacks>{entry.why}</Lacks> : null}
          </ChoiceCard>
        ))}
      </Cards>
    </Group>
  )
}

/** The templates `query` finds; the word for "template" finds them all. */
function useFoundTemplates(query: string) {
  const t = useT()
  const { locale } = useI18n()
  const read = useQuery(templatesQuery)
  const items = listed(shownData(read)?.items ?? [])
  const found = filterTemplates(items, query, locale)
  const all = t("add.template").toLowerCase().includes(query.toLowerCase())
  return {
    items: found.length === 0 && all ? items : found,
    waiting: read.isPending,
    error: unreadWhy(read),
  }
}

function Apps({ project, items, open }: { project: string; items: AppTemplate[]; open: boolean }) {
  const t = useT()
  const { locale } = useI18n()
  const q = useQuantityFormat()
  const deployed = useQuery(deployedTemplatesQuery(project)).data?.items ?? []
  const here = new Set(deployed.map((d) => d.template))
  return (
    <Cards>
      {items.map((template) => {
        const absent = missing(template)
        return (
          <ChoiceCard
            key={template.id}
            testid={`template-${template.id}`}
            title={template.name}
            to={
              open
                ? {
                    to: "/projects/$project/create/template/$template",
                    params: { project, template: template.id },
                  }
                : undefined
            }
          >
            <span className="type-meta text-secondary">{taglineWords(template, locale)}</span>
            <span className="type-meta text-tertiary">
              {t(
                "add.templateNeeds",
                q.cpu(millicoresOf(template.requests) ?? 0),
                q.memory(memoryOf(template.requests) ?? 0),
              )}
            </span>
            {here.has(template.id) ? (
              <span className="type-meta text-main">{t("add.templateDeployed")}</span>
            ) : null}
            {absent.length > 0 ? (
              <Lacks>
                {t(
                  "add.installFirst",
                  t(
                    "common.list",
                    absent.map((r) => r.name),
                  ),
                )}
              </Lacks>
            ) : null}
          </ChoiceCard>
        )
      })}
    </Cards>
  )
}

function Group({
  id,
  title,
  count,
  children,
}: {
  id: string
  title: string
  count?: number
  children: ReactNode
}) {
  return (
    <section aria-labelledby={id} className="flex flex-col gap-3">
      <SectionHeader id={id} title={title} count={count} />
      {children}
    </section>
  )
}

const Cards = ({ children }: { children: ReactNode }) => (
  <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">{children}</div>
)

/** What the cluster lacks for a choice. */
const Lacks = ({ children }: { children: ReactNode }) => (
  <span className="type-meta text-warn-strong">{children}</span>
)

/** Why the person's role closes these entries, said once above them. */
function ClosedNote({ entries }: { entries: AddEntry[] }) {
  const closed = entries.find((entry) => !entry.gate.open)
  return closed ? <GateNote gate={closed.gate} /> : null
}

const choiceCard =
  "flex min-w-0 items-center gap-3 rounded-lg border border-main bg-card px-4 py-3 text-left transition-colors hover:bg-v2-surface-hover disabled:cursor-not-allowed disabled:opacity-50"

/** Opens a page (`to`) or a form (`onClick`); closed without either. */
function ChoiceCard({
  testid,
  title,
  to,
  onClick,
  children,
}: {
  testid: string
  title: string
  to?: LinkProps
  onClick?: () => void
  children: ReactNode
}) {
  const content = (
    <>
      <span className="flex min-w-0 flex-1 flex-col gap-0.5 self-start">
        <span className="text-sm font-medium text-main">{title}</span>
        {children}
      </span>
      <CaretRightIcon aria-hidden="true" className="size-4 shrink-0 text-tertiary" />
    </>
  )
  return to ? (
    <Link {...to} data-testid={testid} className={choiceCard}>
      {content}
    </Link>
  ) : (
    <button
      type="button"
      data-testid={testid}
      disabled={!onClick}
      onClick={onClick}
      className={choiceCard}
    >
      {content}
    </button>
  )
}

function FromYaml({ project }: { project: string }) {
  const t = useT()
  return (
    <Card variant="list">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-3 px-4 py-3">
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <h2 className="text-sm font-medium text-main">{t("createService.yaml")}</h2>
          <p className="type-meta text-secondary">{t("createService.yamlHint")}</p>
        </div>
        <Link
          to="/projects/$project/create/yaml"
          params={{ project }}
          className={buttonVariants({ variant: "outline", size: "sm" })}
        >
          {t("createService.yamlOpen")}
        </Link>
      </div>
    </Card>
  )
}
