import { Section } from "@zeabur-oss/design-system/components/section"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Fact, Facts } from "@zeabur-oss/design-system/components/facts"
// Notifications: where a project's alerts go, or the cluster's. Each channel is a
// VMAlertmanagerConfig and a Secret; every change is a plan.
import { useMutation, useQuery } from "@tanstack/react-query"
import { useState, type ReactNode } from "react"
import { toast } from "sonner"
import DotsThreeIcon from "~icons/ph/dots-three"
import PlusIcon from "~icons/ph/plus"
import WarningIcon from "~icons/ph/warning"

import { shownData, isStatus, type Schemas } from "@/api/client"
import {
  applyNotifications,
  notificationsQuery,
  notificationsPlanQuery,
  queryClient,
  refresh as refreshQuery,
} from "@/api/queries"
import { PlanDiffs, PlanFrame, writeAction } from "@/components/cluster-plan"
import { OpenComponentButton } from "@/components/component-installs"

import { FormField } from "@/components/form-field"
import { GatedMenuItem, gateOf, GateTip, type Gate } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { Problem } from "@/components/problem"
import { permission, Refused, Unusable } from "@/components/refused"
import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import {
  FIELDS,
  formOf,
  KINDS,
  missing,
  missingInEdit,
  NAME_MAX,
  nameProblem,
  SECRET_FIELDS,
  settingsOf,
  STORED_FIELDS,
  type ChannelForm,
  type ChannelKind,
  type Event,
  type Field,
} from "@/model/notifications"

import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { Checkbox } from "@zeabur-oss/design-system/components/checkbox"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Menu, MenuContent, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { Select } from "@zeabur-oss/design-system/components/select"
import { isNotInstalled, isRefused } from "@/lib/status"

type Data = Schemas.Notifications
type Channel = Schemas.AlertmanagerChannel
type Request = Schemas.NotificationsPlanRequest
/** The changes shown before they are written. */
type Reviewed = Extract<Request, { op: "rules" | "remove" }>

const GROUP = "operator.victoriametrics.com"

/** A project's channels, or the cluster's when `project` is absent. */
export function Notifications({ project, title }: { project?: string; title?: string }) {
  const t = useT()
  const query = useQuery(notificationsQuery(project))
  const data = shownData(query)
  if (data && !isRefused(data.error) && !isNotInstalled(data.error))
    return <Channels data={data} project={project} title={title} />
  return (
    <Shell title={title}>
      {query.isPending ? (
        <LoadingRows label={t("notify.title")} rows={2} />
      ) : data && isNotInstalled(data.error) ? (
        <Card>
          <ListRow
            as="div"
            title={t("notify.notInstalled")}
            description={t("notify.notInstalledBody")}
            actions={
              data.component ? (
                <OpenComponentButton
                  id={data.component.id}
                  className={buttonVariants({ variant: "secondary" })}
                >
                  {t("notify.install")}
                </OpenComponentButton>
              ) : null
            }
          />
        </Card>
      ) : isRefused(data?.error) || isStatus(query.error, 403) ? (
        <Refused
          refusal="unreadable"
          what={t("notify.what")}
          missing={[permission("list", "vmalertmanagerconfigs", GROUP)]}
          line
        />
      ) : (
        <Problem error={query.error} />
      )}
    </Shell>
  )
}

/** The list with its title and action; without a title the page around it has one. */
function Shell({
  title,
  action,
  children,
}: {
  title?: string
  action?: ReactNode
  children: ReactNode
}) {
  return title ? (
    <Section title={title} action={action}>
      {children}
    </Section>
  ) : (
    <div className="flex flex-col gap-3">
      {action ? <div className="self-end">{action}</div> : null}
      {children}
    </div>
  )
}
type Open =
  | { as: "add" }
  | { as: "edit"; channel: Channel }
  | { as: "plan"; request: Reviewed; title: string }

/** Plans `request` and carries out exactly what the plan writes. */
function useChange(project?: string) {
  const t = useT()
  const refresh = () => void refreshQuery(notificationsQuery(project))
  return useMutation({
    mutationFn: async (request: Request) => {
      const { writes } = await queryClient.query(notificationsPlanQuery(project, request))
      return await applyNotifications(project, { request, writes })
    },
    onSuccess: (_, request) => {
      if (request.op === "add") toast.success(t("notify.added", request.name))
      if (request.op === "edit") toast.success(t("notify.saved", request.name))
      if (request.op === "test") toast.success(t("notify.testSent", request.name))
    },
    onSettled: refresh,
  })
}

/** Channels that could not be read are not "no channels". */
const hasNone = ({ channels, errors }: Data) => channels.length === 0 && errors.length === 0

function Channels({ data, project, title }: { data: Data; project?: string; title?: string }) {
  const t = useT()
  const ask = project ? "project" : "cluster"
  const change = gateOf("changeNotifications", data.canChange, ask)
  const test = gateOf("testNotifications", data.canTest, ask)
  const [open, setOpen] = useState<Open>()
  const testing = useChange(project)
  const close = () => setOpen(undefined)
  const plan = (request: Reviewed, name: string) => setOpen({ as: "plan", request, title: name })
  const add = change.open ? () => setOpen({ as: "add" }) : undefined
  const none = hasNone(data)
  return (
    <Shell title={title} action={!none && add ? <AddChannel onAdd={add} /> : undefined}>
      <RulesNote
        rules={data.rules}
        gate={change}
        onApply={() => plan({ op: "rules" }, t("notify.plan.rules"))}
      />
      {none ? <NoChannel onAdd={add} /> : null}
      {data.channels.length > 0 ? (
        <Card>
          {data.channels.map((channel) => (
            <ChannelRow
              key={channel.config}
              channel={channel}
              offered={data.events}
              change={change}
              test={test}
              testing={testing.isPending && nameOf(testing.variables) === channel.name}
              onTest={() => testing.mutate({ op: "test", name: channel.name })}
              onEdit={() => setOpen({ as: "edit", channel })}
              onRemove={() =>
                plan({ op: "remove", name: channel.name }, t("notify.plan.remove", channel.name))
              }
            />
          ))}
        </Card>
      ) : null}
      {testing.isError ? <Problem error={testing.error} /> : null}
      <Unusable errors={data.errors} />
      {open ? <OpenDialog open={open} data={data} project={project} onClose={close} /> : null}
    </Shell>
  )
}

function AddChannel({ onAdd }: { onAdd: () => void }) {
  const t = useT()
  return (
    <Button variant="ghost" className="ml-auto" onClick={onAdd}>
      <PlusIcon aria-hidden="true" data-icon="inline-start" />
      {t("notify.add")}
    </Button>
  )
}

function NoChannel({ onAdd }: { onAdd?: () => void }) {
  const t = useT()
  return (
    <Card>
      <ListRow
        as="div"
        title={t("notify.none")}
        description={t("notify.noneHint")}
        actions={
          onAdd ? (
            <Button variant="secondary" onClick={onAdd}>
              {t("notify.add")}
            </Button>
          ) : null
        }
      />
    </Card>
  )
}

/** Zeabur's alert rules are not in the cluster, or an older version of them is. */
function RulesNote({
  rules,
  gate,
  onApply,
}: {
  rules: Data["rules"]
  gate: Gate
  onApply: () => void
}) {
  const t = useT()
  if (rules !== "missing" && rules !== "outdated") return null
  return (
    <Alert
      variant="warn"
      role="note"
      action={
        <GateTip gate={gate}>
          <Button variant="secondary" onClick={onApply}>
            {t(`notify.rules.${rules}Apply`)}
          </Button>
        </GateTip>
      }
    >
      <WarningIcon aria-hidden="true" />
      <AlertDescription>{t(`notify.rules.${rules}`)}</AlertDescription>
    </Alert>
  )
}

const nameOf = (request: Request) => ("name" in request ? request.name : undefined)

function OpenDialog({
  open,
  data,
  project,
  onClose,
}: {
  open: Open
  data: Data
  project?: string
  onClose: () => void
}) {
  if (open.as === "plan")
    return (
      <PlanDialog project={project} request={open.request} title={open.title} onClose={onClose} />
    )
  return (
    <ChannelDrawer
      events={data.events}
      channel={open.as === "edit" ? open.channel : undefined}
      project={project}
      onClose={onClose}
    />
  )
}

/** What a channel sends and where, or why it sends nothing. */
function ChannelState({ channel, offered }: { channel: Channel; offered: Event[] }) {
  const t = useT()
  const kind = t(`notify.kind.${channel.kind}`)
  const where = channel.target ? t("notify.where", kind, channel.target) : kind
  if (channel.status === "rejected")
    return (
      <span className="wrap-anywhere">
        {t("notify.cannotSend", where)}
        {t("common.colon")}
        {channel.fix ? (
          t(`notify.fix.${channel.fix}`)
        ) : (
          <span translate="no">{channel.reason}</span>
        )}
      </span>
    )
  const events = offered
    .filter((e) => channel.events.includes(e))
    .map((e) => t(`notify.event.${e}`))
  return (
    <span className="wrap-anywhere">
      {[
        where,
        channel.managed ? t("notify.eventList", events) : t("notify.unmanaged"),
        ...(channel.status === "waiting" ? [t("notify.waiting")] : []),
      ]
        .filter(Boolean)
        .join(t("common.sep"))}
    </span>
  )
}

function ChannelRow({
  channel,
  offered,
  change,
  test,
  testing,
  onTest,
  onEdit,
  onRemove,
}: {
  channel: Channel
  offered: Event[]
  change: Gate
  test: Gate
  testing: boolean
  onTest: () => void
  onEdit: () => void
  onRemove: () => void
}) {
  const t = useT()
  const rejected = channel.status === "rejected"
  return (
    <ListRow
      as="div"
      title={<span translate="no">{channel.name}</span>}
      description={<ChannelState channel={channel} offered={offered} />}
      leading={rejected ? <StatusDot health="fail" /> : undefined}
      actions={
        channel.managed && (change.open || test.open) ? (
          <span className="flex shrink-0 items-center gap-1">
            {rejected ? (
              <GateTip gate={change}>
                <Button variant="secondary" onClick={onEdit}>
                  {t("notify.again")}
                </Button>
              </GateTip>
            ) : (
              <GateTip gate={test}>
                <Button variant="secondary" loading={testing} onClick={onTest}>
                  {t("notify.test")}
                </Button>
              </GateTip>
            )}
            <Menu>
              <MenuTrigger
                render={<Button variant="ghost" icon aria-label={t("notify.more", channel.name)} />}
              >
                <DotsThreeIcon aria-hidden="true" />
              </MenuTrigger>
              <MenuContent align="end">
                <GatedMenuItem gate={change} onClick={onEdit}>
                  {t("notify.edit")}
                </GatedMenuItem>
                {rejected ? (
                  <GatedMenuItem gate={test} onClick={onTest}>
                    {t("notify.test")}
                  </GatedMenuItem>
                ) : null}
                <GatedMenuItem gate={change} onClick={onRemove}>
                  {t("notify.remove")}
                </GatedMenuItem>
              </MenuContent>
            </Menu>
          </span>
        ) : null
      }
    />
  )
}

function EventChoices({
  events,
  chosen,
  onChange,
}: {
  events: Event[]
  chosen: Event[]
  onChange: (events: Event[]) => void
}) {
  const t = useT()
  return (
    <fieldset className="flex flex-col">
      <legend className="mb-2 type-body font-medium text-main">{t("notify.events")}</legend>
      <Card>
        {events.map((event) => (
          <ListRow
            as="div"
            key={event}
            title={t(`notify.event.${event}`)}
            leading={
              <Checkbox
                aria-label={t(`notify.event.${event}`)}
                className="static after:inset-0"
                checked={chosen.includes(event)}
                onCheckedChange={(on) =>
                  onChange(on ? [...chosen, event] : chosen.filter((e) => e !== event))
                }
              />
            }
          />
        ))}
      </Card>
      {chosen.length === 0 ? (
        <p role="alert" className="mt-2 type-meta text-destructive">
          {t("notify.noEvents")}
        </p>
      ) : null}
    </fieldset>
  )
}

/** Adds a channel, or with `channel` edits it: the name and kind stay, and a stored setting left
 * empty keeps its value. */
function ChannelDrawer({
  events,
  channel,
  project,
  onClose,
}: {
  events: Event[]
  channel?: Channel
  project?: string
  onClose: () => void
}) {
  const t = useT()
  const editing = channel !== undefined
  const [form, setForm] = useState(() => startForm(events, channel))
  const save = useChange(project)
  const { needed, badName, ok } = checkForm(form, editing)
  const set = (field: Field, value: string) =>
    setForm((f) => ({ ...f, values: { ...f.values, [field]: value } }))
  const submit = () => {
    if (!ok || save.isPending) return
    save.mutate(
      {
        op: editing ? "edit" : "add",
        name: form.name,
        events: form.events,
        settings: settingsOf(form),
      },
      { onSuccess: onClose },
    )
  }
  return (
    <FormDrawer
      title={channel ? t("notify.plan.edit", channel.name) : t("notify.add")}
      onClose={onClose}
      footer={
        <ReviewFooter
          onCancel={onClose}
          onReview={submit}
          disabled={!ok || save.isPending}
          note={lacksOf(t, form, needed)}
          label={t(editing ? "notify.action.edit" : "notify.add")}
        />
      }
    >
      <ReviewForm onReview={submit}>
        {editing ? (
          <Facts>
            <Fact label={t("notify.sendTo")}>{t(`notify.kind.${form.kind}`)}</Fact>
          </Facts>
        ) : (
          <FormField label={t("notify.sendTo")}>
            <Select
              className="w-full"
              value={form.kind}
              onValueChange={(kind) =>
                setForm((f) => ({ ...f, kind: kind as ChannelKind, values: {} }))
              }
              items={KINDS.map((kind) => ({ value: kind, label: t(`notify.kind.${kind}`) }))}
            />
          </FormField>
        )}
        {FIELDS[form.kind].map(([field, optional]) => (
          <ChannelField
            key={`${form.kind}-${field}`}
            kind={form.kind}
            field={field}
            optional={optional}
            kept={editing && STORED_FIELDS.includes(field)}
            problem={needed.includes(field) ? problemOf(form, field, editing) : undefined}
            value={form.values[field] ?? ""}
            onChange={(value) => set(field, value)}
          />
        ))}
        {editing ? null : (
          <FormField
            label={t("notify.name")}
            hint={t("notify.nameHint", NAME_MAX)}
            errors={form.name !== "" && badName ? [t("notify.nameProblem")] : []}
          >
            <Input
              value={form.name}
              autoComplete="off"
              spellCheck={false}
              maxLength={NAME_MAX}
              placeholder="team-alerts"
              onChange={(event) => setForm((f) => ({ ...f, name: event.target.value }))}
            />
          </FormField>
        )}
        <EventChoices
          events={events}
          chosen={form.events}
          onChange={(chosen) => setForm((f) => ({ ...f, events: chosen }))}
        />
        {save.isError ? <Problem error={save.error} /> : null}
      </ReviewForm>
    </FormDrawer>
  )
}

/** The first thing not filled in yet, in words. */
function lacksOf(t: Translate, form: ChannelForm, [first]: Field[]): string | undefined {
  if (first) return t("notify.lacks", t(`notify.field.${first}`))
  return form.name === "" ? t("notify.lacks", t("notify.name")) : undefined
}

/** What the form still needs before it can be saved. */
function checkForm(form: ChannelForm, editing: boolean) {
  const needed = editing ? missingInEdit(form) : missing(form)
  const badName = nameProblem(form.name)
  return { needed, badName, ok: !badName && needed.length === 0 && form.events.length > 0 }
}

function startForm(events: Event[], channel?: Channel): ChannelForm {
  if (channel) return formOf(channel)
  return {
    name: "",
    kind: "slack",
    values: {},
    events: events.filter(
      (e) => e.endsWith("-failed") || e === "crash-loop" || e === "database-unhealthy",
    ),
  }
}

function ChannelField({
  kind,
  field,
  optional,
  kept,
  problem,
  value,
  onChange,
}: {
  kind: ChannelKind
  field: Field
  optional?: boolean
  kept: boolean
  problem?: ReturnType<typeof problemOf>
  value: string
  onChange: (value: string) => void
}) {
  const t = useT()
  const label = t(`notify.field.${field}`)
  return (
    <FormField
      label={optional ? t("notify.optional", label) : label}
      hint={kept ? keptHint(field, t) : hintOf(kind, field, t)}
      errors={problem ? [t(problem)] : []}
    >
      <Input
        type={fieldType(field)}
        inputMode={field === "chatId" ? "numeric" : undefined}
        autoComplete="off"
        spellCheck={false}
        placeholder={
          kept && field !== "accessToken" && field !== "bearerToken"
            ? t("notify.kept")
            : EXAMPLES[`${kind}.${field}`]
        }
        value={value}
        onChange={(event) => onChange(event.target.value)}
      />
    </FormField>
  )
}

function keptHint(field: Field, t: Translate) {
  if (field === "accessToken" || field === "bearerToken") return t("notify.tokenForDestination")
  if (field === "server") return undefined
  if (field === "topic") return t("notify.topicWithServer")
  return t("notify.keptHint")
}

function fieldType(field: Field) {
  if (SECRET_FIELDS.includes(field)) return "password"
  if (field === "to" || field === "from") return "email"
  if (field === "server") return "url"
  return "text"
}

const EXAMPLES: Partial<Record<string, string>> = {
  "slack.webhookUrl": "https://hooks.slack.com/services/…",
  "discord.webhookUrl": "https://discord.com/api/webhooks/…",
  "webhook.url": "https://",
}

function hintOf(kind: ChannelKind, field: Field, t: Translate) {
  const from =
    field === "webhookUrl"
      ? t(`notify.hint.${kind as "slack"}`)
      : field === "server"
        ? t("notify.hint.ntfyServer")
        : field === "smarthost"
          ? t("notify.hint.smarthost")
          : field === "chatId"
            ? t("notify.hint.chatId")
            : undefined
  const hidden = SECRET_FIELDS.includes(field) ? t("notify.hint.hidden") : undefined
  return [from, hidden].filter(Boolean).join(t("common.gap")) || undefined
}

/** Why a value typed into a field the form still needs is wrong; an empty field is only missing. */
function problemOf(form: ChannelForm, field: Field, editing: boolean) {
  if (field === "chatId" && form.values.chatId) return "notify.chatIdProblem"
  return editing && (field === "topic" || field === "server") ? "notify.topicWithServer" : undefined
}

/** What a change writes, and applying it; planning writes nothing. */
function PlanDialog({
  project,
  request,
  title,
  onClose,
}: {
  project?: string
  request: Reviewed
  title: string
  onClose: () => void
}) {
  const t = useT()
  const refresh = () => void refreshQuery(notificationsQuery(project))
  const plan = useQuery(notificationsPlanQuery(project, request))
  const apply = useMutation({
    mutationFn: (planned: Schemas.NotificationsPlan) =>
      applyNotifications(project, { request, writes: planned.writes }),
    onSuccess: () => {
      refresh()
      onClose()
    },
    onError: refresh,
  })
  return (
    <PlanFrame
      title={title}
      plan={plan}
      apply={apply}
      action={t(`notify.action.${request.op}`)}
      ready={(data) => (data?.writes.length ?? 0) > 0}
      onClose={onClose}
    >
      {(data) => <Planned request={request} writes={data.writes} />}
    </PlanFrame>
  )
}

function Planned({ request, writes }: { request: Reviewed; writes: Schemas.ClusterWrite[] }) {
  const t = useT()
  if (writes.length === 0) return <p>{t("notify.plan.nothing")}</p>
  const thing = ({ target }: Schemas.ClusterWrite) =>
    target.kind === "Secret"
      ? t("notify.thing.secret")
      : request.op === "rules"
        ? t("notify.thing.rules")
        : t("notify.thing.channel", request.name)
  return (
    <>
      <ul className="flex flex-col gap-1">
        {writes.map((write) => (
          <li key={`${write.target.kind}/${write.target.name}`}>
            {t(`notify.plan.${writeAction(write)}`, thing(write))}
          </li>
        ))}
      </ul>
      {writes.some((write) => write.target.kind === "Secret" && write.write.type !== "delete") ? (
        <p className="type-meta text-secondary">{t("notify.plan.hidden")}</p>
      ) : null}
      <PlanDiffs writes={writes} />
    </>
  )
}
