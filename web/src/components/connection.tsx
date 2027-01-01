// The parts of a database's and an object store's Connection tab: the services that use it, and
// the values a program or a person needs to reach it.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import DotsThreeIcon from "~icons/ph/dots-three"
import EyeIcon from "~icons/ph/eye"
import EyeSlashIcon from "~icons/ph/eye-slash"
import PlusIcon from "~icons/ph/plus"

import { unreadWhy, type Schemas } from "@/api/client"
import { projectQuery } from "@/api/queries/projects"
import { CopyButton, Segmented } from "@/components/bits"
import { ConnectDrawer, useTargets } from "@/components/connect"
import { DocsLink } from "@/components/docs-link"
import { EmptyLine } from "@/components/empty-page"
import { useGate, useGateReason } from "@/components/gate"
import { Group, GroupAction, GroupRow } from "@/components/group"
import { usePlanner } from "@/components/plan/planner"
import type { useReveal } from "@/components/reveal"
import { ServiceIcon } from "@/components/service-icon"
import { Problem } from "@/components/problem"
import { UnreadKinds } from "@/components/refused"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { resourceOf } from "@/lib/status"
import { connected, disconnectReader, type Connectable } from "@/model/connect"
import { serviceTitle, type Service } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"

const MASK = "••••••••"

const readerKinds = [
  "deployments.apps",
  "statefulsets.apps",
  "daemonsets.apps",
  "cronjobs.batch",
  "jobs.batch",
]

/** The services that use a database or store, and what of the project's workloads was not read. */
export function useReaders(
  project: string,
  { engine, name }: Pick<Connectable, "engine" | "name">,
) {
  const query = useQuery(projectQuery(project))
  const { databases, objectStorage, errors = [] } = query.data ?? {}
  const store =
    engine === "s3"
      ? objectStorage?.items.find((s) => s.name === name)
      : databases?.items.find((d) => d.engine === engine && d.name === name)
  const readers = store?.readers ?? []
  return {
    readers,
    /** Those the project's list of services has. */
    services: (query.data?.services ?? []).flatMap((service) => {
      const reader = readers.find(
        ({ workload }) => workload.kind === service.kind && workload.name === service.name,
      )
      return reader ? [{ service, reader }] : []
    }),
    unread: errors.filter((error) => readerKinds.includes(resourceOf(error))),
    failed: unreadWhy(query),
    known: store !== undefined,
    loading: query.isPending,
  }
}

/** The services that use a database or store, each with its variables, and connecting another. */
export function ConnectedServices({
  project,
  database,
}: {
  project: string
  database: Connectable
}) {
  const t = useT()
  const [connecting, setConnecting] = useState(false)
  const { services, unread, failed } = useReaders(project, database)
  const none = services.length === 0 && database.app !== undefined
  const targets = useTargets(project)
  const { open } = useGate(project, "changeServices")
  const connects = database.app && open && targets.some((s) => !connected(s, database))
  return (
    <Group
      id="connected-services"
      title={t("connect.used")}
      action={
        connects ? (
          <GroupAction onClick={() => setConnecting(true)}>
            <PlusIcon aria-hidden="true" className="size-3.5" />
            {t("connect.action")}
          </GroupAction>
        ) : null
      }
    >
      <div className="divide-y divide-main">
        {services.map(({ service, reader }) => (
          <ReaderRow
            key={service.id}
            project={project}
            database={database}
            service={service}
            reader={reader}
            removable={open && !service.provenance.tool && reader.parts.length > 0}
          />
        ))}
        {database.app || database.unread ? null : (
          <GroupRow
            title={t("connect.cannot")}
            sub={t(database.engine === "s3" ? "connect.noKey" : "connect.noApp", database.name)}
          />
        )}
        <Unlisted failed={failed} unread={unread} none={none} />
      </div>
      {connecting ? (
        <ConnectDrawer project={project} database={database} onClose={() => setConnecting(false)} />
      ) : null}
    </Group>
  )
}

/** That nothing uses it, or that this is not known. */
function Unlisted({
  failed,
  unread,
  none,
}: Pick<ReturnType<typeof useReaders>, "failed" | "unread"> & { none: boolean }) {
  const t = useT()
  if (failed || unread.length > 0)
    return (
      <div className="p-4">
        {failed ? <Problem error={failed} /> : <UnreadKinds errors={unread} />}
      </div>
    )
  return none ? <EmptyLine>{t("connect.none")}</EmptyLine> : null
}

function ReaderRow({
  project,
  database,
  service,
  reader,
  removable,
}: {
  project: string
  database: Connectable
  service: Service
  reader: Schemas.Reader
  removable: boolean
}) {
  const t = useT()
  const planner = usePlanner(project)
  const names = reader.parts.flatMap((part) => part.variables)
  const secret = database.app?.secretName
  const disconnect = () =>
    planner.plan({
      title: t("connect.disconnectTitle", service.name, database.name),
      changes: disconnectReader(service, reader),
      notes: secret ? [t("connect.disconnectNote", database.name, secret)] : undefined,
    })
  return (
    <GroupRow
      lead={<ServiceIcon service={service} />}
      title={<span translate="no">{serviceTitle(service)}</span>}
      sub={
        names.length === 0 ? (
          t("connect.wholeSecret")
        ) : database.engine === "s3" ? (
          t("connect.s3Variables", names.length)
        ) : (
          <span className="type-mono" translate="no">
            {names.join(", ")}
          </span>
        )
      }
    >
      <Button
        variant="ghost"
        size="sm"
        nativeButton={false}
        render={<Link {...serviceLink(project, service, { tab: "variables" })} />}
      >
        {t("connect.viewVariables")}
      </Button>
      {removable ? (
        <Menu>
          <MenuTrigger
            render={
              <Button
                variant="ghost"
                size="icon-sm"
                aria-label={t("connect.actionsFor", serviceTitle(service))}
              />
            }
          >
            <DotsThreeIcon aria-hidden="true" />
          </MenuTrigger>
          <MenuContent align="end">
            <MenuItem onClick={disconnect}>{t("connect.disconnect")}</MenuItem>
          </MenuContent>
        </Menu>
      ) : null}
      {planner.dialog}
    </GroupRow>
  )
}

type From = "cluster" | "computer"

/** The connection details, seen from the cluster or from the person's computer. */
export function ConnectionDetails({
  cluster,
  computer,
}: {
  cluster: ReactNode
  /** Left out where there is no way to connect from a computer to say. */
  computer?: ReactNode
}) {
  const t = useT()
  const [from, setFrom] = useState<From>("cluster")
  return (
    <Group
      id="connection-details"
      title={t("overview.connection")}
      action={
        computer ? (
          <Segmented
            label={t("connection.from")}
            value={from}
            onChange={setFrom}
            options={[
              { value: "cluster", label: t("connection.fromCluster") },
              { value: "computer", label: t("connection.fromComputer") },
            ]}
          />
        ) : null
      }
    >
      {from === "computer" && computer ? computer : cluster}
    </Group>
  )
}

/** The rows of the connection details. */
export const Details = ({ children }: { children: ReactNode }) => (
  <dl className="divide-y divide-main">{children}</dl>
)

/** One value with its name, and what copies or shows it. */
export function Detail({
  label,
  mono = true,
  actions,
  children,
}: {
  label: string
  /** False for a sentence in place of a value. */
  mono?: boolean
  actions?: ReactNode
  children: ReactNode
}) {
  return (
    <div className="flex min-h-12 min-w-0 items-center gap-x-4 px-4 py-2 max-sm:flex-col max-sm:items-stretch">
      <dt className="shrink-0 text-sm text-secondary sm:w-36">{label}</dt>
      <dd className="flex min-w-0 flex-1 items-center gap-1">
        <DetailText mono={mono}>{children}</DetailText>
        {actions}
      </dd>
    </div>
  )
}

const DetailText = ({ mono, children }: { mono: boolean; children: ReactNode }) =>
  mono ? (
    <span className="min-w-0 flex-1 type-mono wrap-anywhere text-main" translate="no">
      {children}
    </span>
  ) : (
    <span className="min-w-0 flex-1 text-sm wrap-anywhere text-secondary">{children}</span>
  )

/** A value anyone who sees the page may copy. */
export const Plain = ({ label, value }: { label: string; value: string }) => (
  <Detail label={label} actions={<CopyButton value={value} of={label} />}>
    {value}
  </Detail>
)

type Values = Schemas.RevealedSecret["values"]

/** What stands for a password in a text without the Secret's values. */
const BLANK = "<password>"

export interface SecretText {
  label: string
  reveal: ReturnType<typeof useReveal>
  /** The text with the Secret's values, or with `<password>` where a value goes. */
  text: (values?: Values) => string
}

/** What stands for a text with a Secret's value in it, and its buttons: hidden until the person
 * asks, and never read for one who may not. */
function useSecretText({ label, reveal, text }: SecretText) {
  const t = useT()
  const { secret, read, hide, revealGate } = reveal
  const values = secret?.values
  // Undefined when the Secret does not have the key.
  const filled = (found: Values) => {
    const full = text(found)
    return full.includes(BLANK) ? undefined : full
  }
  if (!revealGate.open) return { shown: text(), actions: <CopyButton value={text()} of={label} /> }
  const copied = async () => {
    const found = await read()
    if (found && filled(found) === undefined) await reveal.reveal()
    return found && filled(found)
  }
  const word = t(values ? "db.hide" : "db.reveal")
  return {
    shown: values ? (filled(values) ?? t("db.revealFailed")) : text().replaceAll(BLANK, MASK),
    actions: (
      <>
        <Button
          variant="muted"
          size="icon-xs"
          loading={secret?.pending}
          aria-label={`${word} ${label}`}
          title={word}
          onClick={() => (values ? hide() : void reveal.reveal())}
        >
          {values ? <EyeSlashIcon aria-hidden="true" /> : <EyeIcon aria-hidden="true" />}
        </Button>
        <CopyButton value={copied} of={label} />
      </>
    ),
  }
}

/** A text with a password in it. */
export function WithSecret(secret: SecretText) {
  const { shown, actions } = useSecretText(secret)
  return (
    <Detail label={secret.label} actions={actions}>
      {shown}
    </Detail>
  )
}

/** A password or key alone; which role can read it, for a person who may not. */
export function SecretValue(secret: SecretText) {
  const t = useT()
  if (secret.reveal.revealGate.open) return <WithSecret {...secret} />
  return (
    <Detail label={secret.label} mono={false}>
      {t("connection.needsRole")}
    </Detail>
  )
}

/** The steps from the person's computer: a command that keeps a port open, then what to fill in. */
export function FromComputer({
  project,
  forward,
  children,
}: {
  project: string
  forward: string
  children: ReactNode
}) {
  const t = useT()
  const reason = useGateReason()(useGate(project, "portForward"))
  return (
    <div className="divide-y divide-main">
      <ol className="divide-y divide-main">
        <Step n={1} title={t("connection.forward")}>
          <CodeLine
            text={forward}
            actions={<CopyButton value={forward} of={t("connection.forward")} />}
          />
          {reason ? (
            <p className="text-xs text-warn-strong">{t("db.outside.refused", reason)}</p>
          ) : null}
        </Step>
        {children}
      </ol>
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1 px-4 py-3 text-xs text-secondary">
        {t("connection.needsKubectl")}
        <DocsLink page="deploy/from-outside">{t("db.outside.docs")}</DocsLink>
      </div>
    </div>
  )
}

export function Step({ n, title, children }: { n: number; title: string; children: ReactNode }) {
  return (
    <li className="flex min-w-0 gap-3 px-4 py-4">
      <span
        aria-hidden="true"
        className="flex size-5 shrink-0 items-center justify-center rounded-full border border-main text-xs text-secondary"
      >
        {n}
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <p className="text-sm font-medium text-main">{title}</p>
        {children}
      </div>
    </li>
  )
}

/** A command or an address to paste elsewhere. */
export function CodeLine({ text, actions }: { text: string; actions: ReactNode }) {
  return (
    <div className="flex min-w-0 items-center gap-1 rounded-lg border bg-muted/40 py-1.5 pr-1.5 pl-3">
      <code className="min-w-0 flex-1 type-mono wrap-anywhere" translate="no">
        {text}
      </code>
      {actions}
    </div>
  )
}

/** `CodeLine` for a text with a password in it. */
export function SecretLine(secret: SecretText) {
  const { shown, actions } = useSecretText(secret)
  return <CodeLine text={shown} actions={actions} />
}
