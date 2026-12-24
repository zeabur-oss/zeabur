import { useMutation, useQuery } from "@tanstack/react-query"
import { useState } from "react"
import { toast } from "sonner"
import ArrowCounterClockwiseIcon from "~icons/ph/arrow-counter-clockwise"
import CaretRightIcon from "~icons/ph/caret-right"
import DotsThreeIcon from "~icons/ph/dots-three"
import LinkSimpleIcon from "~icons/ph/link-simple"
import ShieldWarningIcon from "~icons/ph/shield-warning"
import TrashIcon from "~icons/ph/trash"
import UserGearIcon from "~icons/ph/user-gear"
import UserPlusIcon from "~icons/ph/user-plus"
import XIcon from "~icons/ph/x"

import { membersQuery, refreshMembers, revokeInvitation } from "@/api/members"
import { FilterField } from "@/components/filter-field"
import { Ago } from "@/components/bits"
import {
  AccessDialog,
  ProjectLabel,
  useAccessLines,
  useProjectTitle,
} from "@/components/members/access"
import { ApiTokenList } from "@/components/members/api-tokens"
import { LinkedList, PasskeyList } from "@/components/members/credentials"
import { MemberPlan } from "@/components/members/member-plan"
import {
  InviteDialog,
  LinksUnavailable,
  ManageDenied,
  SetupLinkDialog,
} from "@/components/members/dialogs"
import { Problem } from "@/components/problem"
import { GatedMenuItem, GateTip, gateOf } from "@/components/gate"
import { RefusedSome, Unusable, UnreadList } from "@/components/refused"
import { ColumnNames, FoldedRows, PageState, Section, Sheet } from "@/components/section"
import { listItems, unreadError } from "@/lib/status"
import { useI18n, useT } from "@/i18n"
import { formatAgo, formatTime } from "@/lib/format"
import {
  filterMembers,
  linkState,
  memberName,
  membersLayout,
  needsBackup,
  pendingInvitations,
  signInMethods,
  signInWarning,
  sortMembers,
  type Member,
} from "@/model/members"
import { Avatar } from "@zeabur-oss/design-system/components/avatar"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"
import { Menu, MenuContent, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import type { Schemas } from "@/api/client"
import type { Gate } from "@/components/gate"

const open: Gate = { open: true }

function useManageGate(): Gate {
  return gateOf("changeMembers", useQuery(membersQuery).data?.canManage, "cluster")
}

type Open =
  | { kind: "invite" }
  | { kind: "details"; member: Member }
  | { kind: "link"; member: Member; reset: boolean }
  | { kind: "remove"; member: Member }
  | { kind: "access"; member: Member }

export function MembersPage() {
  const t = useT()
  const members = useQuery(membersQuery)
  const [open, setOpen] = useState<Open>()
  const close = () => setOpen(undefined)
  const data = members.data
  const ready = data ? linkState(data.setupLinks) === "ready" : false
  const manage = gateOf("changeMembers", data?.canManage, "cluster")
  const invite = (
    <Button size="sm" disabled={!ready} onClick={() => setOpen({ kind: "invite" })}>
      <UserPlusIcon aria-hidden="true" data-icon="inline-start" />
      {t("members.invite")}
    </Button>
  )

  return (
    <PageColumn gap="lg" className="mt-6 mb-12 md:mt-8">
      <PageHeader
        title={t("members.title")}
        actions={data?.installed ? <GateTip gate={manage}>{invite}</GateTip> : undefined}
      >
        {data?.installed ? <MembersState items={data.items} /> : null}
      </PageHeader>
      {members.isPending ? (
        <Skeleton variant="card" className="h-50" />
      ) : members.isError ? (
        <Problem error={members.error} what={t("refused.see", t("members.everyone"))} />
      ) : (
        <MembersBody data={members.data} onOpen={setOpen} />
      )}
      {open && data ? (
        <MemberDialog open={open} data={data} onOpen={setOpen} onClose={close} />
      ) : null}
    </PageColumn>
  )
}

/** What is open over the list. */
function MemberDialog({
  open,
  data,
  onOpen,
  onClose,
}: {
  open: Open
  data: Schemas.MembersView
  onOpen: (open: Open) => void
  onClose: () => void
}) {
  const { items, projectRoles } = data
  if (open.kind === "invite")
    return <InviteDialog members={items} projectRoles={projectRoles} onClose={onClose} />
  // A member opened before a change is shown as the list now has them.
  const member = items.find((m) => m.username === open.member.username) ?? open.member
  switch (open.kind) {
    case "details":
      return <MemberPanel member={member} onOpen={onOpen} onClose={onClose} />
    case "access":
      return <AccessDialog member={member} projectRoles={projectRoles} onClose={onClose} />
    case "link":
      return <SetupLinkDialog member={member} reset={open.reset} onClose={onClose} />
    case "remove":
      return <RemoveMember member={member} onClose={onClose} />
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
  const manageTokens = gateOf("changeApiTokens", data.canManageTokens, "cluster")
  return (
    <>
      {data.installed ? (
        <>
          <LinksUnavailable links={data.setupLinks} />
          <ManageDenied hint={data.canManage} denied={t("members.denied")} />
          <MemberList items={data.items} projectRoles={data.projectRoles} onOpen={onOpen} />
        </>
      ) : (
        <Empty variant="outline">
          <EmptyHeader>
            <EmptyMedia>
              <Illustration kind="empty" />
            </EmptyMedia>
            <EmptyTitle>{t("members.notInstalled")}</EmptyTitle>
            <EmptyDescription>{t("members.notInstalledBody")}</EmptyDescription>
          </EmptyHeader>
        </Empty>
      )}
      <RefusedSome errors={data.errors} />
      <Unusable errors={data.errors} />
      <Pending invitations={data.invitations} />
      <ApiTokenList
        tokens={data.apiTokens}
        projectRoles={data.projectRoles}
        manage={manageTokens}
      />
    </>
  )
}

/** Every member by how far their rights reach; a filter above once there are many. */
function MemberList({
  items,
  projectRoles,
  onOpen,
}: {
  items: Member[]
  projectRoles: boolean
  onOpen: (open: Open) => void
}) {
  const t = useT()
  const [query, setQuery] = useState("")
  const layout = membersLayout(items.length)
  if (layout === "empty")
    return (
      <Sheet>
        <p className="flex min-h-11 items-center px-5 type-body text-secondary">
          {t("members.none")}
        </p>
      </Sheet>
    )
  const shown = filterMembers(sortMembers(items), query)
  const admins = shown.filter((m) => m.role === "admin")
  const others = shown.filter((m) => m.role !== "admin")
  return (
    <>
      {layout === "table" ? (
        <FilterField value={query} onChange={setQuery} label={t("members.filter")} />
      ) : null}
      {shown.length === 0 ? (
        <p className="type-body text-secondary">{t("members.noMatch")}</p>
      ) : null}
      <MemberGroup
        id="members-admins"
        title={t("members.admins")}
        about={t("members.adminsAbout")}
        members={admins}
        onOpen={onOpen}
      />
      <MemberGroup
        id="members-projects"
        title={t(projectRoles ? "members.inProjects" : "members.title")}
        about={projectRoles ? t("members.inProjectsAbout") : undefined}
        members={others}
        access
        onOpen={onOpen}
      />
    </>
  )
}

const MEMBERS_SHOWN = 20

function MemberGroup({
  id,
  title,
  about,
  members,
  access,
  onOpen,
}: {
  id: string
  title: string
  about?: string
  members: Member[]
  /** Each row says its own rights; an admin's are the group's. */
  access?: boolean
  onOpen: (open: Open) => void
}) {
  const t = useT()
  if (members.length === 0) return null
  return (
    <Section id={id} title={title} count={members.length} description={about}>
      <ColumnNames className="hidden md:grid md:grid-cols-member">
        <span>{t("members.column.name")}</span>
        <span>{access ? t("members.column.role") : null}</span>
        <span>{t("members.column.signIn")}</span>
        <span>{t("members.column.lastSignIn")}</span>
      </ColumnNames>
      <FoldedRows items={members} limit={MEMBERS_SHOWN} keyOf={(m) => m.username}>
        {(member) => <MemberRow member={member} access={access} onOpen={onOpen} />}
      </FoldedRows>
    </Section>
  )
}

/** Who can sign in, and who is one lost device away from being locked out. */
function MembersState({ items }: { items: Member[] }) {
  const t = useT()
  if (items.length === 0) return null
  const single = items.filter((m) => !m.disabled && signInWarning(m) === "single")
  return (
    <Collapsible>
      <PageState
        sentence={t("members.state", items.length, items.filter((m) => m.role === "admin").length)}
      >
        {single.length > 0 ? (
          <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
            {t("members.single", single.length)}
            <CollapsibleTrigger variant="disclosure">
              <CaretRightIcon aria-hidden="true" />
              {t("members.showWho")}
            </CollapsibleTrigger>
          </span>
        ) : null}
      </PageState>
      <CollapsibleContent>
        <p className="pt-1.5 type-body text-secondary">
          {t("common.list", single.map(memberName))}
        </p>
      </CollapsibleContent>
    </Collapsible>
  )
}

function SignInMethods({ member }: { member: Member }) {
  const t = useT()
  if (signInWarning(member) === "cannot")
    return (
      <Tooltip content={t("members.noSignInHint")}>
        <span className="inline-flex items-center gap-1 text-warn-strong">
          <ShieldWarningIcon aria-hidden="true" className="size-3.5" />
          {t("members.noSignIn")}
        </span>
      </Tooltip>
    )
  const methods = [
    ...(member.passkeys.length > 0 ? [t("members.passkeys", member.passkeys.length)] : []),
    ...member.linked.map((l) => l.provider),
    ...(member.password
      ? [t(member.password.secondFactor ? "members.passwordWithCode" : "members.password")]
      : []),
  ]
  const listed = t("common.list", methods)
  return (
    <span className="block truncate text-secondary" title={listed}>
      {methods.length > 2 ? t("members.signInMethods", signInMethods(member)) : listed}
    </span>
  )
}

function MemberRow({
  member,
  access: ownAccess,
  onOpen,
}: {
  member: Member
  access?: boolean
  onOpen: (open: Open) => void
}) {
  const t = useT()
  const accessLines = useAccessLines()
  const name = memberName(member)
  const access = member.disabled ? [t("members.disabled")] : ownAccess ? accessLines(member) : []
  return (
    <div className="relative grid grid-cols-invitation-phone items-center gap-x-6 gap-y-1 px-5 py-2.5 type-body hover:bg-v2-surface-hover md:grid-cols-member">
      <span className="flex min-w-0 items-center gap-3">
        <Avatar size="sm" shape="circle" name={name} />
        <span className="flex min-w-0 flex-col">
          <span className="flex min-w-0 items-baseline gap-1.5">
            <button
              type="button"
              onClick={() => onOpen({ kind: "details", member })}
              className="truncate text-left text-sm font-medium text-main outline-none after:absolute after:inset-0 focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-ring"
              title={name}
            >
              {name}
            </button>
            {member.you ? (
              <span className="shrink-0 type-meta text-secondary">{t("members.you")}</span>
            ) : null}
          </span>
          {name === member.username ? null : (
            <span className="truncate type-meta text-secondary" translate="no">
              {member.username}
            </span>
          )}
        </span>
      </span>
      <span className="flex min-w-0 flex-col text-secondary max-md:order-last max-md:col-span-2 max-md:pl-10 max-md:type-meta">
        {access.map((line) => (
          <span key={line} className="truncate" title={line}>
            {line}
          </span>
        ))}
      </span>
      <span className="min-w-0 max-md:order-last max-md:col-span-2 max-md:pl-10 max-md:type-meta">
        <SignInMethods member={member} />
      </span>
      <span className="text-secondary max-md:hidden">
        {member.lastSignInAt ? <Ago iso={member.lastSignInAt} /> : <span>—</span>}
      </span>
      <span className="relative z-1 -mr-2 flex justify-end">
        <MemberMenu member={member} onOpen={onOpen} />
      </span>
    </div>
  )
}

function MemberMenu({ member, onOpen }: { member: Member; onOpen: (open: Open) => void }) {
  const t = useT()
  const name = memberName(member)
  const manage = useManageGate()
  return (
    <Menu>
      <MenuTrigger
        render={<Button variant="ghost" size="icon-sm" aria-label={t("members.actions", name)} />}
      >
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end">
        {member.canChangeAccess ? (
          <GatedMenuItem gate={manage} onClick={() => onOpen({ kind: "access", member })}>
            <UserGearIcon aria-hidden="true" />
            {t("roles.change")}
          </GatedMenuItem>
        ) : null}
        <GatedMenuItem
          gate={member.you ? open : manage}
          onClick={() => onOpen({ kind: "link", member, reset: false })}
        >
          <LinkSimpleIcon aria-hidden="true" />
          {t("members.newLink")}
        </GatedMenuItem>
        {member.you ? null : (
          <GatedMenuItem
            gate={manage}
            onClick={() => onOpen({ kind: "link", member, reset: true })}
          >
            <ArrowCounterClockwiseIcon aria-hidden="true" />
            {t("members.reset")}
          </GatedMenuItem>
        )}
        {member.canRemove ? (
          <GatedMenuItem gate={manage} onClick={() => onOpen({ kind: "remove", member })}>
            <TrashIcon aria-hidden="true" />
            {t("members.remove")}
          </GatedMenuItem>
        ) : null}
      </MenuContent>
    </Menu>
  )
}

/** One member: their passkeys and linked accounts, and what can be done about them. */
function MemberPanel({
  member,
  onOpen,
  onClose,
}: {
  member: Member
  onOpen: (open: Open) => void
  onClose: () => void
}) {
  const t = useT()
  const manage = useManageGate()
  const accessLines = useAccessLines()
  const title = useProjectTitle()
  const name = memberName(member)
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent variant="panel">
        <div className="flex items-center gap-3 border-b px-6 py-3">
          <Avatar size="sm" shape="circle" name={name} />
          <div className="flex min-w-0 flex-1 flex-col">
            <DialogTitle>{name}</DialogTitle>
            <span className="truncate font-mono text-xs text-muted-foreground" translate="no">
              zeabur:{member.username}
            </span>
          </div>
          <DialogClose
            render={
              <Button
                variant="ghost"
                size="icon-sm"
                className="-mr-1"
                aria-label={t("common.close")}
              />
            }
          >
            <XIcon aria-hidden="true" />
          </DialogClose>
        </div>
        <div className="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto px-6 py-4">
          <dl className="grid grid-cols-pairs gap-x-4 gap-y-2 text-sm">
            <dt className="text-muted-foreground">{t("account.role")}</dt>
            <dd className="flex min-w-0 flex-col">
              {accessLines(member).map((line) => (
                <span key={line}>{line}</span>
              ))}
              {member.disabled ? <span>{t("members.disabled")}</span> : null}
            </dd>
            <dt className="text-muted-foreground">{t("members.column.lastSignIn")}</dt>
            <dd>{member.lastSignInAt ? <Ago iso={member.lastSignInAt} /> : "—"}</dd>
            <dt className="text-muted-foreground">{t("members.sessions")}</dt>
            <dd className="tabular-nums">{member.sessions}</dd>
          </dl>
          {member.projects && member.projects.length > 0 ? (
            <section className="flex flex-col gap-3">
              <h3 className="text-sm font-medium">
                {t("roles.projectsHeading")}{" "}
                <span className="font-normal text-muted-foreground tabular-nums">
                  {member.projects.length}
                </span>
              </h3>
              <ul className="max-h-64 divide-y divide-main overflow-y-auto rounded-lg border border-main text-sm">
                {member.projects.map((grant) => (
                  <li key={grant.project} className="flex items-center gap-3 px-3 py-2">
                    <span className="flex min-w-0 flex-1">
                      <ProjectLabel name={grant.project} title={title(grant.project)} />
                    </span>
                    <span className="text-muted-foreground">{t(`roles.${grant.role}`)}</span>
                  </li>
                ))}
              </ul>
            </section>
          ) : null}
          <section className="flex flex-col gap-3">
            <h3 className="text-sm font-medium">{t("account.passkeys")}</h3>
            {needsBackup(member) && member.you ? (
              <p className="text-sm text-warn-strong">{t("account.backup")}</p>
            ) : null}
            <PasskeyList member={member} own={member.you} />
          </section>
          <section className="flex flex-col gap-3">
            <h3 className="text-sm font-medium">{t("account.linked")}</h3>
            <LinkedList member={member} own={member.you} />
          </section>
        </div>
        <div className="flex flex-wrap items-center gap-2 border-t px-6 py-3">
          {member.canChangeAccess ? (
            <GateTip gate={manage}>
              <Button
                size="sm"
                variant="outline"
                onClick={() => onOpen({ kind: "access", member })}
              >
                <UserGearIcon aria-hidden="true" data-icon="inline-start" />
                {t("roles.change")}
              </Button>
            </GateTip>
          ) : null}
          <GateTip gate={member.you ? open : manage}>
            <Button
              size="sm"
              variant="outline"
              onClick={() => onOpen({ kind: "link", member, reset: false })}
            >
              <LinkSimpleIcon aria-hidden="true" data-icon="inline-start" />
              {t("members.newLink")}
            </Button>
          </GateTip>
          {member.you ? null : (
            <GateTip gate={manage}>
              <Button
                size="sm"
                variant="outline"
                onClick={() => onOpen({ kind: "link", member, reset: true })}
              >
                {t("members.reset")}
              </Button>
            </GateTip>
          )}
          {member.canRemove ? (
            <span className="ml-auto">
              <GateTip gate={manage}>
                <Button
                  size="sm"
                  variant="secondary-destructive"
                  onClick={() => onOpen({ kind: "remove", member })}
                >
                  {t("members.remove")}
                </Button>
              </GateTip>
            </span>
          ) : null}
        </div>
      </DialogContent>
    </Dialog>
  )
}

function RemoveMember({ member, onClose }: { member: Member; onClose: () => void }) {
  const t = useT()
  const name = memberName(member)
  return (
    <MemberPlan
      title={t("remove.title", name)}
      change={{ op: "remove", username: member.username }}
      consequence={t("remove.consequence", name)}
      lines={[t("remove.stays", `zeabur:${member.username}`)]}
      action={t("remove.action", name)}
      destructive
      onClose={onClose}
      onApplied={() => {
        toast.success(t("remove.done", name))
        onClose()
      }}
    />
  )
}

/** Links made and not yet used, soonest to expire first. */
function Pending({ invitations }: { invitations: Schemas.MembersView["invitations"] }) {
  const t = useT()
  const { locale } = useI18n()
  const unread = unreadError(invitations)
  const pending = pendingInvitations(listItems(invitations) ?? [], Date.now())
  const revoke = useMutation({
    mutationFn: revokeInvitation,
    onSuccess: () => {
      toast.success(t("members.revoked"))
      refreshMembers()
    },
  })
  if (unread)
    return (
      <Section id="members-pending" title={t("members.pending")}>
        <div className="px-5 py-3">
          <UnreadList error={unread} />
        </div>
      </Section>
    )
  if (pending.length === 0) return null
  return (
    <Section id="members-pending" title={t("members.pending")} count={pending.length}>
      <ul className="divide-y divide-v2-border">
        {pending.map((invitation) => (
          <li
            key={invitation.name}
            className="grid grid-cols-invitation-phone items-center gap-x-6 gap-y-0.5 px-5 py-2.5 type-body md:grid-cols-member"
          >
            <span className="truncate text-sm font-medium text-main" translate="no">
              {invitation.username}
            </span>
            <span className="text-muted-foreground max-md:col-start-1 max-md:row-start-2">
              {invitation.newMember ? t("members.pendingNew") : t("members.pendingAdds")}
              <span className="block type-meta md:hidden">
                {t("members.expires", formatAgo(invitation.expiresAt, locale))}
              </span>
            </span>
            <span className="text-muted-foreground max-md:hidden md:col-span-2">
              <Tooltip content={formatTime(invitation.expiresAt, locale)}>
                <time dateTime={invitation.expiresAt}>
                  {t("members.expires", formatAgo(invitation.expiresAt, locale))}
                </time>
              </Tooltip>
            </span>
            <Button
              size="xs"
              variant="outline"
              className="justify-self-end max-md:row-span-2 max-md:col-start-2 max-md:row-start-1"
              loading={revoke.isPending && revoke.variables === invitation.name}
              onClick={() => revoke.mutate(invitation.name)}
            >
              {t("members.revoke")}
            </Button>
          </li>
        ))}
      </ul>
      {revoke.isError ? (
        <div className="px-5 py-3">
          <Problem error={revoke.error} />
        </div>
      ) : null}
    </Section>
  )
}
