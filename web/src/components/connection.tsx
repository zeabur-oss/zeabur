import { Card, CardBody } from "@zeabur-oss/design-system/components/card"
import { ListRow } from "@zeabur-oss/design-system/components/list-row"
import { Section } from "@zeabur-oss/design-system/components/section"
import { Facts, Fact } from "@zeabur-oss/design-system/components/facts"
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
import { databasesQuery, projectQuery } from "@/api/queries"
import { CopyButton, Segmented } from "@/components/bits"
import { ConnectDrawer, useTargets } from "@/components/connect"
import { DocsLink } from "@/components/docs-link"
import { EmptyLine } from "@/components/empty-page"
import { useGate, useGateReason } from "@/components/gate"

import { usePlanner } from "@/components/plan/planner"
import type { useReveal } from "@/components/reveal"
import { ServiceIcon } from "@/components/service-icon"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { serviceLink } from "@/lib/place"
import { listItems } from "@/lib/status"
import {
  connected,
  disconnectReader,
  readersOf,
  type Connectable,
  type Reader,
} from "@/model/connect"
import { serviceTitle } from "@/model/service"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"

const MASK = "••••••••"

/** The services that read a database or store. */
export function useReaders(project: string, database: Connectable): Reader[] {
  const services = useQuery(projectQuery(project)).data?.services ?? []
  const databases = listItems(useQuery(databasesQuery(project)).data) ?? []
  const others = databases.filter((d) => d.engine !== database.engine || d.name !== database.name)
  return readersOf(services, database, others)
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
  const readers = useReaders(project, database)
  const targets = useTargets(project)
  const { open } = useGate(project, "changeServices")
  const connects = database.app && open && targets.some((s) => !connected(s, database))
  return (
    <Section
      id="connected-services"
      title={t("connect.used")}
      action={
        connects ? (
          <Button variant="ghost" className="-me-3" onClick={() => setConnecting(true)}>
            <PlusIcon aria-hidden="true" />
            {t("connect.action")}
          </Button>
        ) : null
      }
    >
      <Card>
        <div className="divide-y divide-rule">
          {readers.map((reader) => (
            <ReaderRow
              key={reader.service.id}
              project={project}
              database={database}
              reader={reader}
              removable={open && !reader.service.provenance.tool}
            />
          ))}
          {database.app ? null : (
            <ListRow
              as="div"
              title={t("connect.cannot")}
              description={t(
                database.engine === "s3" ? "connect.noKey" : "connect.noApp",
                database.name,
              )}
            />
          )}
          {readers.length === 0 ? <NoReaders project={project} database={database} /> : null}
        </div>
        {connecting ? (
          <ConnectDrawer
            project={project}
            database={database}
            onClose={() => setConnecting(false)}
          />
        ) : null}
      </Card>
    </Section>
  )
}

/** That nothing uses it, or that this is not known. */
function NoReaders({ project, database }: { project: string; database: Connectable }) {
  const t = useT()
  const unread = unreadWhy(useQuery(projectQuery(project)))
  if (unread)
    return (
      <CardBody>
        <Problem error={unread} />
      </CardBody>
    )
  return database.app ? <EmptyLine>{t("connect.none")}</EmptyLine> : null
}

function ReaderRow({
  project,
  database,
  reader,
  removable,
}: {
  project: string
  database: Connectable
  reader: Reader
  removable: boolean
}) {
  const t = useT()
  const planner = usePlanner(project)
  const { service, parts } = reader
  const names = parts.flatMap((part) => part.names)
  const secret = database.app?.secretName
  const disconnect = () =>
    planner.plan({
      title: t("connect.disconnectTitle", service.name, database.name),
      changes: disconnectReader(reader),
      notes: secret ? [t("connect.disconnectNote", database.name, secret)] : undefined,
    })
  return (
    <ListRow
      as="div"
      leading={<ServiceIcon service={service} />}
      title={<span translate="no">{serviceTitle(service)}</span>}
      description={
        database.engine === "s3" ? (
          t("connect.s3Variables", names.length)
        ) : (
          <span className="type-mono" translate="no">
            {names.join(", ")}
          </span>
        )
      }
      actions={
        <>
          <Button
            variant="ghost"
            className={removable ? undefined : "-me-3"}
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
                    icon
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
        </>
      }
    />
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
    <Section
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
      <Card>{from === "computer" && computer ? computer : cluster}</Card>
    </Section>
  )
}

/** The rows of the connection details. */
export const Details = ({ children }: { children: ReactNode }) => <Facts>{children}</Facts>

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
    <Fact label={label} action={actions}>
      <DetailText mono={mono}>{children}</DetailText>
    </Fact>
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
          variant="ghost"
          icon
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
    <div className="divide-y divide-rule">
      <ol className="divide-y divide-rule">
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
    <ListRow
      leading={
        <span
          aria-hidden="true"
          className="flex size-5 shrink-0 items-center justify-center rounded-full border border-border text-xs text-secondary"
        >
          {n}
        </span>
      }
      title={title}
      description={<div className="flex flex-col gap-2">{children}</div>}
    />
  )
}

/** A command or an address to paste elsewhere. */
export function CodeLine({ text, actions }: { text: string; actions: ReactNode }) {
  return (
    <div className="flex min-w-0 items-center gap-1 rounded-md bg-muted/40 pl-3">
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
