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
import { BuildPermissionsDialog } from "@/components/build-permissions"
import { Citations } from "@/components/citations"
import { useDeploy } from "@/components/plan/deploy"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { usePlanner } from "@/components/plan/planner"
import { StoreFenceDialog } from "@/components/store-fence"
import { useSentence, useT, type Translate } from "@/i18n"
import { yamlLink } from "@/lib/place"
import { useOutside } from "@/lib/project-name"
import { connectionsForm, fixForm, type FixForm } from "@/model/fixes"
import { useClusterAdmin } from "@/components/gate"
import { rowsOf, skipChange, stepOf, warningsAbout, type SuggestionRow } from "@/model/suggestions"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"

const outline = buttonVariants({ variant: "outline", size: "sm" })

type Rule = Schemas.GapRule
type Unexplained = Extract<Rule, "no-network-policy" | "project-without-network-policy">

/** The title says everything about connections, and the button leads to their setting. */
const explained = (rule: Rule): rule is Exclude<Rule, Unexplained> =>
  rule !== "no-network-policy" && rule !== "project-without-network-policy"

/** The rules whose one gap says the title itself. */
type OwnTitle = "longhorn-copies" | "traefik-replicas" | "builds-permission"

const hasOwnTitle = (rule: Rule): rule is OwnTitle =>
  rule === "longhorn-copies" || rule === "traefik-replicas" || rule === "builds-permission"

function ownDetail(t: Translate, rule: OwnTitle, message: Schemas.Gap["message"]) {
  if (rule === "builds-permission") {
    // The title names a single project.
    const names = message.params?.projects?.split(", ") ?? []
    return names.length > 1 ? t("common.list", names) : undefined
  }
  return rule === "longhorn-copies" && message.params?.current === "2"
    ? t("gap.twoCopies")
    : t(`gap.why.${rule}`)
}

/** What a row says: what is wrong, and what can happen. */
export function useRowText() {
  const write = useSentence()
  const t = useT()
  return (row: SuggestionRow): { title: string; why?: string } => {
    const { rule, names, noun } = row
    if (hasOwnTitle(rule)) {
      const [gap] = row.gaps as [Schemas.ListedGap]
      return { title: write(gap.message), why: ownDetail(t, rule, gap.message) }
    }
    const who = t("gap.who", names, noun)
    const why = explained(rule) ? t(`gap.why.${rule}`) : undefined
    // The title has the count alone when there are many.
    const all = names.length > 2 ? t("common.list", names) : undefined
    return {
      title: t(`gap.title.${rule}`, who, names.length),
      why: all && why ? t("gap.names", all, why) : (all ?? why),
    }
  }
}

interface RowProps {
  row: SuggestionRow
  project: string
  /** Whether the person may change the project; without it they only read what was found. */
  editable: boolean
  /** Set when it is a problem of now. */
  health?: "warn"
  /** Skips it; a problem of now can't be skipped. */
  skip?: Skip
}

/** One suggestion with every service it is about, its button and the menu that skips it. */
export function GapRow({ row, project, editable, health, skip }: RowProps) {
  const { title, why } = useRowText()(row)
  return (
    <AttentionRow health={health} title={title} detail={why}>
      {editable ? (
        <div className="flex items-center gap-2">
          <RowButton row={row} title={title} project={project} />
          {skip ? <SkipMenu row={row} title={title} skip={skip} /> : null}
        </div>
      ) : stepOf(row, project).as === "look" ? (
        <LookButton row={row} title={title} project={project} readOnly />
      ) : null}
    </AttentionRow>
  )
}

interface ButtonProps {
  row: SuggestionRow
  title: string
  project: string
}

function RowButton(props: ButtonProps) {
  const t = useT()
  const step = stepOf(props.row, props.project)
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
      return <FormLink form={step.form} />
    case "install":
      return (
        <OpenComponentButton id={step.component} className={outline}>
          {t("gap.install")}
        </OpenComponentButton>
      )
    case "warn":
      return <WarnButton project={props.project} />
    case "finish":
      return <FinishButton build={step.build} project={props.project} />
    case "look":
      return <LookButton {...props} />
  }
}

function FormLink({ form, primary = false }: { form: FixForm; primary?: boolean }) {
  const t = useT()
  return (
    <Link
      {...form.link}
      className={buttonVariants({ variant: primary ? "default" : "outline", size: "sm" })}
    >
      {t(form.label)}
    </Link>
  )
}

function WarnButton({ project }: { project: string }) {
  const t = useT()
  const planner = usePlanner(project)
  return (
    <>
      <Button
        variant="outline"
        size="sm"
        onClick={() =>
          planner.plan({
            title: t("fix.warnRestricted", project),
            changes: [{ op: "warnRestricted" }],
            via: "suggestion",
          })
        }
      >
        {t("gap.turnOn")}
      </Button>
      {planner.dialog}
    </>
  )
}

const buildResource = { group: "builder.zeabur.com", version: "v1alpha1", resource: "builds" }

function FinishButton({ build, project }: { build: string; project: string }) {
  const t = useT()
  const planner = usePlanner(project)
  return (
    <>
      <Button
        variant="outline"
        size="sm"
        onClick={() =>
          planner.plan({
            title: t("title.delete", "Build", build),
            changes: [{ op: "delete", resource: buildResource, name: build }],
            via: "suggestion",
          })
        }
      >
        {t("gap.finishDeletion")}
      </Button>
      {planner.dialog}
    </>
  )
}

function LookButton({ row, ...props }: ButtonProps & { readOnly?: boolean }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
        {t("gap.look")}
      </Button>
      {open ? <LookDrawer {...props} gaps={row.gaps} onClose={() => setOpen(false)} /> : null}
    </>
  )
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
  readOnly = false,
  onClose,
}: {
  title: string
  gaps: Schemas.Gap[]
  project: string
  /** The person may read the findings and not act on them. */
  readOnly?: boolean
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
          {alone && !readOnly ? <Ways gap={first} project={project} primary /> : null}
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
              {readOnly ? null : (
                <div className="flex flex-wrap gap-2">
                  <Ways gap={gap} project={project} />
                </div>
              )}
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
      <Citations gap={gap} />
    </div>
  )
}

/** How a person can act on one finding: its form, and the object's YAML. */
function Ways({
  gap,
  project,
  primary = false,
}: {
  gap: Schemas.Gap
  project: string
  /** In a drawer's footer, where the last button is the main one. */
  primary?: boolean
}) {
  const t = useT()
  const form = fixForm(gap, project)
  const yaml = yamlLink(project, gap.subject)
  return (
    <>
      {yaml ? (
        <Link {...yaml} className={outline}>
          {t("gap.editYaml")}
        </Link>
      ) : null}
      {form ? <FormLink form={form} primary={primary} /> : null}
      {gap.fix.type === "finishBuildDeletion" ? (
        <FinishButton build={gap.fix.build} project={project} />
      ) : null}
    </>
  )
}

/** The cluster's suggestions, which an administrator acts on. */
export function ClusterGaps({ gaps }: { gaps: Schemas.ListedGap[] }) {
  return (
    <ul className="divide-y divide-v2-border">
      {rowsOf(gaps).map((row) =>
        row.rule === "builds-permission" ? (
          <AllowBuildsRow key={row.rule} row={row} />
        ) : (
          <ClusterGapRow key={row.rule} row={row} />
        ),
      )}
    </ul>
  )
}

function AllowBuildsRow({ row }: { row: SuggestionRow }) {
  const t = useT()
  const { title, why } = useRowText()(row)
  const [open, setOpen] = useState(false)
  const admin = useClusterAdmin()
  return (
    <AttentionRow title={title} detail={why}>
      {admin ? (
        <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
          {t("gap.allowBuilds")}
        </Button>
      ) : (
        t("refused.ask")
      )}
      {open ? <BuildPermissionsDialog onClose={() => setOpen(false)} /> : null}
    </AttentionRow>
  )
}

function ClusterGapRow({ row }: { row: SuggestionRow }) {
  const t = useT()
  const { title, why } = useRowText()(row)
  const [open, setOpen] = useState<string | true>()
  const close = () => setOpen(undefined)
  const admin = useClusterAdmin()
  const [{ fix, message }] = row.gaps as [Schemas.ListedGap]
  let button: ReactNode = (
    <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
      {t("gap.look")}
    </Button>
  )
  // A store's policy plans through its own endpoint, one store at a time.
  if (fix.type === "fenceStore" && row.gaps.length === 1)
    button = (
      <Button variant="outline" size="sm" onClick={() => setOpen(fix.store)}>
        {t("gap.limitConnections")}
      </Button>
    )
  if (fix.type === "reviewSetting") {
    const { component, input } = fix
    if (!admin)
      return (
        <AttentionRow title={title} detail={`${why} ${t("refused.ask")}`}>
          {message.params?.current} → {fix.value}
        </AttentionRow>
      )
    button = (
      <Link className={outline} to="/cluster/components" search={{ component, input }}>
        {t("gap.reviewSetting")}
      </Link>
    )
  }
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
                  {t("gap.limitConnections")}
                </Button>
              ) : gap.subject.kind === "Namespace" ? (
                <FormLink form={connectionsForm(gap.subject.name)} />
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
