// What a token can do now, as the cluster answers it, and which of it was given outside Zeabur.
import { useQuery } from "@tanstack/react-query"

import { isStatus } from "@/api/client"
import { tokenRightsQuery } from "@/api/members"
import { LoadingRows } from "@/components/page"
import { bounded } from "@/components/plan/groups"
import { Problem } from "@/components/problem"
import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { rightsLines, type TokenPlace } from "@/model/api-tokens"

/** Nothing for a person who may not ask the cluster what others can do. */
export function TokenRights({ name }: { name: string }) {
  const t = useT()
  const { data, error } = useQuery(tokenRightsQuery(name))
  if (isStatus(error, 403)) return null
  return (
    <section aria-labelledby="token-rights" className="flex flex-col gap-3 text-sm">
      <h3 id="token-rights" className="font-medium">
        {t("tokenRights.title")}
      </h3>
      {data ? (
        <>
          {data.places.length === 0 ? (
            <p className="text-secondary">{t("tokenRights.nothing")}</p>
          ) : (
            <ul className="flex flex-col gap-3">
              {rightsLines(data.places).map(({ names, place }) => (
                <Line key={names[0] ?? ""} names={names} place={place} />
              ))}
            </ul>
          )}
          {data.notChecked > 0 ? (
            <p className="text-secondary">{t("tokenRights.notChecked", data.notChecked)}</p>
          ) : null}
        </>
      ) : error ? (
        <Problem error={error} />
      ) : (
        <LoadingRows label={t("common.loading")} rows={2} />
      )}
    </section>
  )
}

function Line({ names, place }: { names: string[]; place: TokenPlace }) {
  const t = useT()
  const outside = place.outside.map(({ kind, name }) => `${kind} ${name}`)
  return (
    <li className="flex flex-col gap-0.5">
      <span className="text-main" translate={names.length > 0 ? "no" : undefined}>
        {names.length > 0 ? bounded(t, names).text : t("tokenRights.cluster")}
      </span>
      <span className="text-pretty text-secondary">
        {place.can.length > 0
          ? t(
              "tokenRights.can",
              place.can.map((act) => t(`tokenRights.${act}`)),
            )
          : t("tokenRights.other")}
      </span>
      {outside.length > 0 ? (
        <span className="flex items-start gap-2 text-warn-strong">
          <span className="flex h-5 shrink-0 items-center">
            <StatusDot health="warn" />
          </span>
          <span className="min-w-0 break-words">
            {t("tokenRights.outside", bounded(t, outside).text)}
          </span>
        </span>
      ) : null}
    </li>
  )
}
