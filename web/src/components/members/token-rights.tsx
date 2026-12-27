// Where a token can do more or less than its roles in Zeabur say, as the cluster answers it.
import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"

import { isStatus, isUnread } from "@/api/client"
import { tokenRightsQuery } from "@/api/members"
import { bounded } from "@/components/plan/groups"
import { Problem } from "@/components/problem"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { rightsLines, type TokenPlace } from "@/model/api-tokens"

/** Nothing while the rights agree with the roles. */
export function TokenRights({ name }: { name: string }) {
  const t = useT()
  const query = useQuery(tokenRightsQuery(name))
  if (isUnread(query))
    return isStatus(query.error, 403) ? (
      <p className="text-sm text-secondary">{t("tokenRights.unread")}</p>
    ) : (
      <Problem error={query.error} />
    )
  const { data } = query
  if (!data) return null
  if (data.places.length === 0 && data.notChecked === 0) return null
  return (
    <section aria-label={t("tokenRights.title")} className="flex flex-col gap-3 text-sm">
      {data.places.length > 0 ? (
        <ul className="flex flex-col gap-3">
          {rightsLines(data.places).map(({ names, place }) => (
            <Line key={names[0] ?? ""} names={names} place={place} />
          ))}
        </ul>
      ) : null}
      {data.notChecked > 0 ? (
        <p className="text-secondary">{t("tokenRights.notChecked", data.notChecked)}</p>
      ) : null}
    </section>
  )
}

function Line({ names, place }: { names: string[]; place: TokenPlace }) {
  const t = useT()
  const where = names.length > 0 ? bounded(t, names).text : t("tokenRights.cluster")
  const acts = (list: TokenPlace["more"]) => list.map((act) => t(`tokenRights.${act}`))
  const outside = place.outside.map(({ kind, name }) => `${kind} ${name}`)
  const groups = place.groups.map(({ kind, name }) => `${kind} ${name}`)
  const from = outside.length > 0 ? "outside" : "changed"
  return (
    <li className="flex items-start gap-2">
      <span className="flex h-5 shrink-0 items-center">
        <StatusDot health="warn" />
      </span>
      <div className="flex min-w-0 flex-col gap-0.5">
        {place.more.length > 0 ? (
          <Said>{t(`tokenRights.more.${from}`, acts(place.more), where)}</Said>
        ) : outside.length > 0 ? (
          <Said>{t("tokenRights.other", where)}</Said>
        ) : null}
        {place.missing.length > 0 ? (
          <Said>{t("tokenRights.missing", acts(place.missing), where)}</Said>
        ) : null}
        {outside.length > 0 ? (
          <span className="break-words text-secondary" translate="no">
            {bounded(t, outside).text}
          </span>
        ) : null}
        {groups.length > 0 ? (
          <span className="break-words text-secondary">
            {t("tokenRights.groups", bounded(t, groups).text)}
          </span>
        ) : null}
      </div>
    </li>
  )
}

const Said = ({ children }: { children: ReactNode }) => (
  <p className="text-pretty text-warn-strong">{children}</p>
)
