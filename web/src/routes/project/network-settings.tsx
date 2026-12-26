import { useQuery } from "@tanstack/react-query"
import { useState } from "react"

import { isUnread, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { projectsQuery } from "@/api/queries"
import { useGates } from "@/components/gate"
import { useDeploy } from "@/components/plan/deploy"
import { bounded } from "@/components/plan/groups"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import {
  oneChangeEach,
  otherPolicies,
  reachEdit,
  reachOf,
  type ReachChoice,
  type ReachEdit,
} from "@/model/project-reach"
import { Card, CardRow } from "@zeabur-oss/design-system/components/card"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

/** Who can connect, in one sentence. */
export const reachText = (t: Translate, { closed, from }: ReachChoice): string => {
  if (!closed) return t("projectSettings.reachAll")
  return from.length > 0
    ? t("projectSettings.reachSome", bounded(t, from).text)
    : t("projectSettings.reachNone")
}

/** The changes of an edit, as the server builds them. */
async function changesOf(project: string, { isolate, remove, allow }: ReachEdit) {
  const drafts = await Promise.all([
    ...remove.map((policy) => zeabur.getDisallowChanges(project, { policy })),
    ...(isolate ? [zeabur.getIsolationChanges(project)] : []),
    ...allow.map((from) => zeabur.getAllowChanges(project, { from })),
  ])
  return oneChangeEach(drafts.flatMap((draft) => draft.changes))
}

/** Which other projects may connect to this one. */
export function ReachDrawer({
  project,
  reach,
  onClose,
}: {
  project: string
  reach: Schemas.NetworkPolicyReachability
  onClose: () => void
}) {
  const t = useT()
  const gate = useGates(project)("changeNetworkPolicies")
  const [choice, setChoice] = useState<ReachChoice>(() => reachOf(reach))
  const [failure, setFailure] = useState<unknown>()
  const { deploy, deploying, refusal, dialog } = useDeploy(project, onClose)
  const title = t("projectSettings.reach")
  const others = otherPolicies(reach)
  const save = async () => {
    if (deploying || !gate.open) return
    setFailure(undefined)
    try {
      const changes = await changesOf(project, reachEdit(reach, choice))
      if (changes.length === 0) return onClose()
      await deploy({
        title: t("title.reach", project),
        changes,
        summary: {
          lines: [reachText(t, choice)],
          action: t("projectSettings.save"),
          rows: [{ title: t("reach.someHint"), hint: t("reach.noRestart") }],
        },
      })
    } catch (error) {
      setFailure(error)
    }
  }
  return (
    <FormDrawer
      title={title}
      onClose={onClose}
      footer={
        <ReviewFooter
          note={t("reach.noRestart")}
          onCancel={onClose}
          onReview={() => void save()}
          disabled={deploying}
          gate={gate}
          label={t("projectSettings.save")}
        />
      }
    >
      <ReviewForm onReview={() => void save()}>
        <RadioGroup
          aria-label={title}
          value={choice.closed ? "some" : "all"}
          onValueChange={(value) => setChoice({ ...choice, closed: value === "some" })}
          disabled={!gate.open}
        >
          <RadioOption value="all" label={t("reach.all")} description={t("reach.allHint")} />
          <RadioOption value="some" label={t("reach.some")} description={t("reach.someHint")} />
        </RadioGroup>
        {choice.closed ? (
          <AllowedProjects
            project={project}
            now={reachOf(reach).from}
            from={choice.from}
            disabled={!gate.open}
            onChange={(from) => setChoice({ closed: true, from })}
          />
        ) : null}
        {others.length > 0 ? (
          <p className="text-xs text-secondary">
            {t("reach.others", others.length, bounded(t, others).text)}
          </p>
        ) : null}
        {refusal ? <Problem problem={refusal} /> : null}
        {failure ? <Problem error={failure} /> : null}
      </ReviewForm>
      {dialog}
    </FormDrawer>
  )
}

function AllowedProjects({
  project,
  now,
  from,
  disabled,
  onChange,
}: {
  project: string
  /** Those let in now, which can be namespaces that are not projects. */
  now: string[]
  from: string[]
  disabled: boolean
  onChange: (from: string[]) => void
}) {
  const t = useT()
  const projects = useQuery(projectsQuery)
  const others = (projects.data?.items ?? []).filter(
    (p) => p.adopted && !p.system && p.name !== project,
  )
  const names = [...new Set([...others.map((p) => p.name), ...now])].toSorted()
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="mb-2 type-body font-medium text-main">{t("reach.allowed")}</legend>
      {names.length > 0 ? (
        <Card>
          {names.map((name) => (
            <CardRow
              key={name}
              label={
                <label
                  className="after:absolute after:inset-0"
                  translate="no"
                  htmlFor={`reach-${name}`}
                >
                  {name}
                </label>
              }
              className="relative"
            >
              <Checkbox
                id={`reach-${name}`}
                aria-label={name}
                checked={from.includes(name)}
                disabled={disabled}
                onCheckedChange={(on) =>
                  onChange(on === true ? [...from, name] : from.filter((n) => n !== name))
                }
              />
            </CardRow>
          ))}
        </Card>
      ) : null}
      {isUnread(projects) ? (
        <Problem error={projects.error} />
      ) : names.length === 0 || from.length === 0 ? (
        <p className="text-xs text-secondary">
          {t(names.length === 0 ? "reach.noOthers" : "reach.noneTicked")}
        </p>
      ) : null}
    </fieldset>
  )
}
