import { useQuery } from "@tanstack/react-query"
import { useState } from "react"
import { toast } from "sonner"
import DotsThreeIcon from "~icons/ph/dots-three"
import KeyIcon from "~icons/ph/key"
import UserGearIcon from "~icons/ph/user-gear"

import type { Schemas } from "@/api/client"
import { publicAddressesQuery } from "@/api/queries"
import { CopyField } from "@/components/copy-field"
import { Command } from "@/components/bits"
import { DocsLink } from "@/components/docs-link"
import { FormField, TrimmedInput } from "@/components/form-field"
import { GatedMenuItem, GateTip } from "@/components/gate"
import {
  ProjectPicker,
  ReviewFrame,
  useAccessLines,
  useRoleLine,
  type Chosen,
} from "@/components/members/access"
import { Frame } from "@/components/members/frame"
import { MemberPlan } from "@/components/members/member-plan"
import { YamlBlock } from "@/components/yaml"
import { Section } from "@/components/section"
import { UnreadList } from "@/components/refused"
import { listItems, unreadError } from "@/lib/status"
import { useI18n, useT } from "@/i18n"
import { formatAgo, formatTime } from "@/lib/format"
import { cn } from "@/lib/utils"
import { DEFAULT_LIFETIME, expired, LIFETIMES, validName } from "@/model/api-tokens"
import { chosenOf, grantsOf } from "@/model/members"
import type { Gate } from "@/components/gate"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { Select } from "@zeabur-oss/design-system/components/select"

type Token = Schemas.ApiTokenView
type Issued = Schemas.IssuedTokenView

const DOCS = "reference/api-tokens"

type Open =
  | { step: "create" }
  | { step: "access"; token: Token }
  | { step: "renew"; token: Token }
  | { step: "delete"; token: Token }
  | { step: "shown"; issued: Issued }

/** The API tokens: machine accounts for scripts and CI, with roles like a member's. */
export function ApiTokenList({
  tokens: listed,
  projectRoles,
  manage,
}: {
  tokens: Schemas.MembersView["apiTokens"]
  projectRoles: boolean
  manage: Gate
}) {
  const t = useT()
  const [open, setOpen] = useState<Open>()
  const close = () => setOpen(undefined)
  const unread = unreadError(listed)
  const tokens = listItems(listed) ?? []
  return (
    <Section
      id="api-tokens"
      title={t("apiTokens.title")}
      count={tokens.length || undefined}
      description={t(projectRoles ? "apiTokens.about" : "apiTokens.noProjectRoles")}
      action={
        projectRoles ? (
          <GateTip gate={manage}>
            <Button size="sm" variant="outline" onClick={() => setOpen({ step: "create" })}>
              <KeyIcon aria-hidden="true" data-icon="inline-start" />
              {t("apiTokens.create")}
            </Button>
          </GateTip>
        ) : undefined
      }
    >
      {unread ? (
        <div className="px-5 py-3">
          <UnreadList error={unread} />
        </div>
      ) : tokens.length === 0 ? (
        <p className="flex min-h-11 items-center px-5 py-2.5 type-body text-secondary">
          {t("apiTokens.none")}
        </p>
      ) : (
        <ul className="divide-y divide-v2-border">
          {tokens.map((token) => (
            <TokenRow
              key={token.name}
              token={token}
              manage={manage}
              projectRoles={projectRoles}
              onOpen={(step) => setOpen({ step, token })}
            />
          ))}
        </ul>
      )}
      {open ? <Opened open={open} onOpen={setOpen} onClose={close} /> : null}
    </Section>
  )
}

function accessOf(token: Token): { role: Schemas.MemberRole; projects: Schemas.ProjectGrant[] } {
  return { role: "member", projects: token.projects }
}

function TokenRow({
  token,
  manage,
  projectRoles,
  onOpen,
}: {
  token: Token
  manage: Gate
  projectRoles: boolean
  onOpen: (step: "access" | "renew" | "delete") => void
}) {
  const t = useT()
  const { locale } = useI18n()
  const accessLines = useAccessLines()
  const access = accessLines(accessOf(token))
  const late = token.expiresAt ? expired(token.expiresAt, Date.now()) : false
  const when = token.expiresAt
    ? late
      ? t("apiTokens.expired", formatTime(token.expiresAt, locale))
      : t("members.expires", formatAgo(token.expiresAt, locale))
    : ""
  const exact = token.expiresAt ? formatTime(token.expiresAt, locale) : undefined
  const whenTone = late ? "text-warn-strong" : "text-secondary"
  const by = token.createdBy ? t("apiTokens.by", token.createdBy) : ""
  return (
    <li className="grid grid-cols-invitation-phone items-center gap-x-6 px-5 py-2.5 type-body md:grid-cols-member">
      <span className="flex min-w-0 items-center gap-3">
        <span className="flex size-6 shrink-0 items-center justify-center rounded-full bg-muted text-secondary">
          <KeyIcon aria-hidden="true" className="size-3.5" />
        </span>
        <span className="flex min-w-0 flex-col">
          <span
            className="truncate text-sm font-medium text-main"
            translate="no"
            title={token.name}
          >
            {token.name}
          </span>
          <span className="truncate type-meta text-secondary max-md:hidden">{by}</span>
          <span
            className="truncate type-meta text-secondary md:hidden"
            title={t("common.list", access)}
          >
            {t("common.list", access)}
          </span>
          <span className={cn("truncate type-meta md:hidden", whenTone)}>{when}</span>
        </span>
      </span>
      <span className="flex min-w-0 flex-col text-secondary max-md:hidden">
        {access.map((line) => (
          <span key={line} className="truncate" title={line}>
            {line}
          </span>
        ))}
      </span>
      <span className={cn("max-md:hidden md:col-span-2", whenTone)} title={exact}>
        {when}
      </span>
      <span className="-mr-2 flex justify-end">
        <Menu>
          <MenuTrigger
            render={
              <Button variant="ghost" size="icon-sm" aria-label={t("apiTokens.more", token.name)} />
            }
          >
            <DotsThreeIcon aria-hidden="true" />
          </MenuTrigger>
          <MenuContent align="end">
            {projectRoles ? (
              <GatedMenuItem gate={manage} onClick={() => onOpen("access")}>
                <UserGearIcon aria-hidden="true" />
                {t("roles.change")}
              </GatedMenuItem>
            ) : null}
            <GatedMenuItem gate={manage} onClick={() => onOpen("renew")}>
              <KeyIcon aria-hidden="true" />
              {t("apiTokens.renew")}
            </GatedMenuItem>
            <GatedMenuItem gate={manage} onClick={() => onOpen("delete")}>
              {t("apiTokens.delete")}
            </GatedMenuItem>
          </MenuContent>
        </Menu>
      </span>
    </li>
  )
}

/** The dialog that is open: a form, its plan, or the token just issued. */
function Opened({
  open,
  onOpen,
  onClose,
}: {
  open: Open
  onOpen: (open: Open) => void
  onClose: () => void
}) {
  const t = useT()
  switch (open.step) {
    case "create":
      return (
        <CreateDialog onClose={onClose} onIssued={(issued) => onOpen({ step: "shown", issued })} />
      )
    case "access":
      return <TokenAccess token={open.token} onClose={onClose} />
    case "renew":
      return (
        <RenewDialog
          name={open.token.name}
          onClose={onClose}
          onIssued={(issued) => onOpen({ step: "shown", issued })}
        />
      )
    case "delete":
      return (
        <MemberPlan
          title={t("apiTokens.deleteTitle", open.token.name)}
          change={{ op: "deleteToken", name: open.token.name }}
          consequence={t("apiTokens.plan.revokes")}
          lines={[t("apiTokens.plan.delete", open.token.name)]}
          action={t("apiTokens.delete")}
          destructive
          onClose={onClose}
          onApplied={() => {
            toast.success(t("apiTokens.deleted", open.token.name))
            onClose()
          }}
        />
      )
    case "shown":
      return <TokenShown issued={open.issued} onClose={onClose} />
  }
}

/** What a token's access comes to, in the plan's words. */
function useAccessSentence(): (name: string, chosen: Chosen) => string {
  const t = useT()
  const roleLine = useRoleLine()
  return (name, chosen) =>
    chosen.size === 0
      ? t("apiTokens.plan.noRole", name)
      : t("members.plan.gets", name, roleLine(grantsOf(chosen)))
}

function TokenProjects({
  chosen,
  onChosen,
  held,
}: {
  chosen: Chosen
  onChosen: (chosen: Chosen) => void
  held?: string[]
}) {
  const t = useT()
  return (
    <fieldset className="flex min-w-0 flex-col gap-2">
      <legend className="mb-1 text-sm font-medium">{t("apiTokens.projects")}</legend>
      <p className="type-meta text-muted-foreground">{t("apiTokens.projectsHint")}</p>
      <ProjectPicker
        chosen={chosen}
        onChosen={onChosen}
        held={held ?? []}
        none={t("apiTokens.noneChosen")}
      />
    </fieldset>
  )
}

function Lifetime({ value, onChange }: { value: number; onChange: (seconds: number) => void }) {
  const t = useT()
  return (
    <FormField label={t("apiTokens.lifetime")} hint={t("apiTokens.lifetimeHint")}>
      <Select
        size="sm"
        className="w-full"
        items={LIFETIMES.map((seconds) => ({
          value: String(seconds),
          label: t("apiTokens.lasts", seconds),
        }))}
        value={String(value)}
        onValueChange={(next) => onChange(Number(next))}
      />
    </FormField>
  )
}

interface Wanted {
  name: string
  chosen: Chosen
  seconds: number
}

function CreateDialog({
  onClose,
  onIssued,
}: {
  onClose: () => void
  onIssued: (issued: Issued) => void
}) {
  const t = useT()
  const [name, setName] = useState("")
  const [chosen, setChosen] = useState<Chosen>(new Map())
  const [seconds, setSeconds] = useState(DEFAULT_LIFETIME)
  const [tried, setTried] = useState(false)
  const [reviewing, setReviewing] = useState(false)
  const badName = !validName(name)
  if (reviewing)
    return (
      <CreatePlan
        wanted={{ name, chosen, seconds }}
        onBack={() => setReviewing(false)}
        onClose={onClose}
        onIssued={onIssued}
      />
    )
  return (
    <ReviewFrame
      title={t("apiTokens.createTitle")}
      onClose={onClose}
      onReview={() => {
        setTried(true)
        if (!badName) setReviewing(true)
      }}
    >
      <FormField
        label={t("apiTokens.name")}
        hint={t("apiTokens.nameHint")}
        errors={tried && badName ? [t("apiTokens.nameProblem")] : []}
      >
        <TrimmedInput
          size="sm"
          value={name}
          autoComplete="off"
          spellCheck={false}
          placeholder="github-actions"
          onValue={setName}
        />
      </FormField>
      <TokenProjects chosen={chosen} onChosen={setChosen} />
      <Lifetime value={seconds} onChange={setSeconds} />
    </ReviewFrame>
  )
}

function CreatePlan({
  wanted: { name, chosen, seconds },
  onBack,
  onClose,
  onIssued,
}: {
  wanted: Wanted
  onBack: () => void
  onClose: () => void
  onIssued: (issued: Issued) => void
}) {
  const t = useT()
  const sentence = useAccessSentence()
  const projects = grantsOf(chosen)
  return (
    <MemberPlan
      title={t("apiTokens.createTitle")}
      change={{ op: "createToken", name, projects, expirationSeconds: seconds }}
      lines={[sentence(name, chosen), t("apiTokens.plan.lasts", t("apiTokens.lasts", seconds))]}
      action={t("apiTokens.create")}
      onBack={onBack}
      onClose={onClose}
      onApplied={(applied) => (applied.issued ? onIssued(applied.issued) : onClose())}
    />
  )
}

function TokenAccess({ token, onClose }: { token: Token; onClose: () => void }) {
  const t = useT()
  const sentence = useAccessSentence()
  const [chosen, setChosen] = useState<Chosen>(() => chosenOf(token))
  const [reviewing, setReviewing] = useState(false)
  if (reviewing)
    return (
      <MemberPlan
        title={t("roles.title", token.name)}
        change={{
          op: "tokenAccess",
          name: token.name,
          projects: grantsOf(chosen),
        }}
        lines={[sentence(token.name, chosen)]}
        action={t("roles.save")}
        onBack={() => setReviewing(false)}
        onClose={onClose}
        onApplied={() => {
          toast.success(t("roles.saved", token.name))
          onClose()
        }}
      />
    )
  return (
    <ReviewFrame
      title={t("roles.title", token.name)}
      onClose={onClose}
      onReview={() => setReviewing(true)}
    >
      <TokenProjects
        chosen={chosen}
        onChosen={setChosen}
        held={token.projects.map((p) => p.project)}
      />
    </ReviewFrame>
  )
}

function RenewDialog({
  name,
  onClose,
  onIssued,
}: {
  name: string
  onClose: () => void
  onIssued: (issued: Issued) => void
}) {
  const t = useT()
  const [seconds, setSeconds] = useState(DEFAULT_LIFETIME)
  const [reviewing, setReviewing] = useState(false)
  if (reviewing)
    return (
      <MemberPlan
        title={t("apiTokens.renewTitle", name)}
        change={{ op: "renewToken", name, expirationSeconds: seconds }}
        lines={[
          t("apiTokens.plan.renew", name),
          t("apiTokens.plan.lasts", t("apiTokens.lasts", seconds)),
        ]}
        action={t("apiTokens.renew")}
        onBack={() => setReviewing(false)}
        onClose={onClose}
        onApplied={(applied) => (applied.issued ? onIssued(applied.issued) : onClose())}
      />
    )
  return (
    <Frame
      title={t("apiTokens.renewTitle", name)}
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("plan.cancel")}
          </Button>
          <Button size="sm" onClick={() => setReviewing(true)}>
            {t("create.review")}
          </Button>
        </>
      }
    >
      <p>{t("apiTokens.renewAbout")}</p>
      <Lifetime value={seconds} onChange={setSeconds} />
    </Frame>
  )
}

/** The token, once: copy it now, with the CA and a kubeconfig that has the address when the
 * cluster's admin set it, else needs it. */
function TokenShown({ issued, onClose }: { issued: Issued; onClose: () => void }) {
  const t = useT()
  const { locale } = useI18n()
  const apiServer = useQuery(publicAddressesQuery).data?.apiServer
  return (
    <Frame
      title={t("apiTokens.shownTitle", issued.name)}
      wide
      onClose={onClose}
      footer={
        <Button size="sm" onClick={onClose}>
          {t("link.done")}
        </Button>
      }
    >
      <p>{t("apiTokens.shown.lead")}</p>
      <CopyField value={issued.token} label={t("apiTokens.shown.copy")} />
      <p className="text-muted-foreground">
        {t("common.sentences", [
          t("apiTokens.expires", formatTime(issued.expiresAt, locale)),
          issued.recorded ? undefined : t("apiTokens.shown.notRecorded"),
        ])}
      </p>
      <DocsLink page={DOCS}>{t("apiTokens.docs")}</DocsLink>
      <h3 className="mt-2 text-sm font-medium">{t("apiTokens.shown.kubeconfig")}</h3>
      {apiServer ? null : (
        <p className="text-muted-foreground">{t("apiTokens.shown.kubeconfigHint")}</p>
      )}
      <YamlBlock yaml={issued.kubeconfig} label={t("apiTokens.shown.kubeconfig")} />
      {issued.ca ? (
        <>
          <h3 className="mt-2 text-sm font-medium">{t("apiTokens.shown.ca")}</h3>
          <Command text={issued.ca} />
        </>
      ) : null}
    </Frame>
  )
}
