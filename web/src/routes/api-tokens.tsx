import { tableHeadVariants, tableHeaderVariants } from "@zeabur-oss/design-system/variants/table"
import { Card } from "@zeabur-oss/design-system/components/card"
import { FoldedRows } from "@/components/folded"
import { useState } from "react"
import KeyIcon from "~icons/ph/key"

import type { Schemas } from "@/api/client"
import { EmptyPage } from "@/components/empty-page"
import { gateOf, GateTip } from "@/components/gate"
import { useAccessLines } from "@/components/members/access"
import { MembersFrame } from "@/components/members/page"
import { CreateTokenDrawer } from "@/components/members/token-create"
import { TokenDrawer } from "@/components/members/token-drawer"
import { TokenRow } from "@/components/members/token-row"
import { UnreadList } from "@/components/refused"
import { useT } from "@/i18n"
import { listItems, unreadError } from "@/lib/status"
import { sortTokens, type ApiToken } from "@/model/api-tokens"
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
            <Button onClick={() => setOpen("new")}>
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
  const rights = useAccessLines()
  const unread = unreadError(data.apiTokens)
  const tokens = sortTokens(listItems(data.apiTokens) ?? [])
  const manage = gateOf("changeApiTokens", data.canManageTokens, "cluster").open
  return (
    <section aria-label={t("apiTokens.title")} className="flex flex-col gap-3">
      <p className="type-body text-secondary">
        {t(data.projectRoles ? "apiTokens.about" : "apiTokens.noProjectRoles")}
      </p>
      {unread ? (
        <UnreadList error={unread} />
      ) : tokens.length === 0 ? (
        <EmptyPage icon={KeyIcon} title={t("apiTokens.none")} />
      ) : (
        <Card>
          <div
            className={tableHeaderVariants({
              className: tableHeadVariants({
                className: "hidden items-center gap-x-4 md:grid md:grid-cols-person",
              }),
            })}
          >
            <span>{t("apiTokens.name")}</span>
            <span>{t("members.column.rights")}</span>
            <span>{t("apiTokens.column.expiry")}</span>
          </div>
          <FoldedRows items={tokens} limit={TOKENS_SHOWN} keyOf={(token) => token.name}>
            {(token) => (
              <li>
                <TokenRow
                  token={token}
                  rights={rights({ role: "member", projects: token.projects })}
                  manage={manage}
                  onOpen={() => onOpen(token)}
                />
              </li>
            )}
          </FoldedRows>
        </Card>
      )}
    </section>
  )
}
