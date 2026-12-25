import { useState } from "react"
import KeyIcon from "~icons/ph/key"

import type { Schemas } from "@/api/client"
import { gateOf, GateTip } from "@/components/gate"
import { useAccessLines } from "@/components/members/access"
import { MembersFrame, RowAction, RowFrame, RowName } from "@/components/members/page"
import { CreateTokenDrawer } from "@/components/members/token-create"
import { TokenDrawer } from "@/components/members/token-drawer"
import { TokenExpiry } from "@/components/members/token-parts"
import { UnreadList } from "@/components/refused"
import { ColumnNames, FoldedRows, Sheet } from "@/components/section"
import { useT } from "@/i18n"
import { listItems, unreadError } from "@/lib/status"
import { expired, sortTokens, type ApiToken } from "@/model/api-tokens"
import { Button } from "@zeabur-oss/design-system/components/button"

type Open = "new" | ApiToken

/** The API tokens: machine accounts for scripts and CI, with roles like a member's. */
export function ApiTokensPage() {
  const t = useT()
  const [open, setOpen] = useState<Open>()
  return (
    <MembersFrame
      tab="tokens"
      what={t("refused.see", t("apiTokens.title"))}
      action={(data) =>
        data.projectRoles ? (
          <GateTip gate={gateOf("changeApiTokens", data.canManageTokens, "cluster")}>
            <Button size="sm" onClick={() => setOpen("new")}>
              <KeyIcon aria-hidden="true" data-icon="inline-start" />
              {t("apiTokens.create")}
            </Button>
          </GateTip>
        ) : undefined
      }
    >
      {(data) => (
        <>
          <TokenList data={data} onOpen={setOpen} />
          {open ? <Opened open={open} data={data} onClose={() => setOpen(undefined)} /> : null}
        </>
      )}
    </MembersFrame>
  )
}

function Opened({
  open,
  data,
  onClose,
}: {
  open: Open
  data: Schemas.MembersView
  onClose: () => void
}) {
  if (open === "new") return <CreateTokenDrawer onClose={onClose} />
  // A token opened before a change is shown as the list now has it.
  const token = listItems(data.apiTokens)?.find((item) => item.name === open.name) ?? open
  return (
    <TokenDrawer
      token={token}
      projectRoles={data.projectRoles}
      manage={gateOf("changeApiTokens", data.canManageTokens, "cluster")}
      onClose={onClose}
    />
  )
}

const TOKENS_SHOWN = 20

function TokenList({
  data,
  onOpen,
}: {
  data: Schemas.MembersView
  onOpen: (token: ApiToken) => void
}) {
  const t = useT()
  const unread = unreadError(data.apiTokens)
  const tokens = sortTokens(listItems(data.apiTokens) ?? [])
  const manage = gateOf("changeApiTokens", data.canManageTokens, "cluster").open
  return (
    <section aria-label={t("apiTokens.title")} className="flex flex-col gap-3">
      <p className="type-body text-secondary">
        {t(data.projectRoles ? "apiTokens.about" : "apiTokens.noProjectRoles")}
      </p>
      <Sheet>
        {unread ? (
          <div className="px-5 py-3">
            <UnreadList error={unread} />
          </div>
        ) : tokens.length === 0 ? (
          <p className="flex min-h-11 items-center px-5 type-body text-secondary">
            {t("apiTokens.none")}
          </p>
        ) : (
          <>
            <ColumnNames className="hidden gap-x-4 md:grid md:grid-cols-person">
              <span>{t("apiTokens.name")}</span>
              <span>{t("members.column.rights")}</span>
              <span>{t("apiTokens.column.expiry")}</span>
            </ColumnNames>
            <FoldedRows items={tokens} limit={TOKENS_SHOWN} keyOf={(token) => token.name}>
              {(token) => <TokenRow token={token} manage={manage} onOpen={() => onOpen(token)} />}
            </FoldedRows>
          </>
        )}
      </Sheet>
    </section>
  )
}

function TokenRow({
  token,
  manage,
  onOpen,
}: {
  token: ApiToken
  manage: boolean
  onOpen: () => void
}) {
  const t = useT()
  const lines = useAccessLines()({ role: "member", projects: token.projects })
  return (
    <RowFrame
      who={
        <RowName
          icon={
            <span className="flex w-7 shrink-0 justify-center text-secondary">
              <KeyIcon aria-hidden="true" className="size-4" />
            </span>
          }
          name={token.name}
          sub={token.createdBy ? t("apiTokens.by", token.createdBy) : undefined}
          onOpen={onOpen}
        />
      }
      rights={lines}
      state={<TokenExpiry token={token} />}
      action={
        manage && expired(token.expiresAt, Date.now()) ? (
          <Button
            size="xs"
            variant="outline"
            className="relative z-1"
            aria-label={t("apiTokens.renewTitle", token.name)}
            onClick={onOpen}
          >
            {t("apiTokens.renew")}
          </Button>
        ) : (
          <RowAction>{t(manage ? "members.edit" : "members.view")}</RowAction>
        )
      }
    />
  )
}
