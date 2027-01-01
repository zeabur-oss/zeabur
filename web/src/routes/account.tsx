import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState } from "react"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import CaretRightIcon from "~icons/ph/caret-right"

import { isUnread, type Schemas } from "@/api/client"
import { accountQuery, membersQuery } from "@/api/members"
import { whoamiQuery } from "@/api/queries/session"
import { Fact, Facts, FoldedRows } from "@/components/section"
import { NothingFound } from "@/components/empty-page"
import { FilterField } from "@/components/filter-field"
import { GroupRow } from "@/components/group"
import { Problem } from "@/components/problem"
import { SettingsGroup } from "@/components/setting-rows"
import { useT } from "@/i18n"
import {
  accessRows,
  accessHasFilter,
  filterAccess,
  projectName,
  type ProjectAccess,
} from "@/model/account"
import { signInMethods, yourself, type Member } from "@/model/members"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { buttonVariants } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"

type Account = Schemas.AccountView

/** Who the person is, how they sign in and what they can do in each project: the top of the
 * settings page. */
export function AccountPanels() {
  const t = useT()
  const account = useQuery(accountQuery)
  if (account.isPending) return <Skeleton variant="card" className="h-40" />
  if (isUnread(account))
    return <Problem error={account.error} what={t("refused.see", t("account.yours"))} />
  return (
    <>
      <SettingsGroup title={t("account.title")}>
        <You account={account.data} />
        <SignIn url={account.data.manageSignInUrl} />
      </SettingsGroup>
      <Access account={account.data} />
    </>
  )
}

function You({ account }: { account: Account }) {
  const t = useT()
  const name = useQuery(whoamiQuery).data?.displayName || account.username
  return (
    <div>
      <GroupRow title={<span translate="no">{name}</span>} />
      <div className="px-4 pb-3">
        <Collapsible>
          <CollapsibleTrigger variant="disclosure">
            <CaretRightIcon aria-hidden="true" />
            {t("account.kubernetes")}
          </CollapsibleTrigger>
          <CollapsibleContent>
            <div className="pt-3">
              <Facts>
                <Fact label={t("account.username")}>
                  <span className="type-mono" translate="no">
                    {account.username}
                  </span>
                </Fact>
                {account.groups.length > 0 ? (
                  <Fact label={t("account.groups")}>
                    <ul className="flex flex-col type-mono" translate="no">
                      {account.groups.map((group) => (
                        <li key={group}>{group}</li>
                      ))}
                    </ul>
                  </Fact>
                ) : null}
              </Facts>
            </div>
          </CollapsibleContent>
        </Collapsible>
      </div>
    </div>
  )
}

/** The ways to sign in. Only a person who may read the members can read their own, so anyone else
 * reads the advice instead of a count. */
function SignIn({ url }: { url?: string | null }) {
  const t = useT()
  const members = useQuery(membersQuery)
  const you = yourself(members.data)
  const ways = useWays()(you)
  if (!url && ways.length === 0) return null
  const onlyPasskey = ways.length === 1 && you?.passkeys.length === 1
  return (
    <GroupRow
      title={t("account.signIn")}
      sub={ways.length === 0 && members.isPending ? undefined : <Ways ways={ways} />}
    >
      {url ? (
        <a
          href={url}
          target="_blank"
          rel="noreferrer"
          className={buttonVariants({ size: "sm", variant: "outline" })}
        >
          {t(onlyPasskey ? "account.addWay" : "account.manageSignIn")}
          <ArrowSquareOutIcon aria-hidden="true" data-icon="inline-end" />
          <span className="sr-only">{t("common.newTab")}</span>
        </a>
      ) : null}
    </GroupRow>
  )
}

function Ways({ ways }: { ways: string[] }) {
  const t = useT()
  const [only] = ways
  if (only === undefined) return t("account.twoWays")
  if (ways.length > 1) return t("common.list", ways)
  return <span className="text-warn-strong">{t("account.onlyWay", only)}</span>
}

function useWays() {
  const t = useT()
  return (you: Member | undefined): string[] =>
    you && signInMethods(you) > 0
      ? [
          ...you.passkeys.map((passkey) => passkey.label ?? t("passkey.unnamed")),
          ...you.linked.map((linked) => linked.provider),
          ...(you.password ? [t("account.password")] : []),
        ]
      : []
}

function Access({ account }: { account: Account }) {
  const t = useT()
  const [query, setQuery] = useState("")
  const rows = accessRows(account.projects ?? [])
  const shown = filterAccess(rows, query)
  if (account.clusterAdmin)
    return (
      <SettingsGroup title={t("account.access")}>
        <GroupRow title={t("account.allProjects")} sub={t("account.clusterAdmin")} />
      </SettingsGroup>
    )
  return (
    <div className="flex flex-col gap-3">
      <SettingsGroup title={t("account.access")}>
        {accessHasFilter(rows.length) ? (
          <div className="px-4 py-3">
            <FilterField value={query} onChange={setQuery} label={t("account.filter")} wide />
          </div>
        ) : null}
        {shown.length > 0 ? (
          <FoldedRows items={shown} limit={20} keyOf={(project) => project.name}>
            {(project) => <AccessRow project={project} />}
          </FoldedRows>
        ) : rows.length > 0 ? (
          <NothingFound
            framed
            title={t("projects.noMatch", query.trim())}
            onClear={() => setQuery("")}
          />
        ) : (
          <p className="px-4 py-3 type-body text-secondary">
            {t(account.projects ? "account.noProjects" : "account.unlisted")}
          </p>
        )}
      </SettingsGroup>
      <p className="type-meta text-secondary">{t("account.askAdmin")}</p>
    </div>
  )
}

function AccessRow({ project }: { project: ProjectAccess }) {
  const t = useT()
  const means = {
    admin: "account.means.admin",
    developer: "roles.developerHint",
    viewer: "roles.viewerHint",
  } as const
  const role = project.role === "none" ? undefined : project.role
  return (
    <GroupRow
      title={
        <Link
          to="/projects/$project"
          params={{ project: project.name }}
          className="hover:underline"
          translate="no"
        >
          {projectName(project)}
        </Link>
      }
      sub={t(role ? means[role] : "account.unreadHint")}
    >
      <Badge variant={role ? "secondary" : "warn"}>
        {t(role ? `account.role.${role}` : "account.unread")}
      </Badge>
    </GroupRow>
  )
}
