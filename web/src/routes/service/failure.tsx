// What a failing service's Overview says while nothing tells why: what changed before it began, and
// what was looked at.
import { useQuery } from "@tanstack/react-query"
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { logHistoryQuery, serviceFailureQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { LineButton } from "@/components/overview-card"
import { StatusDot } from "@/components/status"
import { useSentence, useT } from "@/i18n"
import { isNotInstalled, unreadError } from "@/lib/status"
import { minutesBefore, topicOf } from "@/model/failure"
import { versionsOf } from "@/model/project-changes"
import type { Service } from "@/model/service"
import { writerOf } from "@/routes/project/side"
import { Card, CardRow } from "@zeabur-oss/design-system/components/card"

type Failure = Schemas.ServiceFailure

/** What is known of the failure, asked for only while its cause is not. */
export function useFailure(project: string, service: Service, unknown: boolean) {
  const { data, isPending } = useQuery({
    ...serviceFailureQuery(project, service.kind, service.name),
    enabled: unknown,
  })
  return { failure: unknown ? data : undefined, pending: unknown && isPending }
}

function useChangeWords() {
  const t = useT()
  const write = useSentence()
  return (change: Schemas.ChangeBefore) => change.changed.map(write).join(t("common.sep"))
}

/** The change shortly before the failure, or that there was none. */
export function JustBefore({ failure, onOpen }: { failure: Failure; onOpen: () => void }) {
  const t = useT()
  const words = useChangeWords()
  const [newest] = failure.changes
  if (failure.justBefore === "nothing")
    return <p className="mt-3 first:mt-0 text-sm text-secondary">{t("failure.nothingBefore")}</p>
  if (failure.justBefore !== "changed" || !newest || !failure.since) return null
  return (
    <div className="mt-3 first:mt-0">
      <LineButton onClick={onOpen}>
        <StatusDot health="warn" />
        <span className="min-w-0 font-medium break-words">
          {t("failure.justBefore", words(newest), minutesBefore(newest.at, failure.since))}
        </span>
      </LineButton>
    </div>
  )
}

/** The changes before the failure and the checks, for the diagnosis beside the page. */
export function FailureFacts({
  project,
  service,
  failure,
}: {
  project: string
  service: Service
  failure: Failure
}) {
  const t = useT()
  const write = useSentence()
  const words = useChangeWords()
  const history = useQuery(
    logHistoryQuery(project, service.kind, service.name, { range: "1h" }, undefined),
  )
  return (
    <>
      <Facts title={t("failure.changes")}>
        {failure.justBefore === "nothing" ? <CardRow label={t("failure.nothingBefore")} /> : null}
        {failure.changes.map((change) => {
          const who = writerOf(t, change.writer)
          return (
            <CardRow
              key={`${change.at}/${change.object?.name ?? ""}`}
              label={words(change)}
              description={
                <span className="flex flex-col">
                  {(change.images ?? []).map((image) => (
                    <span key={image.before} className="type-mono break-all" translate="no">
                      {versionsOf(image).join(" → ")}
                    </span>
                  ))}
                  <span>
                    <Ago iso={change.at} />
                    {who ? `${t("common.sep")}${who}` : null}
                  </span>
                </span>
              }
            />
          )
        })}
      </Facts>
      <Facts title={t("failure.checks")}>
        {failure.checks.map((check) => (
          <CardRow
            key={check.message.key}
            label={
              <Topic health={check.outcome === "fine" ? "ok" : "idle"}>
                {t(`failure.topic.${topicOf(check)}`)}
              </Topic>
            }
            description={<span className="block pl-4">{write(check.message)}</span>}
          />
        ))}
        {isNotInstalled(unreadError(history.data?.lines)) ? (
          <CardRow
            label={<Topic health="idle">{t("failure.topic.history")}</Topic>}
            description={<span className="block pl-4">{t("failure.historyOff")}</span>}
          />
        ) : null}
      </Facts>
    </>
  )
}

function Topic({ health, children }: { health: "ok" | "idle"; children: string }) {
  return (
    <span className="flex items-center gap-2">
      <StatusDot health={health} />
      {children}
    </span>
  )
}

function Facts({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section aria-label={title} className="flex flex-col gap-3">
      <h3 className="type-body font-medium text-main">{title}</h3>
      <Card variant="list">
        <div className="divide-y divide-v2-border">{children}</div>
      </Card>
    </section>
  )
}
