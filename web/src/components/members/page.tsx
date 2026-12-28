// What the tabs of Members share: the frame, and the rows of their tables.
import { useQuery } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import type { ReactNode } from "react"
import UsersThreeIcon from "~icons/ph/users-three"

import type { Schemas } from "@/api/client"
import { membersQuery } from "@/api/members"
import { EmptyPage } from "@/components/empty-page"
import { useClusterAdmin } from "@/components/gate"
import { PageTabsList } from "@/components/page-tabs"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Tabs, TabsTrigger } from "@zeabur-oss/design-system/components/tabs"

const paths = {
  members: "/members",
  tokens: "/members/tokens",
  apps: "/members/apps",
} as const

type MembersTab = keyof typeof paths

/** The page's head and tabs. Only a cluster administrator has the tab of the connected apps. */
export function MembersTabs({
  tab,
  action,
  children,
}: {
  tab: MembersTab
  action: ReactNode
  children: ReactNode
}) {
  const t = useT()
  const navigate = useNavigate()
  const admin = useClusterAdmin()
  return (
    <Tabs
      value={tab}
      onValueChange={(value) => void navigate({ to: paths[value as MembersTab] })}
      variant="page"
      className="flex flex-col"
    >
      <header className="pt-6 md:pt-8">
        <PageColumn gap="sm">
          <PageHeader title={t("members.title")} actions={action} />
          <PageTabsList label={t("members.tabs")} ruled>
            <TabsTrigger value="members">{t("members.title")}</TabsTrigger>
            <TabsTrigger value="tokens">{t("apiTokens.title")}</TabsTrigger>
            {admin || tab === "apps" ? (
              <TabsTrigger value="apps">{t("apps.title")}</TabsTrigger>
            ) : null}
          </PageTabsList>
        </PageColumn>
      </header>
      <PageColumn gap="lg" className="mt-6 mb-12">
        {children}
      </PageColumn>
    </Tabs>
  )
}

/** A tab made from the answer of `GET /members`. */
export function MembersFrame({
  tab,
  what,
  action,
  children,
}: {
  tab: MembersTab
  /** What the tab shows, for when nothing could be read. */
  what: string
  action: (data: Schemas.MembersView) => ReactNode
  children: (data: Schemas.MembersView) => ReactNode
}) {
  const { data, isPending, error } = useQuery(membersQuery)
  return (
    <MembersTabs tab={tab} action={data ? action(data) : undefined}>
      {isPending ? (
        <Skeleton variant="card" className="h-50" />
      ) : data ? (
        children(data)
      ) : (
        <Problem error={error} what={what} />
      )}
    </MembersTabs>
  )
}

/** One row: who or what, its access, its state and what to do; under each other on a phone. */
export function RowFrame({
  who,
  rights,
  state,
  action,
}: {
  who: ReactNode
  rights: string[]
  state: ReactNode
  action: ReactNode
}) {
  return (
    <div className="relative grid min-h-14 grid-cols-invitation-phone items-center gap-x-4 gap-y-0.5 px-5 py-2.5 type-body hover:bg-v2-surface-hover md:grid-cols-person">
      {who}
      <span className="flex min-w-0 flex-col text-main max-md:order-last max-md:col-span-2 max-md:pl-10 max-md:type-meta max-md:text-secondary">
        {rights.map((line) => (
          <span key={line} className="truncate" title={line}>
            {line}
          </span>
        ))}
      </span>
      <span className="flex min-w-0 flex-col gap-0.5 text-secondary max-md:order-last max-md:col-span-2 max-md:pl-10 max-md:type-meta">
        {state}
      </span>
      <span className="flex justify-end">{action}</span>
    </div>
  )
}

/** The first cell of a row. With `onOpen`, its name opens the row's drawer from anywhere on the
 * row. */
export function RowName({
  icon,
  name,
  note,
  sub,
  onOpen,
}: {
  icon: ReactNode
  name: string
  note?: string
  sub?: ReactNode
  onOpen?: () => void
}) {
  return (
    <span className="flex min-w-0 items-center gap-3">
      {icon}
      <span className="flex min-w-0 flex-col">
        <span className="flex min-w-0 items-baseline gap-1.5">
          {onOpen ? (
            <button
              type="button"
              onClick={onOpen}
              className="truncate text-left text-sm font-medium text-main outline-none after:absolute after:inset-0 focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-ring"
              title={name}
            >
              {name}
            </button>
          ) : (
            <span className="truncate text-sm font-medium text-main" title={name}>
              {name}
            </span>
          )}
          {note ? <span className="shrink-0 type-meta text-secondary">{note}</span> : null}
        </span>
        {sub ? <span className="truncate type-meta text-secondary">{sub}</span> : null}
      </span>
    </span>
  )
}

/** What pressing a row does, at its end. */
export function RowAction({ children }: { children: ReactNode }) {
  return (
    <span aria-hidden="true" className="type-meta font-medium text-secondary">
      {children}
    </span>
  )
}

/** In place of the members, which Zeabur Identity keeps. */
export function NotInstalled() {
  const t = useT()
  return (
    <EmptyPage
      icon={UsersThreeIcon}
      title={t("members.notInstalled")}
      text={t("members.notInstalledBody")}
    />
  )
}
