import { Link, useNavigate } from "@tanstack/react-router"
import { useMemo } from "react"

import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { refId, sameRef, type Ref } from "@/lib/objects"
import { objectLink, serviceLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { errorIn } from "@/model/object-edits"
import { groupsOf, keyOf, type ObjectRow, type Placement } from "@/model/object-map"
import type { Health, Route } from "@/model/service"
import type { ObjectEdits } from "@/routes/objects/edits"
import type { Root } from "@/routes/objects/roots"
import { absentTitle, objectWords } from "@/routes/objects/words"
import { Select } from "@zeabur-oss/design-system/components/select"

interface List {
  project: string
  root: Ref
  known?: Root
  placement: Placement
  routes?: Route[]
  current: string
  edits: ObjectEdits
}

interface Row {
  title: string
  name: string
  object?: string
  health?: Health
  child?: boolean
  missing?: string
  runs?: boolean
}

function generatedRow(
  t: Translate,
  generated: NonNullable<ObjectRow["generated"]>,
  known?: Root,
): Row {
  const runs = generated.kind === "Job"
  const pod = !runs && known?.pods[0]
  return {
    title: t(runs ? "tasks.runs" : "pod.pods"),
    name: String(generated.count),
    runs,
    object: pod ? `core/v1/pods/${pod}` : undefined,
    health: runs ? undefined : known?.health,
  }
}

function rowOf(t: Translate, row: ObjectRow, list: List, title: string): Row {
  const { placed, generated, ref, child, absent } = row
  const { placement, root, known, routes } = list
  if (generated) return generatedRow(t, generated, known)
  if (!placed)
    return {
      title: absentTitle(t, row.purpose, ref),
      name: ref.name,
      child,
      missing: t(absent === "missing" ? "objects.missing" : "objects.unknown"),
    }
  const words = objectWords(t, placement, placed, title, routes)
  return {
    title: words.title,
    name: words.hosts ?? ref.name,
    child,
    object: keyOf(placed),
    missing: placed.unread ? t("objects.unknown") : undefined,
    health: sameRef(ref, root) ? known?.health : undefined,
  }
}

function editState(edits: ObjectEdits, key?: string) {
  if (!key || !edits.edits[key]) return undefined
  return edits.refused?.key === key || errorIn(edits.problems[key]) ? "error" : "edited"
}

function RowText({ row, edits }: { row: Row; edits: ObjectEdits }) {
  const t = useT()
  const { object, title, name, missing, child, health } = row
  const state = editState(edits, object)
  const wrong = state === "error"
  return (
    <span className={cn("flex min-w-0 flex-1 items-center gap-2 text-sm", child && "pl-4")}>
      <span className="max-w-36 shrink-0 truncate objects:max-w-3/5" title={title}>
        {title}
      </span>
      <span
        className={cn(
          "truncate text-xs font-normal objects:ml-auto",
          wrong
            ? "shrink-0 text-fail-strong"
            : missing
              ? "shrink-0 text-warn-strong"
              : "text-secondary",
        )}
      >
        {wrong ? t("objects.hasError") : (missing ?? <span translate="no">{name}</span>)}
      </span>
      {state === "edited" ? (
        <span className="shrink-0 text-xs font-medium text-secondary">{t("objects.edited")}</span>
      ) : null}
      {health ? <StatusDot health={health} /> : null}
    </span>
  )
}

function Entry({ row, list }: { row: Row; list: List }) {
  const { current, edits, project, root } = list
  const active = row.object === current
  const content = <RowText row={row} edits={edits} />
  const style = "flex h-8 items-center rounded-md px-2.5"
  const link = row.object
    ? objectLink(project, row.object, root)
    : row.runs
      ? serviceLink(project, root)
      : undefined
  if (!link)
    return (
      <div title={row.name} className={style}>
        {content}
      </div>
    )
  return (
    <Link
      {...link}
      title={row.name}
      aria-current={active ? "page" : undefined}
      className={cn(style, active ? "bg-muted font-semibold" : "hover:bg-hover")}
    >
      {content}
    </Link>
  )
}

export function Beside(list: List) {
  const { project, root, known, current, edits, placement } = list
  const t = useT()
  const navigate = useNavigate()
  const groups = useMemo(() => groupsOf(placement, root), [placement, root])
  const title = known?.title ?? root.name
  const views = groups.map(({ section, rows }) => ({
    section,
    rows: rows.map((row) => ({
      id: row.generated?.kind ?? refId(row.ref),
      row: rowOf(t, row, list, title),
    })),
  }))
  const name = t("objects.list", title)
  return (
    <nav
      aria-label={name}
      className="min-h-0 min-w-0 shrink-0 border-b p-2 objects:w-62 objects:overflow-y-auto objects:border-r objects:border-b-0"
    >
      <Select
        className="w-full objects:hidden"
        aria-label={name}
        value={current}
        onValueChange={(object) => void navigate(objectLink(project, object, root))}
        items={views.flatMap(({ rows }) =>
          rows.flatMap(({ row }) =>
            row.object
              ? [
                  {
                    value: row.object,
                    label: (
                      <span className="flex max-w-64" title={row.name}>
                        <RowText row={row} edits={edits} />
                      </span>
                    ),
                  },
                ]
              : [],
          ),
        )}
      />
      <div className="hidden flex-col gap-3 objects:flex">
        {views.map(({ section, rows }) => (
          <section key={section}>
            <h2 className="px-2.5 py-1.5 text-xs text-secondary">
              {t(section === "data" ? "project.entry.data" : `objects.${section}`)}
            </h2>
            <ul>
              {rows.map(({ id, row }) => (
                <li key={id}>
                  <Entry row={row} list={list} />
                </li>
              ))}
            </ul>
          </section>
        ))}
      </div>
    </nav>
  )
}
