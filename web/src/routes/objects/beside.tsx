// The other objects beside the one that is open: a list, or a select where there is no room.
import { Link, useNavigate } from "@tanstack/react-router"

import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { objectLink } from "@/lib/place"
import type { Ref } from "@/lib/objects"
import { cn } from "@/lib/utils"
import { errorIn } from "@/model/object-edits"
import type { BoxView } from "@/routes/objects/box-words"
import type { ObjectEdits } from "@/routes/objects/edits"
import { label } from "@/routes/objects/words"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Select } from "@zeabur-oss/design-system/components/select"

/** Whether the object has an error, or was changed. */
export function EditBadge({ edits, object }: { edits: ObjectEdits; object?: string }) {
  const t = useT()
  if (!object || !edits.edits[object]) return null
  const wrong = edits.refused?.key === object || errorIn(edits.problems[object])
  return (
    <Badge variant={wrong ? "fail" : "secondary"}>
      {t(wrong ? "objects.hasError" : "objects.edited")}
    </Badge>
  )
}

const under = ({ kind, name }: BoxView) => (name ? label({ kind, name }) : kind)

export function Beside({
  project,
  root,
  name,
  views,
  current,
  edits,
}: {
  project: string
  root: Ref
  /** The name of what the objects belong to. */
  name: string
  views: BoxView[]
  current: string
  edits: ObjectEdits
}) {
  const t = useT()
  const navigate = useNavigate()
  const openable = views.filter((view) => view.object)
  return (
    <nav aria-label={t("objects.list", name)} className="min-w-0">
      <Select
        className="w-full @3xl:hidden"
        aria-label={t("objects.list", name)}
        value={current}
        onValueChange={(object) => void navigate(objectLink(project, object, root))}
        items={openable.map((view) => ({
          value: view.object ?? "",
          // The menu is as wide as its longest name, which must fit a phone.
          label: (
            <span className="block max-w-72 truncate sm:max-w-none">
              {view.title} {under(view)}
            </span>
          ),
        }))}
      />
      <ul className="hidden flex-col gap-0.5 @3xl:flex">
        {openable.map((view) => (
          <li key={view.id}>
            <Link
              {...objectLink(project, view.object ?? "", root)}
              aria-current={view.object === current ? "page" : undefined}
              className={cn(
                "flex items-center gap-2 rounded-md px-2.5 py-2",
                view.object === current ? "bg-muted" : "hover:bg-v2-surface-hover",
              )}
            >
              <span className="flex min-w-0 flex-1 flex-col">
                <span className="truncate text-sm font-medium text-main">{view.title}</span>
                <span className="truncate font-mono text-xs text-secondary" translate="no">
                  {under(view)}
                </span>
              </span>
              <EditBadge edits={edits} object={view.object} />
              {view.health ? <StatusDot health={view.health} /> : null}
            </Link>
          </li>
        ))}
      </ul>
    </nav>
  )
}
