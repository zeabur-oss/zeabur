import { useState } from "react"
import UserPlusIcon from "~icons/ph/user-plus"

import type { Schemas } from "@/api/client"
import type { SetupLink } from "@/api/members"
import { Ago } from "@/components/bits"
import { FilterField } from "@/components/filter-field"
import { GateTip, gateOf, type Gate } from "@/components/gate"
import { useAccessLines } from "@/components/members/access"
import { RevokeLink } from "@/components/members/credentials"
import { LinksUnavailable, ManageDenied } from "@/components/members/dialogs"
import { InviteDrawer } from "@/components/members/invite"
import { LinkDrawer, useNewLink } from "@/components/members/link"
import { MembersFrame, RowAction, RowFrame, RowName } from "@/components/members/page"
import { PersonDrawer } from "@/components/members/person"
import { Problem } from "@/components/problem"
import { RefusedSome, UnreadList, Unusable } from "@/components/refused"
import { ColumnNames, Entry, FoldedRows, Section, Sheet } from "@/components/section"
import { StatusDot } from "@/components/status"
import { useI18n, useT } from "@/i18n"
import { formatAgo } from "@/lib/format"
import { listItems, unreadError } from "@/lib/status"
import {
  filterMembers,
  linksOf,
  linkState,
  memberName,
  membersHaveFilter,
  needLink,
  pendingInvitations,
  signInMethods,
  sortMembers,
  strangers,
  type Invitation,
  type Member,
} from "@/model/members"
import { Avatar } from "@zeabur-oss/design-system/components/avatar"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"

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
              size="sm"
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

/** The links that still work, or nothing when they could not be read. */
const workingLinks = (data: Schemas.MembersView): Invitation[] | undefined => {
  const links = listItems(data.invitations)
  return links && pendingInvitations(links, Date.now())
}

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
        <Sheet>
          <div className="px-5 py-3">
            <UnreadList error={unread} />
          </div>
        </Sheet>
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
          <div className="px-5 py-3">
            <UnreadList error={linksError} />
          </div>
        </Section>
      ) : null}
    </>
  )
}

function NotInstalled() {
  const t = useT()
  return (
    <Empty variant="outline">
      <EmptyHeader>
        <EmptyMedia>
          <Illustration kind="empty" />
        </EmptyMedia>
        <EmptyTitle>{t("members.notInstalled")}</EmptyTitle>
        <EmptyDescription>{t("members.notInstalledBody")}</EmptyDescription>
      </EmptyHeader>
    </Empty>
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
    <Sheet>
      <FoldedRows items={members} limit={NEED_LINK_SHOWN} keyOf={(m) => m.username}>
        {(member) => <NeedsLink member={member} manage={manage} onOpen={onOpen} />}
      </FoldedRows>
    </Sheet>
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
    <Entry
      health="warn"
      title={t("members.needsLink", name)}
      action={
        <GateTip gate={manage}>
          <Button
            size="sm"
            variant="outline"
            loading={create.isPending}
            onClick={() => create.mutate(member.username)}
          >
            {t("invite.create")}
          </Button>
        </GateTip>
      }
    >
      <p className="text-secondary">{t("members.newLinkSend")}</p>
      {create.isError ? <Problem error={create.error} /> : null}
    </Entry>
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
        <Sheet>
          {shown.length === 0 ? (
            <p className="flex min-h-11 items-center px-5 type-body text-secondary">
              {t(query ? "members.noMatch" : "members.none")}
            </p>
          ) : (
            <>
              <ColumnNames className="hidden gap-x-4 md:grid md:grid-cols-person">
                <span>{t("members.column.name")}</span>
                <span>{t("members.column.rights")}</span>
                <span>{t("members.column.lastSignIn")}</span>
              </ColumnNames>
              <FoldedRows
                items={shown}
                limit={MEMBERS_SHOWN}
                keyOf={(row) => ("member" in row ? row.member.username : row.stranger.name)}
              >
                {(row) =>
                  "member" in row ? (
                    <MemberRow
                      member={row.member}
                      links={links && linksOf(row.member, links)}
                      onOpen={onOpen}
                    />
                  ) : (
                    <StrangerRow invitation={row.stranger} />
                  )
                }
              </FoldedRows>
            </>
          )}
        </Sheet>
      </section>
    </div>
  )
}

function MemberRow({
  member,
  links,
  onOpen,
}: {
  member: Member
  links: Invitation[] | undefined
  onOpen: (open: Open) => void
}) {
  const t = useT()
  const lines = useAccessLines()(member)
  const name = memberName(member)
  return (
    <RowFrame
      who={
        <RowName
          icon={<Avatar size="sm" shape="circle" name={name} />}
          name={name}
          note={member.you ? t("members.you") : undefined}
          sub={name === member.username ? undefined : <span translate="no">{member.username}</span>}
          onOpen={() => onOpen({ kind: "person", member })}
        />
      }
      rights={lines}
      state={<SignInState member={member} links={links} />}
      action={<RowAction>{t(member.canChangeAccess ? "members.edit" : "members.view")}</RowAction>}
    />
  )
}

/** When they last signed in, or why they cannot yet, and what to know about the next time. */
function SignInState({ member, links }: { member: Member; links: Invitation[] | undefined }) {
  const t = useT()
  const ways = signInMethods(member)
  if (member.disabled) return <span>{t("members.disabled")}</span>
  if (ways === 0) return <NotSetUp links={links} />
  return (
    <>
      <span>
        <span className="md:hidden">{t("members.column.lastSignIn")} </span>
        <Ago iso={member.lastSignInAt} />
      </span>
      {ways === 1 ? <span className="type-meta">{t("members.onlyOne")}</span> : null}
      {links?.map((link) => (
        <LinkExpires key={link.name} link={link} />
      ))}
    </>
  )
}

function NotSetUp({ links }: { links: Invitation[] | undefined }) {
  const t = useT()
  const none = links?.length === 0
  return (
    <span className="flex items-start gap-2">
      <span className="flex h-5 shrink-0 items-center max-md:h-4">
        <StatusDot health={none ? "warn" : "idle"} />
      </span>
      <span className="flex min-w-0 flex-col gap-0.5">
        <span>{t("members.notSetUp")}</span>
        {none ? <span className="type-meta">{t("members.noLink")}</span> : null}
        {links?.map((link) => (
          <LinkExpires key={link.name} link={link} />
        ))}
      </span>
    </span>
  )
}

function LinkExpires({ link }: { link: Invitation }) {
  const { t, locale } = useI18n()
  return (
    <span className="type-meta">{t("members.linkExpires", formatAgo(link.expiresAt, locale))}</span>
  )
}

/** A link for a name that has no account. */
function StrangerRow({ invitation }: { invitation: Invitation }) {
  const t = useT()
  return (
    <RowFrame
      who={
        <span className="flex min-w-0 items-center gap-3">
          <Avatar size="sm" shape="circle" name={invitation.username} />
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
