import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import CubeIcon from "~icons/ph/cube"
import PlusIcon from "~icons/ph/plus"

import { isUnread, reading } from "@/api/client"
import { creatableQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { EmptyLine, EmptyPage, NothingFound } from "@/components/empty-page"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { RefusedSome, Unusable } from "@/components/refused"
import { useT } from "@/i18n"
import { refId, type Ref } from "@/lib/objects"
import { objectLink, objectsLink } from "@/lib/place"
import { resourceOf } from "@/lib/status"
import {
  keyOf,
  listedOf,
  mapOf,
  matches,
  membersOf,
  rootsOf,
  unplacedOf,
  type Placed,
  type Placement,
} from "@/model/object-map"
import { FilterBox } from "@/routes/project/filter-box"
import { ProjectHeader } from "@/routes/project/header"
import { refusedPlaces } from "@/routes/project/data"
import { rootUnread, type Roots } from "@/routes/objects/roots"
import { unplacedWords } from "@/routes/objects/words"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

const route = getRouteApi("/projects/$project/objects")

export function CreateObject({ project }: { project: string }) {
  const t = useT()
  const kinds = reading(useQuery(creatableQuery(project)))
  if (
    kinds.state === "loading" ||
    (kinds.state === "known" && kinds.data.items.every((k) => k.access.denied))
  )
    return null
  return (
    <Link
      to="/projects/$project/create/yaml"
      params={{ project }}
      className={buttonVariants({ size: "sm" })}
    >
      <PlusIcon aria-hidden="true" data-icon="inline-start" />
      {t("create.button")}
    </Link>
  )
}

/** The services of a project with the kinds each is made of, then what belongs to none. */
export function ServicesPage({
  project,
  roots,
  placement,
}: {
  project: string
  roots: Roots
  placement: UseQueryResult<Placement>
}) {
  const t = useT()
  const search = route.useSearch()
  const navigate = route.useNavigate()
  const [query, setQuery] = useState(search.q ?? "")
  const needle = query.trim().toLowerCase()
  const find = (value: string) => {
    setQuery(value)
    void navigate({
      search: (previous) => ({ ...previous, q: value || undefined }),
      replace: true,
    })
  }
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <ProjectHeader
        entry="objects"
        description={t("objects.pick")}
        actions={<CreateObject project={project} />}
      />
      <PageColumn gap="md" className="mb-16">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <FilterBox
            value={query}
            onChange={find}
            label={t("objects.search")}
            slash
            className="sm:w-80"
          />
          <Link
            to="/projects/$project/objects"
            params={{ project }}
            search={{ view: "kinds" }}
            className="text-xs font-medium text-secondary hover:text-main"
          >
            {t("objects.byKind")}
          </Link>
        </div>
        {placement.isPending ? (
          <LoadingRows label={t("common.loading")} rows={8} />
        ) : isUnread(placement) ? (
          <Problem error={placement.error} />
        ) : (
          <>
            <RefusedSome errors={placement.data.errors} />
            {needle ? (
              <Found
                project={project}
                placement={placement.data}
                roots={roots}
                query={query.trim()}
                onClear={() => find("")}
              />
            ) : (
              <Services project={project} placement={placement.data} roots={roots} />
            )}
          </>
        )}
      </PageColumn>
    </div>
  )
}

const byTitle = (a: { title: string }, b: { title: string }) => a.title.localeCompare(b.title)

function Services({
  project,
  placement,
  roots,
}: {
  project: string
  placement: Placement
  roots: Roots
}) {
  const t = useT()
  const services = rootsOf(placement)
    .map(({ object }) => {
      const known = roots.get(refId(object))
      const boxes = listedOf(mapOf(placement, object))
      const generated = boxes.flatMap((b) => (b.type === "generated" ? [b] : []))
      const members = membersOf(placement, object)
      return {
        object,
        title: known?.title ?? object.name,
        icon: known?.icon,
        kinds: [
          ...new Set(
            boxes.flatMap((b) =>
              b.type === "object" ? [b.placed.object.kind] : b.type === "absent" ? [] : [b.kind],
            ),
          ),
        ],
        count: members.length + generated.reduce((sum, g) => sum + g.count, 0),
      }
    })
    .toSorted(byTitle)
  const unplaced = unplacedOf(placement)
  const unread = placement.errors.filter((error) => {
    if (error.code === 404) return false
    const resource = resourceOf(error)
    if (!resource || refusedPlaces.services.some((r) => r !== "pods" && r === resource)) return true
    return [...roots.values()].some((root) => rootUnread(error, root.ref, root))
  })
  if (!services.length && !unplaced.length && !unread.length)
    return <EmptyPage icon={CubeIcon} title={t("objects.noObjects")} />
  return (
    <>
      <Unusable errors={unread} />
      {services.length === 0 && unread.length > 0 ? null : (
        <Rows id="objects-services" title={t("objects.services")}>
          {services.length === 0 ? <EmptyLine>{t("objects.noObjects")}</EmptyLine> : null}
          {services.map(({ object, title, icon, kinds, count }) => (
            <Row
              key={refId(object)}
              link={objectsLink(project, object)}
              lead={
                icon ?? <CubeIcon aria-hidden="true" className="size-4 text-muted-foreground" />
              }
              title={title}
              sub={<span translate="no">{t("common.list", kinds)}</span>}
              end={t("objects.count", count)}
            />
          ))}
        </Rows>
      )}
      {unplaced.length === 0 ? null : (
        <Rows id="objects-unplaced" title={t("objects.unplaced")}>
          {unplaced.map((placed) => (
            <ObjectRow
              key={refId(placed.object)}
              project={project}
              placed={placed}
              sub={t("objects.unplacedRow", placed.object.kind, unplacedWords(t, placed.unplaced))}
            />
          ))}
        </Rows>
      )}
    </>
  )
}

/** The objects whose name or kind holds the query, each with what it belongs to. */
function Found({
  project,
  placement,
  roots,
  query,
  onClear,
}: {
  project: string
  placement: Placement
  roots: Roots
  query: string
  onClear: () => void
}) {
  const t = useT()
  const found = placement.objects.filter((placed) => matches(placed, query.toLowerCase()))
  if (found.length === 0)
    return <NothingFound title={t("objects.noMatch", query)} onClear={onClear} />
  return (
    <Rows id="objects-found" title={t("objects.found")}>
      {found.map((placed) => {
        const root = placed.roots.find(({ kind }) => kind !== "volume")?.object
        const title = root && (roots.get(refId(root))?.title ?? root.name)
        return (
          <ObjectRow
            key={refId(placed.object)}
            project={project}
            placed={placed}
            root={root}
            sub={title ? t("objects.foundOf", placed.object.kind, title) : placed.object.kind}
          />
        )
      })}
    </Rows>
  )
}

function ObjectRow({
  project,
  placed,
  root,
  sub,
}: {
  project: string
  placed: Placed
  root?: Ref
  sub: string
}) {
  const key = keyOf(placed)
  return (
    <Row
      link={key ? objectLink(project, key, root) : undefined}
      title={<span translate="no">{placed.object.name}</span>}
      sub={sub}
      end={placed.createdAt ? <Ago iso={placed.createdAt} /> : null}
    />
  )
}

function Rows({ id, title, children }: { id: string; title: string; children: ReactNode }) {
  return (
    <section aria-labelledby={id} className="flex flex-col gap-2">
      <h2 id={id} className="text-sm font-medium text-main">
        {title}
      </h2>
      <div className="flex flex-col divide-y divide-v2-border overflow-hidden rounded-lg border border-v2-border bg-card">
        {children}
      </div>
    </section>
  )
}

function Row({
  link,
  lead,
  title,
  sub,
  end,
}: {
  link?: ReturnType<typeof objectsLink> | ReturnType<typeof objectLink>
  lead?: ReactNode
  title: ReactNode
  sub: ReactNode
  end: ReactNode
}) {
  const inside = (
    <>
      {lead}
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="truncate text-sm font-medium text-main">{title}</span>
        <span className="text-xs wrap-anywhere text-secondary">{sub}</span>
      </span>
      <span className="shrink-0 text-xs text-secondary tabular-nums">{end}</span>
    </>
  )
  const row = "flex min-h-14 items-center gap-3 px-4 py-2.5"
  return link ? (
    <Link {...link} className={`${row} focus-inset hover:bg-v2-surface-hover`}>
      {inside}
    </Link>
  ) : (
    <div className={row}>{inside}</div>
  )
}
