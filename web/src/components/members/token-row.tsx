import KeyIcon from "~icons/ph/key"

import { RowAction, RowFrame, RowName } from "@/components/members/page"
import { TokenExpiry } from "@/components/members/token-parts"
import { useT } from "@/i18n"
import { expired, type ApiToken } from "@/model/api-tokens"
import { Button } from "@zeabur-oss/design-system/components/button"

/** A token in a table: its name, `rights` as the table says them, and when it ends. */
export function TokenRow({
  token,
  rights,
  manage,
  onOpen,
}: {
  token: ApiToken
  rights: string[]
  manage: boolean
  onOpen: () => void
}) {
  const t = useT()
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
      rights={rights}
      state={<TokenExpiry token={token} short />}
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
