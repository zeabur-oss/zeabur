// The bar at the top of a service, a database or an object store: what it is, how it stands and
// where it is reached on two lines, then its buttons. Both lines are always there.
import type { ComponentProps, ReactNode } from "react"
import ArrowUpRightIcon from "~icons/ph/arrow-up-right"

import type { Schemas } from "@/api/client"
import { ActButton, ActItem, type Act } from "@/components/act"
import { CopyButton } from "@/components/bits"
import { NameForm, PageName, type NameEdit } from "@/components/rename"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { Since } from "@/routes/service/status-card"

export function PageBar({
  icon,
  edit,
  state,
  since,
  address,
  failing = false,
  children,
}: {
  icon: ReactNode
  edit: NameEdit
  state: ReactNode
  /** Since when, or how often it restarted, where there is room. */
  since?: ReactNode
  /** The second line. */
  address: ReactNode
  /** On a phone the name then has the first line, and the state the second. */
  failing?: boolean
  /** The buttons. */
  children: ReactNode
}) {
  return (
    <div className="@container/bar flex items-center gap-3 pt-3.5 pb-1.5 md:pt-4 md:pb-2">
      <span className="flex size-11 shrink-0 items-center justify-center rounded-xl border border-main bg-card">
        {icon}
      </span>
      {edit.editing ? (
        <NameForm edit={edit} />
      ) : (
        <div className="flex h-12 min-w-0 flex-1 flex-col">
          <div className="flex h-7 min-w-0 items-center gap-2.5">
            <PageName renaming={edit.renaming} />
            <span className={cn("flex max-w-3/5 shrink-0", failing && "max-sm:hidden")}>
              {state}
            </span>
            <span className="hidden min-w-0 flex-1 basis-0 truncate text-sm text-secondary @3xl/bar:block">
              {since}
            </span>
          </div>
          <div className="flex h-5 min-w-0 items-center gap-2 text-sm text-main">
            {failing ? <span className="flex min-w-0 sm:hidden">{state}</span> : null}
            <span className={cn("contents", failing && "max-sm:hidden")}>{address}</span>
          </div>
        </div>
      )}
      <div className={cn("flex shrink-0 items-center gap-2", edit.editing && "max-sm:hidden")}>
        {children}
      </div>
    </div>
  )
}

/** Something more on the second line, where there is room. */
export function BarAside({ children }: { children: ReactNode }) {
  return (
    <span className="hidden max-w-1/2 shrink-0 truncate text-secondary @3xl/bar:block">
      {children}
    </span>
  )
}

/** Where it is reached. A website opens; on a phone that takes the place of its button. */
export function BarAddress({
  text,
  copy = text,
  href,
  mono = false,
}: {
  text: string
  copy?: string
  href?: string
  mono?: boolean
}) {
  const t = useT()
  const button = (
    <span className={cn("-m-1 shrink-0", href && "hidden @lg/bar:block")}>
      <CopyButton value={copy} of={text} />
    </span>
  )
  if (!href)
    return (
      <>
        <span className={cn("min-w-0 truncate", mono && "type-mono")} title={text} translate="no">
          {text}
        </span>
        {button}
      </>
    )
  return (
    <>
      <a
        href={href}
        target="_blank"
        rel="noreferrer noopener"
        title={text}
        className="flex min-w-0 items-center gap-1.5 rounded-sm hover:underline"
      >
        <span className="min-w-0 truncate" translate="no">
          {text}
        </span>
        <ArrowUpRightIcon
          aria-hidden="true"
          className="size-3.5 shrink-0 text-secondary @lg/bar:hidden"
        />
        <span className="sr-only"> {t("common.newTab")}</span>
      </a>
      {button}
    </>
  )
}

/** An action beside the menu: its icon alone where the bar is narrow, and an item of the menu on a
 * phone (`PhoneItems`). */
export function BarButton({ act }: { act: Act }) {
  if (!act.icon) return <ActButton act={act} variant="secondary" className="max-sm:hidden" />
  return (
    <>
      <ActButton act={act} variant="secondary" className="hidden @3xl/bar:inline-flex" />
      <ActButton
        act={act}
        variant="secondary"
        size="icon"
        iconOnly
        className="max-sm:hidden @3xl/bar:hidden"
      />
    </>
  )
}

/** The bar's buttons as items of its menu, on a phone. */
export const PhoneItems = ({ acts }: { acts: (Act | undefined)[] }) =>
  acts.map((act) => (act ? <ActItem key={act.label} act={act} className="sm:hidden" /> : null))

/** How many of its members run while not all do, else since when it runs. */
export function StoreSince({ store }: { store: StoreStanding }) {
  const t = useT()
  const { health, word } = store.status
  if (health !== "progress" && word !== "ready" && store.members && store.members > 1)
    return t("db.membersReady", store.ready ?? 0, store.members)
  return <Since of={store} />
}

type StoreStanding = ComponentProps<typeof Since>["of"] & {
  status: Schemas.ServiceStatus
  ready?: number
  members?: number
}
