import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import AppWindowIcon from "~icons/ph/app-window"
import PlusIcon from "~icons/ph/plus"

import type { Schemas } from "@/api/client"
import { connectedAppsQuery } from "@/api/members"
import { EmptyPage } from "@/components/empty-page"
import { AppDrawer, ConnectAppDrawer } from "@/components/members/app-drawer"
import { MembersTabs, RowAction, RowFrame, RowName } from "@/components/members/page"
import { Problem } from "@/components/problem"
import { RefusedSome, Unusable } from "@/components/refused"
import { FoldedRows, Section, Sheet } from "@/components/section"
import { useT } from "@/i18n"
import { hostOf, type ConnectedApp } from "@/model/connected-apps"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

/** What the drawer shows: the form of a new app, or an app. */
type Open = "new" | ConnectedApp

/** The apps that members sign in to with Zeabur, for cluster administrators. */
export function ConnectedAppsPage() {
  const t = useT()
  const { data, isPending, error } = useQuery(connectedAppsQuery)
  const [open, setOpen] = useState<Open>()
  const close = () => setOpen(undefined)
  return (
    <MembersTabs
      tab="apps"
      action={
        data ? (
          <Button size="sm" onClick={() => setOpen("new")}>
            <PlusIcon aria-hidden="true" data-icon="inline-start" />
            {t("apps.connect")}
          </Button>
        ) : undefined
      }
    >
      {isPending ? (
        <Skeleton variant="card" className="h-50" />
      ) : data ? (
        <AppLists data={data} onOpen={setOpen} />
      ) : (
        <Problem error={error} what={t("refused.see", t("apps.title"))} />
      )}
      {open ? (
        <OpenDrawer open={open} apps={data?.items ?? []} issuer={data?.issuer} onClose={close} />
      ) : null}
    </MembersTabs>
  )
}

function OpenDrawer({
  open,
  apps,
  issuer,
  onClose,
}: {
  open: Open
  apps: ConnectedApp[]
  issuer: string | null | undefined
  onClose: () => void
}) {
  if (open === "new") return <ConnectAppDrawer issuer={issuer ?? undefined} onClose={onClose} />
  // After a change, the app as the list now has it.
  const app = apps.find(({ clientId }) => clientId === open.clientId) ?? open
  return <AppDrawer app={app} issuer={issuer ?? undefined} onClose={onClose} />
}

const APPS_SHOWN = 20

function AppLists({
  data,
  onOpen,
}: {
  data: Schemas.ConnectedAppsView
  onOpen: (app: ConnectedApp) => void
}) {
  const t = useT()
  const apps = data.items.filter((app) => !app.usedByZeabur)
  const own = data.items.filter((app) => app.usedByZeabur)
  return (
    <>
      <section aria-label={t("apps.title")} className="flex flex-col gap-3">
        <p className="type-body text-secondary">{t("apps.about")}</p>
        {apps.length === 0 && data.errors.length === 0 ? (
          <EmptyPage icon={AppWindowIcon} title={t("apps.none")} />
        ) : null}
        {apps.length > 0 ? (
          <Sheet>
            <FoldedRows items={apps} limit={APPS_SHOWN} keyOf={(app) => app.clientId}>
              {(app) => <AppRow app={app} onOpen={() => onOpen(app)} />}
            </FoldedRows>
          </Sheet>
        ) : null}
        <RefusedSome errors={data.errors} />
        <Unusable errors={data.errors} />
      </section>
      {own.length > 0 ? (
        <Section id="apps-used-by-zeabur" title={t("apps.usedByZeabur")}>
          {own.map((app) => (
            <AppRow key={app.clientId} app={app} />
          ))}
        </Section>
      ) : null}
    </>
  )
}

/** An app in a list: its name, where it is, and whether it can act on the cluster. */
function AppRow({ app, onOpen }: { app: ConnectedApp; onOpen?: () => void }) {
  const t = useT()
  return (
    <RowFrame
      who={
        <RowName
          icon={
            <span className="flex w-7 shrink-0 justify-center text-secondary">
              <AppWindowIcon aria-hidden="true" className="size-4" />
            </span>
          }
          name={app.name}
          onOpen={onOpen}
        />
      }
      rights={[hostOf(app) ?? t("apps.onComputer")]}
      state={app.clusterAccess ? <span>{t("apps.clusterAccess")}</span> : null}
      action={onOpen ? <RowAction>{t("members.view")}</RowAction> : null}
    />
  )
}
