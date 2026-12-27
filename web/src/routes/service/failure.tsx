// What is known of a failure while nothing tells why: what changed before it began, and what was
// looked at.
import { useQuery } from "@tanstack/react-query"

import type { Schemas } from "@/api/client"
import { logHistoryQuery, serviceFailureQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { StatusDot } from "@/components/status"
import { useSentence, useT } from "@/i18n"
import { isNotInstalled, unreadError } from "@/lib/status"
import { topicOf } from "@/model/failure"
import { versionsOf } from "@/model/project-changes"
import type { Service } from "@/model/service"
import { writerOf } from "@/routes/project/side"

import { Card } from "@zeabur-oss/design-system/components/card"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Section } from "@zeabur-oss/design-system/components/section"

type Failure = Schemas.ServiceFailure

/** What is known of the failure, asked for only while its cause is not. */
export function useFailure(project: string, service: Service, unknown: boolean) {
  const { data, isPending } = useQuery({
    ...serviceFailureQuery(project, service.kind, service.name),
    enabled: unknown,
  })
  return { failure: unknown ? data : undefined, pending: unknown && isPending }
}

export function useChangeWords() {
  const t = useT()
  const write = useSentence()
  return (change: Schemas.ChangeBefore) => t("common.changes", change.changed.map(write))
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
      <Section level={3} title={t("failure.changes")}>
        <Card>
          <ul>
            {failure.justBefore === "nothing" ? (
              <ListRow title={t("failure.nothingBefore")} />
            ) : null}
            {failure.changes.map((change) => {
              const who = writerOf(t, change.writer)
              return (
                <ListRow
                  key={`${change.at}/${change.object?.name ?? ""}`}
                  title={words(change)}
                  description={
                    <span className="flex flex-col gap-0.5">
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
          </ul>
        </Card>
      </Section>
      <Section level={3} title={t("failure.checks")}>
        <Card>
          <ul>
            {failure.checks.map((check) => (
              <ListRow
                key={check.message.key}
                leading={<StatusDot health={check.outcome === "fine" ? "ok" : "idle"} />}
                title={t(`failure.topic.${topicOf(check)}`)}
                description={write(check.message)}
              />
            ))}
            {isNotInstalled(unreadError(history.data?.lines)) ? (
              <ListRow
                leading={<StatusDot health="idle" />}
                title={t("failure.topic.history")}
                description={t("failure.historyOff")}
              />
            ) : null}
          </ul>
        </Card>
      </Section>
    </>
  )
}
