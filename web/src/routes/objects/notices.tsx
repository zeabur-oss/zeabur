// What a person should know before they change an object: whom else it reaches, who writes it back,
// and why it cannot be changed here.
import { Link } from "@tanstack/react-router"
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import type { ObjectAddress } from "@/api/queries/objects"
import { useGateReason, type Gate } from "@/components/gate"
import { Unusable } from "@/components/refused"
import { useT, type Translate } from "@/i18n"
import { refId, sameRef, type Ref } from "@/lib/objects"
import { objectLink } from "@/lib/place"
import { alsoUsedBy, keyOf, type Placed, type Placement } from "@/model/object-map"
import type { Roots } from "@/routes/objects/roots"
import { label, objectWords, unplacedWords } from "@/routes/objects/words"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"

interface About {
  project: string
  address: ObjectAddress
  object: Schemas.ObjectDocument
  placed?: Placed
  placement?: Placement
  root?: Ref
  roots: Roots
  editable: boolean
  /** The fields of its kind could not be read. */
  unchecked: boolean
}

export function Notices(about: About) {
  const t = useT()
  const { object, placed, root, editable, unchecked, address } = about
  const others = placed ? alsoUsedBy(placed, root) : []
  return (
    <>
      <Unusable errors={object.errors} />
      {placed?.unplaced ? <Notice>{whyNowhere(t, placed.unplaced)}</Notice> : null}
      {editable && others.length > 0 ? (
        <Notice>{t("objects.shared", t("common.list", others))}</Notice>
      ) : null}
      {editable && address.resource === "secrets" ? <Notice>{t("yaml.editSecret")}</Notice> : null}
      {unchecked ? <Notice>{t("objects.unchecked")}</Notice> : null}
    </>
  )
}

function whyNowhere(t: Translate, unplaced: Schemas.Unplaced) {
  const why = unplacedWords(t, unplaced)
  const { type } = unplaced.reason
  return type === "unreadParent" || type === "unreadKinds" ? why : t("objects.belongsNowhere", why)
}

/** What made the object and writes it back. */
const makerOf = ({
  address,
  placed,
  root,
}: Pick<About, "address" | "placed" | "root">): Ref | undefined =>
  placed?.madeBy ?? (address.resource === "pods" && address.group === "" ? root : undefined)

export function ReadOnly(about: Omit<About, "unchecked" | "editable"> & { gate: Gate }) {
  const t = useT()
  const closed = useGateReason()(about.gate)
  const maker = makerOf(about)
  const tool = about.object.provenance.tool
  return (
    <>
      <span className="font-medium text-main">{t("objects.viewOnly")}</span>
      {maker ? (
        <Generated maker={maker} about={about} />
      ) : (
        <span className="min-w-0 flex-1 wrap-anywhere">
          {tool ? t("common.managedByDetail", tool) : (closed ?? t("objects.generated"))}
        </span>
      )}
    </>
  )
}

function Generated({
  maker,
  about: { project, placement, root, roots },
}: {
  maker: Ref
  about: Pick<About, "project" | "placement" | "root" | "roots">
}) {
  const t = useT()
  const name = roots.get(refId(maker))?.title ?? label(maker)
  const made = placement?.objects.find((o) => sameRef(o.object, maker))
  const key = made && keyOf(made)
  const link =
    placement && made && key ? (
      <Link
        {...objectLink(project, key, root ?? maker)}
        className={buttonVariants({ variant: "outline", size: "xs" })}
      >
        {t("objects.goTo", objectWords(t, placement, made, name).title)}
      </Link>
    ) : undefined
  return (
    <>
      <span className="min-w-0 flex-1 wrap-anywhere">{t("objects.generated.banner", name)}</span>
      {link}
    </>
  )
}

const Notice = ({ children }: { children: ReactNode }) => (
  <div className="flex min-h-10 flex-wrap items-center justify-between gap-x-4 gap-y-2 border-b border-v2-border bg-surface-frame px-4 py-2 text-xs text-secondary">
    <p className="min-w-0 flex-1">{children}</p>
  </div>
)
