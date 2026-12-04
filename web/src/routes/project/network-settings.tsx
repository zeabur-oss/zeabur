import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import type { Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { projectQuery, projectsQuery } from "@/api/queries"
import { Problem } from "@/components/problem"
import { GateTip, useGates } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { useT } from "@/i18n"
import type { Gate } from "@/components/gate"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card, CardRow, SectionLabel } from "@zeabur-oss/design-system/components/card"
import { Select } from "@zeabur-oss/design-system/components/select"

type Ask = (title: string, changes: Promise<Schemas.IsolationChanges>) => void
type Allowed = Schemas.NetworkPolicyAllowedNamespace

/** Whether other projects can reach this one, and the projects let in. */
export function NetworkSettings({ project }: { project: string }) {
  const t = useT()
  const reach = useQuery(projectQuery(project)).data?.extensions?.networkPolicy
  const planner = usePlanner(project)
  const gate = useGates(project)("changeNetworkPolicies")
  const [failure, setFailure] = useState<unknown>(undefined)
  /** Plans the changes the server builds. */
  const ask: Ask = (title, request) => {
    setFailure(undefined)
    void request.then(({ changes }) => planner.plan({ title, changes })).catch(setFailure)
  }
  if (!reach) return null
  return (
    <section id="network">
      <SectionLabel>{t("network.title")}</SectionLabel>
      <Card variant="list">
        <CardRow
          label={t("network.isolation")}
          description={reach.projectPolicy ? t("network.isolated") : t("network.open")}
        >
          {reach.projectPolicy ? null : (
            <GateTip gate={gate}>
              <Button
                variant="outline"
                size="sm"
                onClick={() =>
                  ask(t("fix.isolateProject", project), zeabur.getIsolationChanges(project))
                }
              >
                {t("network.isolate")}
              </Button>
            </GateTip>
          )}
        </CardRow>
        {reach.projectPolicy ? (
          <AllowedProjects
            project={project}
            allowed={reach.allowedNamespaces}
            gate={gate}
            ask={ask}
          />
        ) : null}
      </Card>
      {failure ? <Problem error={failure} /> : null}
      {planner.dialog}
    </section>
  )
}

function AllowedProjects({
  project,
  allowed,
  gate,
  ask,
}: {
  project: string
  allowed: Allowed[]
  gate: Gate
  ask: Ask
}) {
  const t = useT()
  const projects = useQuery(projectsQuery).data?.items ?? []
  const choices = projects
    .filter((p) => p.adopted && !p.system && p.name !== project)
    .map((p) => p.name)
    .filter((name) => !allowed.some((a) => a.namespace === name))
  return (
    <>
      {allowed.map((a) => (
        <CardRow
          key={a.policy}
          label={<span translate="no">{a.namespace}</span>}
          description={t("network.allowedHint", a.policy)}
        >
          <GateTip gate={gate}>
            <Button
              variant="ghost"
              size="sm"
              onClick={() =>
                ask(
                  t("network.disallowTitle", a.namespace, project),
                  zeabur.getDisallowChanges(project, { policy: a.policy }),
                )
              }
            >
              {t("network.disallow")}
            </Button>
          </GateTip>
        </CardRow>
      ))}
      <CardRow
        label={t("network.allow")}
        description={choices.length > 0 ? t("network.allowHint") : t("network.noOthers")}
        className="max-sm:items-stretch"
      >
        {choices.length > 0 ? (
          <AllowPicker project={project} choices={choices} gate={gate} ask={ask} />
        ) : null}
      </CardRow>
    </>
  )
}

function AllowPicker({
  project,
  choices,
  gate,
  ask,
}: {
  project: string
  choices: string[]
  gate: Gate
  ask: Ask
}) {
  const t = useT()
  const [chosen, setChosen] = useState("")
  const pick = choices.includes(chosen) ? chosen : (choices[0] ?? "")
  return (
    <span className="flex min-w-0 items-center gap-2">
      <Select
        size="sm"
        value={pick}
        onValueChange={setChosen}
        aria-label={t("network.allow")}
        translate="no"
        className="min-w-0 sm:w-48"
        items={choices.map((name) => ({ value: name, label: name }))}
      />
      <GateTip gate={gate}>
        <Button
          variant="outline"
          size="sm"
          onClick={() =>
            ask(
              t("network.allowTitle", pick, project),
              zeabur.getAllowChanges(project, { from: pick }),
            )
          }
        >
          {t("network.allowAction")}
        </Button>
      </GateTip>
    </span>
  )
}
