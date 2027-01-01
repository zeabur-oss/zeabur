import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { getRouteApi, Navigate, useBlocker } from "@tanstack/react-router"
import CubeIcon from "~icons/ph/cube"

import { isUnread } from "@/api/client"
import { placementQuery } from "@/api/queries/objects"
import { EmptyPage } from "@/components/empty-page"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { LeaveDialog } from "@/components/leave-dialog"
import { useT } from "@/i18n"
import { parseObjectKey, parseRefKey, refId, type Ref } from "@/lib/objects"
import { objectLink } from "@/lib/place"
import { keyOf, type Placement } from "@/model/object-map"
import { useObjectEdits } from "@/routes/objects/edits"
import { ObjectEditor } from "@/routes/objects/editor"
import { KindsPage } from "@/routes/objects/kinds"
import { rootOf, rootUnread, useRoots, type Root, type Roots } from "@/routes/objects/roots"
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
        <>
          {/* The sidebar marks the service that the address names. */}
          {root && !asked ? (
            <Navigate {...objectLink(project, search.object, root)} replace />
          ) : null}
          <ObjectEditor
            project={project}
            address={address}
            placement={placement.data}
            root={root}
            roots={roots}
            edits={edits}
          />
        </>
      )
    }
    if (asked) return <NoObjects of={asked} root={roots.get(refId(asked))} placement={placement} />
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

/** A service named without an object: nothing of it was found, or a list of it could not be read. */
function NoObjects({
  of,
  root,
  placement,
}: {
  of: Ref
  root?: Root
  placement: UseQueryResult<Placement>
}) {
  const t = useT()
  if (isUnread(placement)) return <Problem error={placement.error} />
  const errors = (placement.data?.errors ?? []).filter((error) => rootUnread(error, of, root))
  return errors.length > 0 ? (
    <UnreadKinds errors={errors} />
  ) : (
    <EmptyPage icon={CubeIcon} title={t("objects.gone", of.name)} />
  )
}

/** What an object opened by its own link belongs to: the first root of its own, or for a replica
 * the one that runs it. */
function belongsTo(placement: Placement | undefined, key: string, roots: Roots): Ref | undefined {
  const address = parseObjectKey(key)
  const placed = placement?.objects.find(
    (o) =>
      keyOf(o) === key ||
      (address?.resource === o.object.kind &&
        address.group === o.object.group &&
        address.name === o.object.name),
  )
  const root = placed?.roots.find(({ kind }) => kind !== "volume")
  if (root) return root.object
  return address && (address.resource === "pods" || address.resource === "Pod")
    ? rootOf(roots, address.name)?.ref
    : undefined
}
