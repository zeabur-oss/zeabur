// A project's Kubernetes objects by the service they belong to: the services, then the map of one,
// then the YAML of an object. The list by kind stays for a person who looks for a kind.
import { useQuery } from "@tanstack/react-query"
import { getRouteApi, useBlocker } from "@tanstack/react-router"

import { placementQuery } from "@/api/queries"
import { LeaveDialog } from "@/components/leave-dialog"
import { useT } from "@/i18n"
import { parseObjectKey, parseRefKey, type Ref } from "@/lib/objects"
import { keyOf, type Placement } from "@/model/object-map"
import { useObjectEdits } from "@/routes/objects/edits"
import { ObjectEditor } from "@/routes/objects/editor"
import { KindsPage } from "@/routes/objects/kinds"
import { MapPage } from "@/routes/objects/map-page"
import { rootOf, useRoots, type Roots } from "@/routes/objects/roots"
import { ServicesPage } from "@/routes/objects/services"

const route = getRouteApi("/projects/$project/objects")

export function ObjectsPage() {
  const t = useT()
  const { project } = route.useParams()
  const search = route.useSearch()
  const placement = useQuery(placementQuery(project))
  const roots = useRoots(project)
  const edits = useObjectEdits(project)
  const leaving = useBlocker({
    shouldBlockFn: ({ current, next }) =>
      edits.list.length > 0 && current.pathname !== next.pathname,
    enableBeforeUnload: () => edits.list.length > 0,
    withResolver: true,
  })
  const address = search.object ? parseObjectKey(search.object) : undefined
  const asked = search.of ? parseRefKey(search.of) : undefined

  const page = () => {
    if (search.object && address) {
      const root = asked ?? belongsTo(placement.data, search.object, roots)
      return (
        <ObjectEditor
          project={project}
          objectKey={search.object}
          address={address}
          placement={placement.data}
          root={root}
          roots={roots}
          edits={edits}
        />
      )
    }
    if (asked) return <MapPage project={project} root={asked} roots={roots} placement={placement} />
    if (search.view === "kinds") return <KindsPage />
    return <ServicesPage project={project} roots={roots} placement={placement} />
  }

  return (
    <>
      {page()}
      {edits.dialog}
      {leaving.status === "blocked" ? (
        <LeaveDialog onStay={leaving.reset} onLeave={leaving.proceed}>
          {t("draft.leaveBody", edits.list.length)}
        </LeaveDialog>
      ) : null}
    </>
  )
}

/** What an object opened by its own link belongs to: the first root of its own, or for a replica
 * the one that runs it. */
function belongsTo(placement: Placement | undefined, key: string, roots: Roots): Ref | undefined {
  const placed = placement?.objects.find((o) => keyOf(o) === key)
  const root = placed?.roots.find(({ kind }) => kind !== "volume")
  if (root) return root.object
  const address = parseObjectKey(key)
  return address?.resource === "pods" ? rootOf(roots, address.name)?.ref : undefined
}
