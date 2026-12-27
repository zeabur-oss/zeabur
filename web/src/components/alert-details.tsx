import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Card, CardBody } from "@zeabur-oss/design-system/components/card"
import { Section } from "@zeabur-oss/design-system/components/section"
import { FoldedRows } from "@/components/folded"
import { Fact, Facts } from "@zeabur-oss/design-system/components/facts"
// What Falco saw, in full: one alert, or every alert of a pod that has no service and so no page.
import { useQuery } from "@tanstack/react-query"

import { projectAlertsQuery } from "@/api/queries"
import { Ago } from "@/components/bits"
import { EmptyLine } from "@/components/empty-page"
import { Behavior } from "@/components/findings"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"

import { StatusDot } from "@/components/status"
import { useT } from "@/i18n"
import { alertsOfPod, type Alert } from "@/model/alerts"
import { behaviorHealth } from "@/model/findings"
import { Drawer } from "@zeabur-oss/design-system/components/drawer"

export const alertKey = ({ origin }: Alert) => `${origin.name}/${origin.fieldPath ?? ""}`

export function AlertDrawer({ alert, onClose }: { alert: Alert; onClose: () => void }) {
  const t = useT()
  return (
    <Drawer
      open
      onOpenChange={(open) => (open ? undefined : onClose())}
      title={<Behavior rule={alert.rule} />}
      closeLabel={t("common.close")}
    >
      <div className="flex flex-col gap-6">
        <Card>
          <AlertFacts alert={alert} />
        </Card>
        <Section id="alert-output" title={t("alerts.output")}>
          <Card>
            <CardBody>
              <Output text={alert.output} />
            </CardBody>
          </Card>
        </Section>
      </div>
    </Drawer>
  )
}

export function PodAlertsDrawer({
  project,
  pod,
  onClose,
}: {
  project: string
  pod: string
  onClose: () => void
}) {
  const t = useT()
  const { data, error } = useQuery(projectAlertsQuery(project))
  const failed = data ? data.error : error
  const alerts = alertsOfPod(data?.items ?? [], pod)
  return (
    <Drawer
      open
      onOpenChange={(open) => (open ? undefined : onClose())}
      title={t("findings.suspicious")}
      closeLabel={t("common.close")}
    >
      {failed ? (
        <Problem error={failed} />
      ) : data ? (
        <Card>
          {alerts.length === 0 ? <EmptyLine>{t("findings.none")}</EmptyLine> : null}
          <FoldedRows items={alerts} limit={5} keyOf={alertKey}>
            {(alert) => (
              <ListRow
                leading={<StatusDot health={behaviorHealth(alert.severity)} />}
                title={
                  <h3>
                    <Behavior rule={alert.rule} />
                  </h3>
                }
                description={
                  <>
                    <AlertFacts alert={alert} />
                    <p className="mt-3 type-body text-secondary">{t("alerts.output")}</p>
                    <Output text={alert.output} />
                  </>
                }
              />
            )}
          </FoldedRows>
        </Card>
      ) : (
        <LoadingRows label={t("common.loading")} rows={4} />
      )}
    </Drawer>
  )
}

function AlertFacts({ alert }: { alert: Alert }) {
  const t = useT()
  const { rule, pod, container, command, user, count, happenedAt } = alert
  const code = (text: string) => (
    <span className="type-mono break-all" translate="no">
      {text}
    </span>
  )
  return (
    <Facts>
      {command ? <Fact label={t("findings.command")}>{code(command)}</Fact> : null}
      <Fact label={t("findings.lastTime")}>
        <span>
          <Ago iso={happenedAt} />
          {count > 1 ? t("findings.times", count) : null}
        </span>
      </Fact>
      {pod ? <Fact label={t("findings.replica")}>{code(pod)}</Fact> : null}
      {container ? <Fact label={t("findings.container")}>{code(container)}</Fact> : null}
      {user ? <Fact label={t("findings.user")}>{code(user)}</Fact> : null}
      <Fact label={t("findings.rule")}>
        <span lang="en" translate="no">
          {rule}
        </span>
      </Fact>
    </Facts>
  )
}

const Output = ({ text }: { text: string }) => (
  <p className="type-mono break-words" lang="en" translate="no">
    {" "}
    {text}
  </p>
)
