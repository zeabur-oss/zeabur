import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import DotsThreeIcon from "~icons/ph/dots-three"
import EyeSlashIcon from "~icons/ph/eye-slash"
import WarningIcon from "~icons/ph/warning"

import type { Schemas } from "@/api/client"
import { projectGapsQuery } from "@/api/queries"
import { AttentionRow } from "@/components/attention-row"
import { OpenComponentButton } from "@/components/component-installs"
import { Citations } from "@/components/citations"
import { OtherWay, SetDrawer } from "@/components/gap-settings"
import { useDeploy } from "@/components/plan/deploy"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { usePlanner } from "@/components/plan/planner"
import { StoreFenceDialog } from "@/components/store-fence"
import { useSentence, useT } from "@/i18n"
import { yamlLink } from "@/lib/place"
import { useOutside } from "@/lib/project-name"
import { fixOf } from "@/model/fixes"
import {
  onlyRequests,
  rowsOf,
  skipChange,
  stepOf,
  warningsAbout,
  type Step,
  type SuggestionRow,
} from "@/model/suggestions"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

const outline = buttonVariants({ variant: "outline", size: "sm" })

/** What a row says: what is wrong, and what can happen. */
export function useRowText() {
  const t = useT()
  return (row: SuggestionRow): { title: string; why: string } => {
    const { rule, names, noun } = row
    const who = t("gap.who", names, noun)
    const [title, why] = onlyRequests(row)
      ? [t("gap.title.requests", who, names.length), t("gap.why.requests")]
      : [t(`gap.title.${rule}`, who, names.length), t(`gap.why.${rule}`)]
    // The title has the count alone when there are many.
    return { title, why: names.length > 2 ? t("gap.names", t("common.list", names), why) : why }
  }
}

interface RowProps {
  row: SuggestionRow
  project: string
  document?: Schemas.Project
  /** Whether the person may change the project; without it the row only says what is missing. */
  editable: boolean
  /** Set when it is a problem of now. */
  health?: "warn"
  /** Skips it; a problem of now can't be skipped. */
  skip?: Skip
}

/** One suggestion with every service it is about, its button and the menu that skips it. */
export function GapRow({ row, project, document, editable, health, skip }: RowProps) {
  const { title, why } = useRowText()(row)
  return (
    <AttentionRow health={health} title={title} detail={why}>
      {editable ? (
        <div className="flex items-center gap-2">
          <RowButton row={row} title={title} project={project} document={document} />
          {skip ? <SkipMenu row={row} title={title} skip={skip} /> : null}
        </div>
      ) : null}
    </AttentionRow>
  )
}

interface ButtonProps {
  row: SuggestionRow
  title: string
  project: string
  document?: Schemas.Project
}

function RowButton(props: ButtonProps) {
  const t = useT()
  const step = stepOf(props.row, props.document, t)
  switch (step.as) {
    case "none":
      return null
    case "backups":
      return (
        <Link
          to="/projects/$project/data"
          params={{ project: props.project }}
          search={{ tab: "backups" }}
          className={outline}
        >
          {t("gap.setUpBackups")}
        </Link>
      )
    case "open":
      return (
        <Link {...step.form.link} className={outline}>
          {t(step.form.label)}
        </Link>
      )
    case "install":
      return (
        <OpenComponentButton id={step.component} className={outline}>
          {t("gap.install")}
        </OpenComponentButton>
      )
    case "plan":
      return <PlanButton step={step} project={props.project} />
    case "set":
      return <SetButton step={step} {...props} />
    case "look":
      return <LookButton {...props} />
  }
}

function PlanButton({ step, project }: { step: Extract<Step, { as: "plan" }>; project: string }) {
  const t = useT()
  const planner = usePlanner(project)
  return (
    <>
      <Button
        variant="outline"
        size="sm"
        onClick={() => planner.plan({ ...step.ask, via: "suggestion" })}
      >
        {t(planWords[step.type] ?? "gap.do.look")}
      </Button>
      {planner.dialog}
    </>
  )
}

function SetButton({ step, row, document }: ButtonProps & { step: Extract<Step, { as: "set" }> }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const requests = onlyRequests(row)
  return (
    <>
      <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
        {t(requests ? "gap.do.requests" : `gap.do.${step.type}`)}
      </Button>
      {open && document ? (
        <SetDrawer
          step={step}
          requests={requests}
          project={document}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </>
  )
}

function LookButton({ row, ...props }: ButtonProps) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
        {t("gap.do.look")}
      </Button>
      {open ? <LookDrawer {...props} gaps={row.gaps} onClose={() => setOpen(false)} /> : null}
    </>
  )
}

const planWords: Partial<
  Record<
    Schemas.Fix["type"],
    "gap.do.createPolicies" | "gap.do.warnRestricted" | "gap.do.allowConnection"
  >
> = {
  createPolicies: "gap.do.createPolicies",
  warnRestricted: "gap.do.warnRestricted",
  allowConnection: "gap.do.allowConnection",
}

function SkipMenu({ row, title, skip }: { row: SuggestionRow; title: string; skip: Skip }) {
  const t = useT()
  return (
    <Menu>
      <MenuTrigger
        render={
          <Button
            variant="ghost"
            size="icon-sm"
            disabled={skip.busy}
            aria-label={t("gap.actionsFor", title)}
          />
        }
      >
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end">
        <MenuItem onClick={() => skip.change(row, t("gap.skipTitle", title), true)}>
          <EyeSlashIcon aria-hidden="true" />
          {t("gap.skip")}
        </MenuItem>
      </MenuContent>
    </Menu>
  )
}

/** Skips a row for everyone in the project, or brings it back. The page shows `refusal` and
 * `dialog`. */
export function useSkip(project: string) {
  const { deploy, deploying, refusal, dialog } = useDeploy(project, () => undefined)
  return {
    busy: deploying,
    refusal,
    dialog,
    change: (row: SuggestionRow, title: string, skipped: boolean) =>
      void deploy({ title, changes: [skipChange(row, skipped)] }),
  }
}

type Skip = Pick<ReturnType<typeof useSkip>, "busy" | "change">

/** A suggestion that was skipped, with the way back. */
export function SkippedRow({
  row,
  editable,
  skip,
}: Pick<RowProps, "row" | "editable"> & { skip: Skip }) {
  const t = useT()
  const { title } = useRowText()(row)
  return (
    <li className="flex items-center gap-x-4 px-4 py-3">
      <span className="min-w-0 flex-1 wrap-anywhere text-secondary">{title}</span>
      {editable ? (
        <Button
          variant="ghost"
          size="sm"
          disabled={skip.busy}
          onClick={() => skip.change(row, t("gap.restoreTitle", title), false)}
        >
          {t("gap.restore")}
        </Button>
      ) : null}
    </li>
  )
}

/** What was found, for a person to decide: each finding in full, its source, and its ways out. */
function LookDrawer({
  title,
  gaps,
  project,
  document,
  onClose,
}: {
  title: string
  gaps: Schemas.Gap[]
  project: string
  document?: Schemas.Project
  onClose: () => void
}) {
  const t = useT()
  const [first] = gaps
  if (!first) return null
  const alone = gaps.length === 1
  return (
    <FormDrawer
      title={title}
      onClose={onClose}
      footer={
        <div className="flex items-center justify-end gap-2">
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("common.close")}
          </Button>
          {alone ? <Ways gap={first} project={project} document={document} primary /> : null}
        </div>
      }
    >
      {alone ? (
        <Finding gap={first} />
      ) : (
        <Card variant="list">
          {gaps.map((gap) => (
            <div key={gapKey(gap)} className="flex flex-col items-start gap-3 px-4 py-3">
              <Finding gap={gap} />
              <div className="flex flex-wrap gap-2">
                <Ways gap={gap} project={project} document={document} />
              </div>
            </div>
          ))}
        </Card>
      )}
    </FormDrawer>
  )
}

const gapKey = (gap: Schemas.Gap) =>
  `${gap.subject.kind}/${gap.subject.name}/${gap.message.key}/${JSON.stringify(gap.message.params)}`

function Finding({ gap }: { gap: Schemas.Gap }) {
  const write = useSentence()
  return (
    <div className="flex flex-col items-start gap-1.5">
      <p className="type-body text-pretty text-secondary">{write(gap.message)}</p>
      <OtherWay fix={gap.fix} />
      <Citations gap={gap} />
    </div>
  )
}

/** How a person can act on one finding: its change or its form, and the object's YAML. */
function Ways({
  gap,
  project,
  document,
  primary = false,
}: {
  gap: Schemas.Gap
  project: string
  document?: Schemas.Project
  /** In a drawer's footer, where the last button is the main one. */
  primary?: boolean
}) {
  const t = useT()
  const planner = usePlanner(project)
  const { ask, form } = fixOf(gap, document, t)
  const main = buttonVariants({ variant: primary ? "default" : "outline", size: "sm" })
  const elsewhere = gap.fix.type === "editInTool" || gap.fix.type === "recreateJob"
  const yaml = elsewhere ? undefined : yamlLink(project, gap.subject)
  return (
    <>
      {yaml ? (
        <Link {...yaml} className={outline}>
          {t("gap.editYaml")}
        </Link>
      ) : null}
      {ask ? (
        <Button
          variant={primary ? "default" : "outline"}
          size="sm"
          onClick={() => planner.plan({ ...ask, via: "suggestion" })}
        >
          {t(planWords[gap.fix.type] ?? "gap.do.look")}
        </Button>
      ) : form ? (
        <Link {...form.link} className={main}>
          {t(form.label)}
        </Link>
      ) : null}
      {planner.dialog}
    </>
  )
}

/** The cluster's suggestions, which an administrator acts on. */
export function ClusterGaps({ gaps }: { gaps: Schemas.ListedGap[] }) {
  return (
    <ul className="divide-y divide-v2-border">
      {rowsOf(gaps).map((row) => (
        <ClusterGapRow key={row.rule} row={row} />
      ))}
    </ul>
  )
}

function ClusterGapRow({ row }: { row: SuggestionRow }) {
  const t = useT()
  const { title, why } = useRowText()(row)
  const [open, setOpen] = useState<string | true>()
  const close = () => setOpen(undefined)
  const [{ fix }] = row.gaps as [Schemas.ListedGap]
  let button: ReactNode = (
    <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
      {t("gap.do.look")}
    </Button>
  )
  // A store's policy plans through its own endpoint, one store at a time.
  if (fix.type === "fenceStore" && row.gaps.length === 1)
    button = (
      <Button variant="outline" size="sm" onClick={() => setOpen(fix.store)}>
        {t("gap.do.createPolicies")}
      </Button>
    )
  if (fix.type === "installComponent")
    button = (
      <OpenComponentButton id={fix.component} className={outline}>
        {t("gap.install")}
      </OpenComponentButton>
    )
  return (
    <AttentionRow title={title} detail={why}>
      {button}
      {open === true ? (
        <ClusterLook title={title} gaps={row.gaps} onClose={close} onFence={setOpen} />
      ) : null}
      {typeof open === "string" ? <StoreFenceDialog name={open} onClose={close} /> : null}
    </AttentionRow>
  )
}

function ClusterLook({
  title,
  gaps,
  onClose,
  onFence,
}: {
  title: string
  gaps: Schemas.Gap[]
  onClose: () => void
  onFence: (store: string) => void
}) {
  const t = useT()
  return (
    <FormDrawer
      title={title}
      onClose={onClose}
      footer={
        <div className="flex justify-end">
          <Button variant="outline" size="sm" onClick={onClose}>
            {t("common.close")}
          </Button>
        </div>
      }
    >
      <Card variant="list">
        {gaps.map((gap) => {
          const { fix } = gap
          return (
            <div key={gapKey(gap)} className="flex flex-col items-start gap-3 px-4 py-3">
              <Finding gap={gap} />
              {fix.type === "fenceStore" ? (
                <Button variant="outline" size="sm" onClick={() => onFence(fix.store)}>
                  {t("gap.do.createPolicies")}
                </Button>
              ) : gap.subject.kind === "Namespace" ? (
                <Link
                  to="/projects/$project/suggestions"
                  params={{ project: gap.subject.name }}
                  className={outline}
                >
                  {t("project.viewSuggestions")}
                </Link>
              ) : null}
            </div>
          )
        })}
      </Card>
    </FormDrawer>
  )
}

/** A warning mark on a map node's corner; it opens the suggestions about that node. */
export function NodeWarnings({
  project,
  object,
}: {
  project: string
  object: { kind: string; name: string }
}) {
  const t = useT()
  const outside = useOutside(project)
  const gaps = useQuery(projectGapsQuery(project)).data?.items ?? []
  // Another tool made what is in a namespace outside Zeabur, so nothing is suggested there.
  const warnings = outside ? [] : warningsAbout(gaps, object)
  if (warnings.length === 0) return null
  const label = t("gap.nodeWarnings", warnings.length)
  return (
    <Tooltip content={label}>
      <Link
        to="/projects/$project/suggestions"
        params={{ project }}
        search={{ service: `${object.kind}/${object.name}` }}
        aria-label={label}
        className="absolute -top-2 -right-2 z-2 flex size-6 items-center justify-center rounded-full border border-warn/40 bg-card text-warn shadow-xs hover:bg-warn-soft"
      >
        <WarningIcon aria-hidden="true" className="size-3.5" />
      </Link>
    </Tooltip>
  )
}
