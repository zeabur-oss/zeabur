// Adding a server. Zeabur has no access to either machine: the person, or their agent, runs
// Zeatend's steps, and this drawer waits for the new Node.
import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { useState, type ReactNode } from "react"
import PlusIcon from "~icons/ph/plus"

import type { Schemas } from "@/api/client"
import { clusterQuery } from "@/api/queries/cluster"
import { Command, Segmented } from "@/components/bits"
import { FormField, TrimmedInput } from "@/components/form-field"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { Entry, Sheet } from "@/components/section"
import { StatusDot } from "@/components/status"
import { docsPrefix, useI18n, useT, type Locale } from "@/i18n"
import { memoryOf, millicoresOf } from "@/lib/amount"
import { useQuantityFormat } from "@/lib/quantity"
import {
  joinable,
  joinCommands,
  joinPorts,
  joinPrompt,
  NEW_SERVER,
  validSshAddress,
  type Join,
  type Joinable,
  type JoinRole,
} from "@/model/add-server"
import { managesCluster } from "@/routes/cluster/server-parts"
import { OutLink } from "@/components/zeabur-version"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import { RadioGroup, RadioOption } from "@zeabur-oss/design-system/components/radio"

type NodeView = Schemas.NodeView

const zeatendUrl = (locale: Locale, page: string) =>
  `https://oss.zeabur.com${docsPrefix(locale)}/docs/zeatend/${page}`

/** The button and its drawer, for a page that has the servers of the cluster. */
export function AddServer({ nodes }: { nodes: readonly NodeView[] }) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button size="sm" variant="outline" onClick={() => setOpen(true)}>
        <PlusIcon aria-hidden="true" data-icon="inline-start" />
        {t("addServer.title")}
      </Button>
      {open ? <AddServerDrawer nodes={nodes} onClose={() => setOpen(false)} /> : null}
    </>
  )
}

const isReady = (node: NodeView) => !node.issues.some(({ kind }) => kind === "notReady")

function AddServerDrawer({ nodes, onClose }: { nodes: readonly NodeView[]; onClose: () => void }) {
  const t = useT()
  const [before] = useState(() => new Set(nodes.map(({ name }) => name)))
  const [way, setWay] = useState<Way>("commands")
  const joined = nodes.find(({ name }) => !before.has(name))
  const ready = joined !== undefined && isReady(joined)
  return (
    <FormDrawer
      title={t("addServer.title")}
      onClose={onClose}
      footer={
        <div className="flex w-full items-center justify-between gap-3">
          <Arrival name={joined?.name} ready={ready} />
          <Button size="sm" variant={ready ? "default" : "ghost"} onClick={onClose}>
            {t(ready ? "addServer.done" : "common.close")}
          </Button>
        </div>
      }
    >
      {ready ? (
        <Joined node={joined} byHand={way === "commands"} />
      ) : (
        <Steps nodes={nodes} way={way} onWay={setWay} />
      )}
    </FormDrawer>
  )
}

/** Whether the new Node is there: the list of servers has it at its next read. */
function Arrival({ name, ready }: { name?: string; ready: boolean }) {
  const t = useT()
  return (
    <output className="flex min-w-0 items-center gap-2 type-meta text-secondary">
      <StatusDot health={ready ? "ok" : "progress"} />
      {name === undefined
        ? t("addServer.waiting")
        : t(ready ? "addServer.joined" : "addServer.starting", name)}
    </output>
  )
}

function Part({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section aria-label={title} className="flex min-w-0 flex-col gap-3">
      <h3 className="text-sm font-medium text-main">{title}</h3>
      {children}
    </section>
  )
}

/** One line of what to prepare or what comes next. */
function Line({
  title,
  action,
  children,
}: {
  title: string
  action?: ReactNode
  children: ReactNode
}) {
  return (
    <div className="flex min-w-0 flex-col gap-x-6 gap-y-3 px-5 py-4 sm:flex-row sm:items-center">
      <div className="flex min-w-0 flex-1 flex-col gap-1.5 type-body">
        <p className="text-sm font-medium text-main">{title}</p>
        {children}
      </div>
      {action}
    </div>
  )
}

type Way = "commands" | "agent" | "other"

const JOIN_DOCS = {
  k3s: { name: "K3s", href: "https://docs.k3s.io/quick-start" },
  rke2: { name: "RKE2", href: "https://docs.rke2.io/install/quickstart" },
} as const satisfies Record<Joinable, { name: string; href: string }>

type StepsProps = { nodes: readonly NodeView[]; way: Way; onWay: (way: Way) => void }

function Steps(props: StepsProps) {
  const t = useT()
  const distribution = useQuery(clusterQuery).data?.distribution
  if (joinable(distribution)) return <JoinSteps {...props} distribution={distribution} />
  return (
    <p className="text-pretty text-secondary">
      {t(distribution === "kubesolo" ? "addServer.kubesolo" : "addServer.provider")}
    </p>
  )
}

function JoinSteps({ distribution, nodes, way, onWay }: StepsProps & { distribution: Joinable }) {
  const t = useT()
  const docs = JOIN_DOCS[distribution]
  return (
    <div className="flex flex-col gap-6">
      <div>
        <Segmented
          label={t("addServer.way")}
          value={way}
          onChange={onWay}
          options={[
            { value: "commands", label: t("addServer.way.commands") },
            { value: "agent", label: t("addServer.way.agent") },
            { value: "other", label: t("addServer.way.other") },
          ]}
        />
      </div>
      {way === "other" ? (
        <div className="flex flex-col items-start gap-3">
          <p className="text-pretty text-secondary">{t("addServer.other", docs.name)}</p>
          <OutLink href={docs.href}>{t("addServer.other.docs", docs.name)}</OutLink>
        </div>
      ) : (
        <WithZeatend distribution={distribution} nodes={nodes} agent={way === "agent"} />
      )}
    </div>
  )
}

function WithZeatend({
  distribution,
  nodes,
  agent,
}: {
  distribution: Joinable
  nodes: readonly NodeView[]
  agent: boolean
}) {
  const t = useT()
  const [form, setForm] = useState<Join>({ existing: "", next: "", role: "worker" })
  const server = nodes.find(managesCluster)
  const name = server?.name ?? "SERVER"
  const join = {
    role: form.role,
    existing: validSshAddress(form.existing) ? form.existing : `root@${name}`,
    next: validSshAddress(form.next) ? form.next : NEW_SERVER,
  }
  return (
    <>
      <Prepare distribution={distribution} server={name} role={form.role} />
      <Addresses server={name} form={form} onChange={setForm} />
      <Role
        role={form.role}
        onChange={(role) => setForm({ ...form, role })}
        needsEtcd={distribution === "k3s" && !nodes.some((n) => n.roles.includes("etcd"))}
      />
      {agent ? (
        <Part title={t("addServer.prompt")}>
          <Command text={joinPrompt(join)} />
          <p className="type-meta text-secondary">{t("addServer.prompt.where")}</p>
        </Part>
      ) : (
        <Commands join={join} server={server} />
      )}
    </>
  )
}

function Prepare({
  distribution,
  server,
  role,
}: {
  distribution: Joinable
  server: string
  role: JoinRole
}) {
  const t = useT()
  const ports = joinPorts(distribution, role)
  return (
    <Part title={t("addServer.prepare")}>
      <Sheet>
        <Line title={t("addServer.near")}>
          <p className="text-pretty text-secondary">{t("addServer.near.why")}</p>
        </Line>
        <Line title={t("addServer.ports")}>
          <ul className="flex flex-col gap-1 text-secondary">
            <li>
              {ports.managers
                ? t("addServer.ports.toManagers", ports.toServers)
                : t("addServer.ports.toServers", server, ports.toServers)}
            </li>
            <li>{t("addServer.ports.everyNode", `${ports.everyNode}, ${ports.overlay}`)}</li>
            {ports.managers ? <li>{t("addServer.ports.managers", ports.managers)}</li> : null}
            <li>{t("addServer.ports.overlay", ports.overlay)}</li>
          </ul>
        </Line>
      </Sheet>
    </Part>
  )
}

function Addresses({
  server,
  form,
  onChange,
}: {
  server: string
  form: Join
  onChange: (form: Join) => void
}) {
  const t = useT()
  const errors = (address: string) =>
    address === "" || validSshAddress(address) ? [] : [t("addServer.badAddress")]
  return (
    <div className="grid gap-4 sm:grid-cols-2">
      <FormField
        label={t("addServer.existing", server)}
        hint={t("addServer.addressUse")}
        errors={errors(form.existing)}
      >
        <TrimmedInput
          mono
          placeholder="root@203.0.113.10"
          autoComplete="off"
          spellCheck={false}
          value={form.existing}
          onValue={(existing) => onChange({ ...form, existing })}
        />
      </FormField>
      <FormField label={t("addServer.next")} errors={errors(form.next)}>
        <TrimmedInput
          mono
          placeholder="root@203.0.113.20"
          autoComplete="off"
          spellCheck={false}
          value={form.next}
          onValue={(next) => onChange({ ...form, next })}
        />
      </FormField>
    </div>
  )
}

function Role({
  role,
  onChange,
  needsEtcd,
}: {
  role: JoinRole
  onChange: (role: JoinRole) => void
  /** This K3s keeps its data in SQLite, which only one server can use. */
  needsEtcd: boolean
}) {
  const t = useT()
  const { locale } = useI18n()
  const title = t("addServer.role")
  return (
    <Part title={title}>
      <RadioGroup
        aria-label={title}
        value={role}
        onValueChange={(value) => onChange(value === "server" ? "server" : "worker")}
      >
        <RadioOption
          value="worker"
          label={t("addServer.role.worker")}
          description={t("addServer.role.worker.hint")}
        />
        <RadioOption
          value="server"
          label={t("addServer.role.server")}
          description={t("addServer.role.server.hint")}
        />
      </RadioGroup>
      {role === "server" && needsEtcd ? (
        <Sheet>
          <Entry
            health="warn"
            title={t("addServer.etcd")}
            action={
              <OutLink
                href={`${zeatendUrl(locale, "operations/add-nodes")}#${encodeURIComponent(t("addServer.etcd.anchor"))}`}
              >
                {t("addServer.etcd.docs")}
              </OutLink>
            }
          >
            <p className="text-pretty text-secondary">{t("addServer.etcd.why")}</p>
          </Entry>
        </Sheet>
      ) : null}
    </Part>
  )
}

function Commands({ join, server }: { join: Join; server?: NodeView }) {
  const t = useT()
  const { locale } = useI18n()
  const commands = joinCommands(join)
  return (
    <Part title={t("addServer.run")}>
      <ol className="flex flex-col gap-5 text-sm">
        <Step title={`1. ${t("addServer.install")}`} texts={[commands.install]}>
          {server ? t("addServer.install.note", server.name, server.architecture) : null}{" "}
          <OutLink href={zeatendUrl(locale, "get-started/install")}>
            {t("addServer.install.docs")}
          </OutLink>
        </Step>
        <Step title={`2. ${t("addServer.send")}`} texts={[commands.send]}>
          {t("addServer.send.note")}
        </Step>
        <Step title={`3. ${t("addServer.join")}`} texts={[commands.check, commands.apply]}>
          {t("addServer.join.note")}
        </Step>
      </ol>
    </Part>
  )
}

function Step({ title, texts, children }: { title: string; texts: string[]; children: ReactNode }) {
  return (
    <li className="flex min-w-0 flex-col gap-2">
      <p className="text-main">{title}</p>
      {texts.map((text) => (
        <Command key={text} text={text} />
      ))}
      <p className="type-meta text-pretty text-secondary">{children}</p>
    </li>
  )
}

function Joined({ node, byHand }: { node: NodeView; byHand: boolean }) {
  const t = useT()
  const { cores, memory: size } = useQuantityFormat()
  const cpu = millicoresOf(node.capacity)
  const memory = memoryOf(node.capacity)
  return (
    <div className="flex flex-col gap-6">
      <Sheet>
        <Entry
          health="ok"
          title={t("addServer.joined", node.name)}
          action={
            <Link
              to="/cluster/servers/$server"
              params={{ server: node.name }}
              className={buttonVariants({ variant: "outline", size: "sm" })}
            >
              {t("node.view", node.name)}
            </Link>
          }
        >
          {cpu !== undefined && memory !== undefined ? (
            <p className="text-secondary">{t("addServer.size", cores(cpu), size(memory))}</p>
          ) : null}
        </Entry>
      </Sheet>
      <Part title={t("addServer.after")}>
        <Sheet>
          {byHand && !managesCluster(node) ? (
            <Line title={t("addServer.revoke")}>
              <p className="text-pretty text-secondary">{t("addServer.revoke.how")}</p>
            </Line>
          ) : null}
          <Line title={t("addServer.stay")}>
            <p className="text-pretty text-secondary">{t("addServer.stay.how", node.name)}</p>
          </Line>
          <Line title={t("addServer.loss")}>
            <p className="text-pretty text-secondary">{t("addServer.loss.how")}</p>
          </Line>
        </Sheet>
      </Part>
    </div>
  )
}
