// Who can use one project: its members and its API tokens.
import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link } from "@tanstack/react-router"
import { useState } from "react"
import { toast } from "sonner"
import ArrowLeftIcon from "~icons/ph/arrow-left"
import UserPlusIcon from "~icons/ph/user-plus"

import type { Schemas } from "@/api/client"
import { membersQuery } from "@/api/members"
import { gateOf, GateTip, type Gate } from "@/components/gate"
import { useProjectTitle } from "@/components/members/access"
import { AddMemberDrawer } from "@/components/members/add"
import { ManageDenied } from "@/components/members/dialogs"
import { MemberRow } from "@/components/members/member-row"
import { NotInstalled } from "@/components/members/page"
import { PersonDrawer } from "@/components/members/person"
import { TokenDrawer } from "@/components/members/token-drawer"
import { TokenRow } from "@/components/members/token-row"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { RefusedSome, UnreadList, Unusable } from "@/components/refused"
import { Group } from "@/components/group"
import { ColumnNames, FoldedRows, Sheet } from "@/components/section"
import { useT } from "@/i18n"
import { listItems, unreadError } from "@/lib/status"
import { cn } from "@/lib/utils"
import { projectTokens, type ApiToken } from "@/model/api-tokens"
import { linksOf, projectPeople, workingLinks, type Member } from "@/model/members"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"

const route = getRouteApi("/projects/$project/settings/members")

type Open =
  | { kind: "add" }
  | { kind: "person"; member: Member }
  | { kind: "token"; token: ApiToken }

export function ProjectMembersPage() {
  const { project } = route.useParams()
  const t = useT()
  const { data, isPending, error } = useQuery(membersQuery)
  const [open, setOpen] = useState<Open>()
  return (
    <PageColumn width="content" gap="lg" className="my-6 md:my-8">
      <div className="flex flex-col gap-2">
        <Link
          to="/projects/$project/settings"
          params={{ project }}
          className={cn(buttonVariants({ variant: "ghost", size: "sm" }), "-ml-2 self-start")}
        >
          <ArrowLeftIcon aria-hidden="true" data-icon="inline-start" />
          {t("project.entry.settings")}
        </Link>
        <PageHeader
          title={t("members.title")}
          actions={data ? <Add data={data} onAdd={() => setOpen({ kind: "add" })} /> : undefined}
        />
      </div>
      {isPending ? (
        <LoadingRows label={t("common.loading")} rows={4} />
      ) : data ? (
        <>
          <People project={project} data={data} onOpen={setOpen} />
          <Tokens project={project} data={data} onOpen={setOpen} />
          {open ? (
            <Opened open={open} project={project} data={data} onClose={() => setOpen(undefined)} />
          ) : null}
        </>
      ) : (
        <Problem error={error} what={t("refused.see", t("members.everyone"))} />
      )}
    </PageColumn>
  )
}

const manageGate = (data: Schemas.MembersView): Gate =>
  gateOf("changeMembers", data.canManage, "cluster")

/** Nothing without the member roles: there is no role to give. */
function Add({ data, onAdd }: { data: Schemas.MembersView; onAdd: () => void }) {
  const t = useT()
  if (!data.installed || !data.projectRoles || unreadError(data.items)) return null
  return (
    <GateTip gate={manageGate(data)}>
      <Button size="sm" onClick={onAdd}>
        <UserPlusIcon aria-hidden="true" data-icon="inline-start" />
        {t("projectMembers.add")}
      </Button>
    </GateTip>
  )
}

const SHOWN = 20

function People({
  project,
  data,
  onOpen,
}: {
  project: string
  data: Schemas.MembersView
  onOpen: (open: Open) => void
}) {
  const t = useT()
  if (!data.installed) return <NotInstalled />
  const unread = unreadError(data.items)
  const people = projectPeople(listItems(data.items) ?? [], project)
  const links = workingLinks(data)
  return (
    <>
      <ManageDenied hint={data.canManage} denied={t("members.denied")} />
      <RefusedSome errors={data.errors} />
      <Unusable errors={data.errors} />
      <section aria-label={t("members.title")}>
        <Sheet>
          {unread ? (
            <div className="px-5 py-3">
              <UnreadList error={unread} />
            </div>
          ) : (
            <>
              <ColumnNames className="hidden gap-x-4 md:grid md:grid-cols-person">
                <span>{t("members.column.name")}</span>
                <span>{t("projectMembers.role")}</span>
                <span>{t("members.column.lastSignIn")}</span>
              </ColumnNames>
              <FoldedRows items={people} limit={SHOWN} keyOf={({ member }) => member.username}>
                {({ member, role }) => (
                  <MemberRow
                    member={member}
                    rights={[t(role === "admin" ? "members.role.admin" : `roles.${role}`)]}
                    links={links && linksOf(member, links)}
                    onOpen={() => onOpen({ kind: "person", member })}
                  />
                )}
              </FoldedRows>
            </>
          )}
        </Sheet>
      </section>
    </>
  )
}

function Tokens({
  project,
  data,
  onOpen,
}: {
  project: string
  data: Schemas.MembersView
  onOpen: (open: Open) => void
}) {
  const t = useT()
  const unread = unreadError(data.apiTokens)
  const tokens = projectTokens(listItems(data.apiTokens) ?? [], project)
  if (!unread && tokens.length === 0) return null
  const manage = gateOf("changeApiTokens", data.canManageTokens, "cluster").open
  return (
    <Group id="project-tokens" title={t("projectMembers.tokens")}>
      {unread ? (
        <div className="px-5 py-3">
          <UnreadList error={unread} />
        </div>
      ) : (
        <>
          <ColumnNames className="hidden gap-x-4 md:grid md:grid-cols-person">
            <span>{t("apiTokens.name")}</span>
            <span>{t("projectMembers.role")}</span>
            <span>{t("apiTokens.column.expiry")}</span>
          </ColumnNames>
          <FoldedRows items={tokens} limit={SHOWN} keyOf={({ token }) => token.name}>
            {({ token, role }) => (
              <TokenRow
                token={token}
                rights={[t(`roles.${role}`)]}
                manage={manage}
                onOpen={() => onOpen({ kind: "token", token })}
              />
            )}
          </FoldedRows>
        </>
      )}
    </Group>
  )
}

/** What is open over the page. A person or token opened before a change is shown as the lists now
 * have them. */
function Opened({
  open,
  project,
  data,
  onClose,
}: {
  open: Open
  project: string
  data: Schemas.MembersView
  onClose: () => void
}) {
  const t = useT()
  const title = useProjectTitle()(project)
  switch (open.kind) {
    case "add":
      return (
        <AddMemberDrawer
          project={project}
          title={title}
          data={data}
          onAdded={(name) => toast.success(t("projectMembers.added", name, title))}
          onClose={onClose}
        />
      )
    case "person": {
      const member =
        listItems(data.items)?.find((m) => m.username === open.member.username) ?? open.member
      return (
        <PersonDrawer
          member={member}
          links={linksOf(member, workingLinks(data) ?? [])}
          setupLinks={data.setupLinks}
          projectRoles={data.projectRoles}
          onClose={onClose}
        />
      )
    }
    case "token": {
      const token =
        listItems(data.apiTokens)?.find((item) => item.name === open.token.name) ?? open.token
      return (
        <TokenDrawer
          token={token}
          projectRoles={data.projectRoles}
          manage={gateOf("changeApiTokens", data.canManageTokens, "cluster")}
          onClose={onClose}
        />
      )
    }
  }
}
