import { FilterField } from "@/components/filter-field"
import { useQuery } from "@tanstack/react-query"
import { useVirtualizer } from "@tanstack/react-virtual"
import { getRouteApi } from "@tanstack/react-router"
import { useRef, useState, type ReactNode } from "react"
import ArrowClockwiseIcon from "~icons/ph/arrow-clockwise"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretRightIcon from "~icons/ph/caret-right"
import CubeIcon from "~icons/ph/cube"
import PushPinIcon from "~icons/ph/push-pin"
import PushPinFillIcon from "~icons/ph/push-pin-fill"

import { isUnread, unreadWhy, type Schemas } from "@/api/client"
import { objectsQuery } from "@/api/queries/objects"
import { refreshObjects } from "@/api/query-client"
import { Ago } from "@/components/bits"
import { EmptyPage, NothingFound } from "@/components/empty-page"
import { UpdatedAt } from "@/components/freshness"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { permission, Refused, RefusedSome } from "@/components/refused"
import { Button } from "@zeabur-oss/design-system/components/button"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { pinnedKinds, togglePinnedKind } from "@/lib/stores"
import { cn } from "@/lib/utils"
import { kindKey, visibleKinds, objectRows, type ObjectRow as Row } from "@/model/object-kinds"
import { Back } from "@/routes/objects/back"
import { CreateObject } from "@/routes/objects/services"
import { OtherResources } from "@/routes/objects/other-resources"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { resourceOf } from "@/lib/status"

const route = getRouteApi("/projects/$project/objects")

type Kind = Schemas.ObjectKind

const HEAD = 40
const ITEM = 34
/** Estimates: a refusal row grows when its details open, and the list measures it. */
const sizes: Record<Row["type"], number> = { kind: HEAD, object: ITEM, refused: 46 }

/** Every kind the cluster serves with what it holds: the usual ones first, then the pinned ones
 * and the rest as their answers come. */
function useKinds(project: string, pins: readonly string[]) {
  const base = useQuery(objectsQuery(project))
  const curated = new Set(base.data?.items.filter((k) => k.curated).map(kindKey))
  const served = new Set(base.data?.items.map(kindKey))
  const pinned = pins.filter((k) => served.has(k) && !curated.has(k))
  const pinnedRead = useQuery({
    ...objectsQuery(project, { kinds: pinned }),
    enabled: base.isSuccess && pinned.length > 0,
  })
  const scanned = useQuery({ ...objectsQuery(project, { all: true }), enabled: base.isSuccess })
  const { kinds, unreadable } = merged([base.data, pinnedRead.data, scanned.data])
  const loading = new Set(
    [
      ...(pinnedRead.isFetching ? pinned : []),
      ...(scanned.isFetching ? [...kinds.keys()] : []),
    ].filter((k) => !kinds.get(k)?.listed),
  )
  const unread = [pinnedRead, scanned].map(unreadWhy).find(Boolean)
  return { base, scanning: scanned.isFetching, kinds, unreadable, unread, loading }
}

/** A kind that an answer listed over one it only named. */
function merged(answers: readonly (Schemas.ObjectList | undefined)[]) {
  const kinds = new Map<string, Kind>()
  const unreadable = new Map<string, Schemas.Status>()
  for (const answer of answers.filter((a) => a !== undefined)) {
    for (const kind of answer.items)
      if (kind.listed || !kinds.has(kindKey(kind))) kinds.set(kindKey(kind), kind)
    for (const refused of answer.errors) unreadable.set(resourceOf(refused), refused)
  }
  return { kinds, unreadable }
}

export function KindsPage() {
  const t = useT()
  const { project } = route.useParams()
  const search = route.useSearch()
  const navigate = route.useNavigate()
  const pins = pinnedKinds.useValue()
  const [query, setQuery] = useState(search.q ?? "")
  const { base, scanning, kinds, unreadable, unread, loading } = useKinds(project, pins)
  const updated = base.dataUpdatedAt ? new Date(base.dataUpdatedAt).toISOString() : undefined
  const set = (patch: { q?: string; object?: string; generated?: boolean; empty?: boolean }) =>
    void navigate({ search: (previous) => ({ ...previous, ...patch }), replace: !patch.object })

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageColumn gap="sm" className="mt-4 mb-4 md:mt-6">
        <Back link={{ to: "/projects/$project/objects", params: { project } }}>
          {t("objects.back")}
        </Back>
        <PageHeader title={t("objects.all")} actions={<CreateObject project={project} />} />
      </PageColumn>
      <PageColumn gap="sm" className="mb-8 min-h-0 flex-1">
        {base.isPending ? (
          <LoadingRows label={t("common.loading")} rows={8} />
        ) : isUnread(base) ? (
          <Problem error={base.error} />
        ) : (
          <>
            <OtherResources
              project={project}
              kinds={[...kinds.values()]}
              onOpen={(key) => set({ object: key })}
            />
            <ObjectList
              kinds={[...kinds.values()]}
              unreadable={[...unreadable.values()]}
              unread={unread}
              loading={loading}
              pins={pins}
              refresh={{
                scanning,
                updated,
                refreshing: base.isFetching,
                onRefresh: () => void refreshObjects(project),
              }}
              filters={{
                query,
                onQuery: (value) => {
                  setQuery(value)
                  set({ q: value || undefined })
                },
                generated: search.generated ?? false,
                onGenerated: (value) => set({ generated: value || undefined }),
                empty: search.empty ?? false,
                onEmpty: (value) => set({ empty: value || undefined }),
              }}
              onOpen={(key) => set({ object: key })}
            />
          </>
        )}
      </PageColumn>
    </div>
  )
}

function UnreadScan({ error }: { error: Error | null | undefined }) {
  return error ? <Problem error={error} /> : null
}

/** Why the list is empty: no name matches, or a read that worked found nothing. */
function NoRows({
  unread,
  query,
  onClear,
}: {
  unread: Error | null | undefined
  query: string
  onClear: () => void
}) {
  const t = useT()
  if (unread) return null
  const name = query.trim()
  return name ? (
    <NothingFound title={t("objects.noMatch", name)} onClear={onClear} />
  ) : (
    <EmptyPage icon={CubeIcon} title={t("objects.none")} />
  )
}

interface ObjectFilters {
  query: string
  onQuery: (value: string) => void
  generated: boolean
  onGenerated: (value: boolean) => void
  empty: boolean
  onEmpty: (value: boolean) => void
}

interface RefreshProps {
  scanning: boolean
  updated?: string
  refreshing: boolean
  onRefresh: () => void
}

function ObjectList({
  kinds,
  unreadable,
  unread,
  loading,
  pins,
  filters,
  refresh,
  onOpen,
}: {
  kinds: Kind[]
  unreadable: Schemas.Status[]
  /** Why the read of the other kinds failed. */
  unread: Error | null | undefined
  loading: Set<string>
  pins: string[]
  filters: ObjectFilters
  refresh: RefreshProps
  onOpen: (key: string) => void
}) {
  const t = useT()
  const scroller = useRef<HTMLDivElement>(null)
  const { query, onQuery } = filters
  const needle = query.trim().toLowerCase()
  const refusedBy = new Map(unreadable.map((u) => [resourceOf(u), u]))
  const shown = visibleKinds(kinds, pins, refusedBy, filters)
  const rows = objectRows(shown, needle, (name) => kindName(t, name), loading, refusedBy)
  const placed = new Set(rows.flatMap((r) => (r.type === "refused" ? [resourceOf(r.refused)] : [])))

  // oxlint-disable-next-line react/incompatible-library -- the virtualizer returns new functions each render
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scroller.current,
    estimateSize: (index) => sizes[rows[index]?.type ?? "object"],
    overscan: 12,
  })

  return (
    <>
      <ObjectToolbar kinds={kinds} filters={filters} refresh={refresh} />
      <UnreadScan error={unread} />
      <RefusedSome errors={unreadable.filter((u) => !placed.has(resourceOf(u)))} />
      {rows.length === 0 ? (
        <NoRows unread={unread} query={query} onClear={() => onQuery("")} />
      ) : (
        <div
          ref={scroller}
          className="min-h-96 flex-1 overflow-y-auto rounded-xl border border-v2-border bg-card"
          role="list"
          aria-label={t("project.entry.objects")}
        >
          <div
            className="relative w-full h-(--total)"
            style={{ "--total": `${virtualizer.getTotalSize()}px` }}
          >
            {virtualizer.getVirtualItems().map((item) => {
              const row = rows[item.index]
              if (!row) return null
              return (
                <div
                  key={item.key}
                  ref={virtualizer.measureElement}
                  data-index={item.index}
                  role="listitem"
                  className="absolute inset-x-0 top-0 translate-y-(--y)"
                  style={{ "--y": `${item.start}px` }}
                >
                  <ObjectListRow row={row} pins={pins} onOpen={onOpen} />
                </div>
              )
            })}
          </div>
        </div>
      )}
    </>
  )
}

function ObjectListRow({
  row,
  pins,
  onOpen,
}: {
  row: Row
  pins: string[]
  onOpen: (key: string) => void
}) {
  const t = useT()
  if (row.type === "kind") return <KindRow row={row} pinned={pins.includes(row.key)} />
  if (row.type === "refused")
    return (
      <div className="border-b px-4 py-2">
        <Refused
          refusal="unreadable"
          what={t("refused.listThese")}
          missing={[permission("list", row.kind.resource, row.kind.group)]}
          line
        >
          <p className="font-mono text-xs text-muted-foreground">{row.refused.message}</p>
        </Refused>
      </div>
    )
  return (
    <button
      type="button"
      onClick={() => onOpen(row.object.id.replace(/^projects\/[^/]+\/objects\//, ""))}
      className="flex h-8.5 w-full items-center gap-2 px-4 text-left text-sm focus-inset hover:bg-hover"
    >
      <CaretRightIcon className="size-3 shrink-0 text-muted-foreground" aria-hidden="true" />
      <span className="min-w-0 flex-1 truncate font-mono text-xs" translate="no">
        {row.object.name}
      </span>
      {row.object.ownerKind ? (
        <span className="hidden type-meta text-muted-foreground sm:inline">
          {t("objects.owner", kindName(t, row.object.ownerKind))}
        </span>
      ) : null}
      <Ago iso={row.object.createdAt} className="type-meta text-muted-foreground" />
    </button>
  )
}

function ObjectToolbar({
  kinds,
  filters,
  refresh,
}: {
  kinds: Kind[]
  filters: ObjectFilters
  refresh: RefreshProps
}) {
  const t = useT()
  const { query, onQuery, generated, onGenerated, empty, onEmpty } = filters
  const { scanning, updated, refreshing, onRefresh } = refresh
  const total = kinds.reduce((n, k) => n + k.items.length, 0)
  const folded = kinds.filter((k) => k.generated)
  const emptyKinds = kinds.filter((k) => k.listed && k.items.length === 0)
  return (
    <div className="flex flex-wrap items-center gap-2">
      <FilterField
        wide
        value={query}
        onChange={onQuery}
        label={t("objects.filter")}
        className="sm:w-64"
      />
      <Toggle pressed={generated} onChange={onGenerated} hidden={folded.length === 0}>
        {t("objects.generated")}
        <span className="text-muted-foreground tabular-nums">{folded.length}</span>
      </Toggle>
      <Toggle pressed={empty} onChange={onEmpty} hidden={emptyKinds.length === 0}>
        {t("objects.empty")}
        <span className="text-muted-foreground tabular-nums">{emptyKinds.length}</span>
      </Toggle>
      {scanning ? (
        <span className="type-meta text-muted-foreground">{t("objects.scanning")}</span>
      ) : null}
      <span className="ml-auto flex items-center gap-2 type-meta text-muted-foreground tabular-nums">
        {t("objects.count", total)}
        {updated ? (
          <span className="ml-1">
            <UpdatedAt at={Date.parse(updated)} />
          </span>
        ) : null}
        <Button
          variant="ghost"
          size="icon-sm"
          onClick={onRefresh}
          disabled={refreshing}
          aria-busy={refreshing}
          aria-label={t("objects.refresh")}
          title={t("objects.refresh")}
        >
          <ArrowClockwiseIcon
            aria-hidden="true"
            className={cn(refreshing && "motion-safe:animate-spin motion-reduce:animate-pulse")}
          />
        </Button>
      </span>
    </div>
  )
}

function Toggle({
  pressed,
  onChange,
  hidden,
  children,
}: {
  pressed: boolean
  onChange: (value: boolean) => void
  hidden: boolean
  children: ReactNode
}) {
  if (hidden) return null
  return (
    <button
      type="button"
      aria-pressed={pressed}
      onClick={() => onChange(!pressed)}
      className={cn(
        "inline-flex h-8 items-center gap-1.5 rounded-lg border px-2.5 text-xs",
        pressed ? "bg-muted font-medium" : "text-muted-foreground hover:text-foreground",
      )}
    >
      {children}
    </button>
  )
}

function KindRow({ row, pinned }: { row: Extract<Row, { type: "kind" }>; pinned: boolean }) {
  const t = useT()
  const { kind } = row
  const plain = kindName(t, kind.kind)
  const denied = kind.access.denied === true
  const label = (
    <>
      {kind.listed ? (
        <CaretDownIcon className="size-3 shrink-0 text-muted-foreground" aria-hidden="true" />
      ) : (
        <CaretRightIcon className="size-3 shrink-0 text-muted-foreground" aria-hidden="true" />
      )}
      <span className="text-sm font-medium" translate={plain === kind.kind ? "no" : undefined}>
        {plain}
      </span>
      {plain === kind.kind ? null : (
        <span className="truncate type-meta text-muted-foreground" translate="no">
          {kind.kind}
        </span>
      )}
    </>
  )
  return (
    <div className="flex h-10 items-center gap-2 border-b bg-muted/30 px-4">
      <span
        className="flex min-w-0 flex-1 items-center gap-2"
        title={kind.group ? `${kind.group}/${kind.version}` : kind.version}
      >
        {label}
      </span>
      <span className="type-meta text-muted-foreground tabular-nums">
        {row.refused
          ? null
          : denied
            ? t("objects.denied")
            : row.loading
              ? t("common.loading")
              : row.count}
      </span>
      <PinKind pinned={pinned} plain={plain} kindKey={row.key} />
    </div>
  )
}

function PinKind({ pinned, plain, kindKey }: { pinned: boolean; plain: string; kindKey: string }) {
  const t = useT()
  const label = pinned ? t("objects.unpin", plain) : t("objects.pin", plain)
  return (
    <button
      type="button"
      aria-pressed={pinned}
      aria-label={label}
      title={label}
      onClick={() => togglePinnedKind(kindKey)}
      className={cn(
        "-mr-1 rounded p-1 hover:bg-muted",
        pinned ? "text-foreground" : "text-muted-foreground/60",
      )}
    >
      {pinned ? (
        <PushPinFillIcon className="size-3.5" aria-hidden="true" />
      ) : (
        <PushPinIcon className="size-3.5" aria-hidden="true" />
      )}
    </button>
  )
}
