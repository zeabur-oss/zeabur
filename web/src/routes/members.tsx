import { tableHeadVariants, tableHeaderVariants } from "@zeabur-oss/design-system/variants/table"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { CardBody, Card } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { FoldedRows } from "@/components/folded"
import { StatusDot } from "@/components/status"
import { useState } from "react"
import UserPlusIcon from "~icons/ph/user-plus"
import UsersThreeIcon from "~icons/ph/users-three"

import type { Schemas } from "@/api/client"
import type { SetupLink } from "@/api/members"
import { EmptyPage, NothingFound } from "@/components/empty-page"
import { FilterField } from "@/components/filter-field"
import { GateTip, gateOf, type Gate } from "@/components/gate"
import { useAccessLines } from "@/components/members/access"
import { RevokeLink } from "@/components/members/credentials"
import { LinksUnavailable, ManageDenied } from "@/components/members/dialogs"
import { InviteDrawer } from "@/components/members/invite"
import { LinkDrawer, useNewLink } from "@/components/members/link"
import { LinkExpires, MemberRow } from "@/components/members/member-row"
import { MembersFrame, NotInstalled, RowFrame } from "@/components/members/page"
import { PersonDrawer } from "@/components/members/person"
import { Problem } from "@/components/problem"
import { RefusedSome, UnreadList, Unusable } from "@/components/refused"
import { useT } from "@/i18n"
import { listItems, unreadError } from "@/lib/status"
import {
  filterMembers,
  linksOf,
  linkState,
  memberName,
  membersHaveFilter,
  needLink,
  sortMembers,
  strangers,
  workingLinks,
  type Invitation,
  type Member,
} from "@/model/members"
import { Avatar } from "@zeabur-oss/design-system/components/avatar"
import { Button } from "@zeabur-oss/design-system/components/button"

type Open =
  | { kind: "invite" }
  | { kind: "person"; member: Member }
  | { kind: "link"; link: SetupLink; name: string }

export function MembersPage() {
  const t = useT()
  const [open, setOpen] = useState<Open>()
  return (
    <MembersFrame
      tab="members"
      what={t("refused.see", t("members.everyone"))}
      action={(data) =>
        data.installed && !unreadError(data.items) ? (
          <GateTip gate={manageGate(data)}>
            <Button
              disabled={linkState(data.setupLinks) !== "ready"}
              onClick={() => setOpen({ kind: "invite" })}
            >
              <UserPlusIcon aria-hidden="true" data-icon="inline-start" />
              {t("members.invite")}
            </Button>
          </GateTip>
        ) : undefined
      }
    >
      {(data) => (
        <>
          <MembersBody data={data} onOpen={setOpen} />
          {open ? <Opened open={open} data={data} onClose={() => setOpen(undefined)} /> : null}
        </>
      )}
    </MembersFrame>
  )
}

const manageGate = (data: Schemas.MembersView): Gate =>
  gateOf("changeMembers", data.canManage, "cluster")

/** What is open over the list. */
function Opened({
  open,
  data,
  onClose,
}: {
  open: Open
  data: Schemas.MembersView
  onClose: () => void
}) {
  const { projectRoles, setupLinks } = data
  const items = listItems(data.items) ?? []
  switch (open.kind) {
    case "invite":
      return <InviteDrawer members={items} projectRoles={projectRoles} onClose={onClose} />
    case "link":
      return <LinkDrawer link={open.link} name={open.name} onClose={onClose} />
    case "person": {
      // A member opened before a change is shown as the list now has them.
      const member = items.find((m) => m.username === open.member.username) ?? open.member
      return (
        <PersonDrawer
          member={member}
          links={linksOf(member, workingLinks(data) ?? [])}
          setupLinks={setupLinks}
          projectRoles={projectRoles}
          onClose={onClose}
        />
      )
    }
  }
}

function MembersBody({
  data,
  onOpen,
}: {
  data: Schemas.MembersView
  onOpen: (open: Open) => void
}) {
  const t = useT()
  if (!data.installed) return <NotInstalled />
  const unread = unreadError(data.items)
  if (unread)
    return (
      <section aria-label={t("members.everyone")}>
        <Card>
          <CardBody>
            <UnreadList error={unread} />
          </CardBody>
        </Card>
      </section>
    )
  const items = listItems(data.items) ?? []
  const links = workingLinks(data)
  const linksError = unreadError(data.invitations)
  return (
    <>
      <LinksUnavailable links={data.setupLinks} />
      <ManageDenied hint={data.canManage} denied={t("members.denied")} />
      {links && linkState(data.setupLinks) === "ready" ? (
        <NeedLink members={needLink(items, links)} manage={manageGate(data)} onOpen={onOpen} />
      ) : null}
      <MemberList items={items} links={links} onOpen={onOpen} />
      <RefusedSome errors={data.errors} />
      <Unusable errors={data.errors} />
      {linksError ? (
        <Section id="members-pending" title={t("members.pending")}>
          <Card>
            <CardBody>
              <UnreadList error={linksError} />
            </CardBody>
          </Card>
        </Section>
      ) : null}
    </>
  )
}

const NEED_LINK_SHOWN = 3

/** People who cannot sign in and have no link to set it up. */
function NeedLink({
  members,
  manage,
  onOpen,
}: {
  members: Member[]
  manage: Gate
  onOpen: (open: Open) => void
}) {
  if (members.length === 0) return null
  return (
    <Card>
      <FoldedRows items={members} limit={NEED_LINK_SHOWN} keyOf={(m) => m.username}>
        {(member) => <NeedsLink member={member} manage={manage} onOpen={onOpen} />}
      </FoldedRows>
    </Card>
  )
}

function NeedsLink({
  member,
  manage,
  onOpen,
}: {
  member: Member
  manage: Gate
  onOpen: (open: Open) => void
}) {
  const t = useT()
  const name = memberName(member)
  const create = useNewLink((link) => onOpen({ kind: "link", link, name }))
  return (
    <ListRow
      leading={<StatusDot health="warn" />}
      title={t("members.needsLink", name)}
      actions={
        <GateTip gate={manage}>
          <Button
            variant="secondary"
            loading={create.isPending}
            onClick={() => create.mutate(member.username)}
          >
            {t("invite.create")}
          </Button>
        </GateTip>
      }
      description={
        <>
          <p className="text-secondary">{t("members.newLinkSend")}</p>
          {create.isError ? <Problem error={create.error} /> : null}
        </>
      }
    />
  )
}

const MEMBERS_SHOWN = 20

type Row = { member: Member } | { stranger: Invitation }

/** Everyone, once: the members, then links for names that have no account. */
function MemberList({
  items,
  links,
  onOpen,
}: {
  items: Member[]
  /** Nothing when the links could not be read. */
  links: Invitation[] | undefined
  onOpen: (open: Open) => void
}) {
  const t = useT()
  const rights = useAccessLines()
  const [query, setQuery] = useState("")
  const shown: Row[] = [
    ...filterMembers(sortMembers(items), query).map((member) => ({ member })),
    ...(query ? [] : strangers(items, links ?? []).map((stranger) => ({ stranger }))),
  ]
  return (
    <div className="flex flex-col gap-3">
      {membersHaveFilter(items.length) ? (
        <FilterField value={query} onChange={setQuery} label={t("members.filter")} />
      ) : null}
      <section aria-label={t("members.everyone")}>
        {shown.length > 0 ? (
          <Card>
            <div
              className={tableHeaderVariants({
                className: tableHeadVariants({
                  className: "hidden items-center gap-x-4 md:grid md:grid-cols-person",
                }),
              })}
            >
              <span>{t("members.column.name")}</span>
              <span>{t("members.column.rights")}</span>
              <span>{t("members.column.lastSignIn")}</span>
            </div>
            <FoldedRows
              items={shown}
              limit={MEMBERS_SHOWN}
              keyOf={(row) => ("member" in row ? row.member.username : row.stranger.name)}
            >
              {(row) => (
                <li>
                  {"member" in row ? (
                    <MemberRow
                      member={row.member}
                      rights={rights(row.member)}
                      links={links && linksOf(row.member, links)}
                      onOpen={() => onOpen({ kind: "person", member: row.member })}
                    />
                  ) : (
                    <StrangerRow invitation={row.stranger} />
                  )}
                </li>
              )}
            </FoldedRows>
          </Card>
        ) : query ? (
          <NothingFound title={t("members.noMatch", query.trim())} onClear={() => setQuery("")} />
        ) : (
          <EmptyPage icon={UsersThreeIcon} title={t("members.none")} />
        )}
      </section>
    </div>
  )
}

/** A link for a name that has no account. */
function StrangerRow({ invitation }: { invitation: Invitation }) {
  const t = useT()
  return (
    <RowFrame
      who={
        <span className="flex min-w-0 items-center gap-3 max-md:contents">
          <Avatar shape="circle" name={invitation.username} />
          <span className="truncate text-sm font-medium text-main" translate="no">
            {invitation.username}
          </span>
        </span>
      }
      rights={[t("members.noAccount")]}
      state={<LinkExpires link={invitation} />}
      action={<RevokeLink name={invitation.name} />}
    />
  )
}
