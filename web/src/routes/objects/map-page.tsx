import type { UseQueryResult } from "@tanstack/react-query"
import CubeIcon from "~icons/ph/cube"

import { isUnread } from "@/api/client"
import { EmptyPage } from "@/components/empty-page"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { RefusedSome, UnreadKinds } from "@/components/refused"
import { useT } from "@/i18n"
import { refId, type Ref } from "@/lib/objects"
import { mapOf, type Placement } from "@/model/object-map"
import { Back } from "@/routes/objects/back"
import { boxView } from "@/routes/objects/box-words"
import { ObjectMapView } from "@/routes/objects/map"
import { rootUnread, type Root, type Roots } from "@/routes/objects/roots"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"

/** What a service, database or object store is made of. */
export function MapPage({
  project,
  root: ref,
  roots,
  placement,
}: {
  project: string
  root: Ref
  roots: Roots
  placement: UseQueryResult<Placement>
}) {
  const t = useT()
  const root = roots.get(refId(ref))
  const title = root?.title ?? ref.name
  return (
    <PageColumn gap="md" className="mt-4 mb-16 md:mt-6">
      <div className="flex flex-col gap-3">
        {root ? (
          <Back link={root.link}>{title}</Back>
        ) : (
          <Back link={{ to: "/projects/$project/objects", params: { project } }}>
            {t("objects.back")}
          </Back>
        )}
        <PageHeader title={t("project.entry.objects")} description={t("objects.about", title)} />
      </div>
      {placement.isPending ? (
        <LoadingRows label={t("common.loading")} rows={6} />
      ) : isUnread(placement) ? (
        <Problem error={placement.error} />
      ) : (
        <MapOf project={project} root={root} of={ref} title={title} placement={placement.data} />
      )}
    </PageColumn>
  )
}

function MapOf({
  project,
  root,
  of,
  title,
  placement,
}: {
  project: string
  root?: Root
  of: Ref
  title: string
  placement: Placement
}) {
  const t = useT()
  const map = mapOf(placement, of)
  const viewOf = (box: Parameters<typeof boxView>[1]) =>
    boxView(t, box, { project, placement, ref: of, root })
  const boxes = [...map.path.flat(), ...map.uses]
  if (boxes.length === 0) {
    const errors = placement.errors.filter((error) => rootUnread(error, of, root))
    return errors.length > 0 ? (
      <UnreadKinds errors={errors} />
    ) : (
      <EmptyPage icon={CubeIcon} title={t("objects.gone", title)} />
    )
  }
  return (
    <div className="flex flex-col gap-3">
      <RefusedSome errors={placement.errors} />
      <ObjectMapView map={map} viewOf={viewOf} root={title} />
      {boxes.some((box) => viewOf(box).border === "dashed") ? (
        <p className="text-xs text-secondary">{t("objects.dashed")}</p>
      ) : null}
    </div>
  )
}
