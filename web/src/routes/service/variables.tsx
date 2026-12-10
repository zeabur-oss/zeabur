import { useQuery } from "@tanstack/react-query"
import { Link, useNavigate } from "@tanstack/react-router"
import {
  lazy,
  Suspense,
  useRef,
  useState,
  type ClipboardEvent,
  type ReactElement,
  type ReactNode,
} from "react"
import ArrowCounterClockwiseIcon from "~icons/ph/arrow-counter-clockwise"
import ArrowRightIcon from "~icons/ph/arrow-right"
import BracketsCurlyIcon from "~icons/ph/brackets-curly"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import DotsThreeIcon from "~icons/ph/dots-three"
import EyeIcon from "~icons/ph/eye"
import EyeSlashIcon from "~icons/ph/eye-slash"
import FileTextIcon from "~icons/ph/file-text"
import KeyIcon from "~icons/ph/key"
import ListBulletsIcon from "~icons/ph/list-bullets"
import LockSimpleIcon from "~icons/ph/lock-simple"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import PlugsIcon from "~icons/ph/plugs"
import PlugsConnectedIcon from "~icons/ph/plugs-connected"
import PlusIcon from "~icons/ph/plus"
import StackIcon from "~icons/ph/stack"
import TrashIcon from "~icons/ph/trash"

import { toProblem, type Problem as ProblemBody, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { configMapsQuery, databasesQuery, projectQuery } from "@/api/queries"
import { CopyButton, Hint, ManagedTip, Segmented } from "@/components/bits"
import { ConnectDrawer, useTargets } from "@/components/connect"
import { FilterField } from "@/components/filter-field"
import { GatedMenuItem, GateTip, useGates } from "@/components/gate"
import { useDraft, useHold } from "@/components/plan/draft"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { isRefusal, Refused, RefusedKinds } from "@/components/refused"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Menu, MenuContent, MenuTrigger } from "@zeabur-oss/design-system/components/menu"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Spinner } from "@zeabur-oss/design-system/components/spinner"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { useT, type Translate } from "@/i18n"
import { createdKey, entrance } from "@/lib/created"
import { databaseLink } from "@/lib/place"
import { cn } from "@/lib/utils"
import { databaseOfEnv, disconnectChange, disconnection } from "@/model/connect"
import type { Database } from "@/model/databases"
import type { Edge } from "@/model/connections"
import {
  changesOf,
  editedCount,
  fromDotenv,
  parseDotenv,
  pastedLines,
  pasteInto,
  problemsOf,
  quote,
  rowState,
  keyEditsOf,
  keepsNameOf,
  removedFromEnv,
  toDotenv,
  type EnvRow,
  type KeyRef,
  type RowProblem,
} from "@/model/env-edit"
import { importedKeys, overriddenBy, type ImportedKey } from "@/model/imported-keys"
import { isLongList } from "@/model/lists"
import {
  keyChanges,
  keyRefOf,
  moveRow,
  rowValue,
  startRows,
  takenKeysOf,
} from "@/model/env-sources"
import type { Gate } from "@/components/gate"
import { MoveButton } from "@/routes/service/move-to-secret"
import { envSecretsOf, variableSourcesOf, type Service } from "@/model/service"
import { resourceOf } from "@/lib/status"

const UseShared = lazy(() => import("@/routes/service/use-shared"))
const DataEditor = lazy(() =>
  import("@/components/data-editor").then((m) => ({ default: m.DataEditor })),
)

type Revealed = Record<string, Schemas.SecretValue>

interface SecretState {
  values?: Revealed
  pending?: boolean
  problem?: ProblemBody
}

type Source = Schemas.ValueSource

export function VariablesTab({
  project,
  service,
  edges,
  refused,
}: {
  project: string
  service: Service
  edges: Edge[]
  refused: Schemas.Status[]
}) {
  const t = useT()
  // Revealed values never go into the query cache or storage.
  const [secrets, setSecrets] = useState<Record<string, SecretState>>({})
  const [raw, setRaw] = useState(false)
  const [editor, setEditor] = useState<{
    kind: "ConfigMap" | "Secret"
    name: string
    key?: string
  }>()
  const draft = useDraft()
  const planner = usePlanner(project)
  const managed = service.provenance.tool ?? undefined
  const gates = useGates(project)
  const editTip = (button: ReactElement) =>
    managed ? (
      <ManagedTip tool={managed}>{button}</ManagedTip>
    ) : (
      <GateTip gate={gates("changeServices")}>{button}</GateTip>
    )
  const workload = { kind: service.kind, name: service.name }
  const configMapList = useQuery(configMapsQuery(project))
  const configMaps = new Map((configMapList.data?.items ?? []).map((c) => [c.origin.name, c.data]))
  const named = new Map<string, string[]>()
  for (const edge of edges)
    for (const evidence of edge.evidence)
      if (evidence.type === "envValue") {
        const key = `${evidence.container}/${evidence.variable}`
        named.set(key, [...(named.get(key) ?? []), evidence.service])
      }

  const databases = useQuery(databasesQuery(project)).data?.items ?? []
  const [connecting, setConnecting] = useState(false)
  const targets = useTargets(project)
  const mayConnect =
    databases.some((d) => d.app) &&
    targets.some((s) => s.kind === service.kind && s.name === service.name)
  const containers = service.containers
  const envIn = (container: string) => containers.find((c) => c.name === container)?.env ?? []
  const databaseOf = (container: string, env: Schemas.EnvVar) =>
    databaseOfEnv(env, envIn(container), databases)
  const disconnector = usePlanner(project, undefined, true)
  const disconnectNote = (database: Database) =>
    t(
      "connect.disconnectNote",
      database.name,
      database.app?.secretName ?? database.connection.secretName,
    )
  const disconnect = (container: string, name: string) => {
    const found = disconnection(name, envIn(container), databases)
    if (!found) return
    disconnector.plan({
      title: t("connect.disconnectTitle", service.name, found.database.name),
      changes: [disconnectChange(service, container, found.names)],
      notes: [disconnectNote(found.database)],
    })
  }
  const rowMenu = (container: string, name: string) =>
    managed ? null : (
      <DisconnectMenu
        name={name}
        gate={gates("changeServices")}
        onDisconnect={() => disconnect(container, name)}
      />
    )
  const literal = containers.flatMap((c) =>
    c.env.filter((e) => e.source.kind === "Literal").map((e) => ({ container: c.name, env: e })),
  )
  const referenced = containers.flatMap((c) =>
    c.env.filter((e) => e.source.kind !== "Literal").map((e) => ({ container: c.name, env: e })),
  )
  const imported = containers.flatMap((c) =>
    c.importedEnv.map((i) => ({ container: c.name, imported: i })),
  )
  const envSecrets = envSecretsOf(service)
  const projectSecrets = (useQuery(projectQuery(project)).data?.resources ?? [])
    .filter((r) => r.kind === "Secret" && !r.name.startsWith("sh.helm.release."))
    .map((r) => r.name)
    .sort()
  const multi = containers.length > 1
  const [editing, setEditing] = useState<{ rows: EnvRow[]; text?: string }>()
  const nextId = useRef(0)
  const newId = () => `new-${nextId.current++}`
  const blankRow = (container = containers[0]?.name ?? ""): EnvRow => ({
    id: newId(),
    container,
    name: "",
    value: "",
    removed: false,
  })
  const [focus, setFocus] = useState<string>()
  /** `container/name` of the database variables read from a Secret that the editor removes. */
  const [dropped, setDropped] = useState<string[]>([])

  const reveal = async (name: string) => {
    setSecrets((previous) => ({ ...previous, [name]: { pending: true } }))
    try {
      const answer = await zeabur.revealSecret(project, name, { cache: "no-store" })
      // Being let in once means the earlier refusals no longer hold.
      setSecrets((previous) => ({
        ...Object.fromEntries(
          Object.entries(previous).filter(([, s]) => !(s.problem && isRefusal(s.problem))),
        ),
        [name]: { values: answer.values },
      }))
    } catch (error) {
      setSecrets((previous) => ({ ...previous, [name]: { problem: toProblem(error) } }))
    }
  }
  const hide = (name: string) =>
    setSecrets((previous) => {
      const next = { ...previous }
      delete next[name]
      return next
    })
  const refusedReveal = Object.entries(secrets).find(([, s]) => s.problem && isRefusal(s.problem))
  const listRefused = refused.some((u) => resourceOf(u) === "secrets")
  // Without the right to read Secrets, nothing offers to show their values.
  const locked = listRefused || refusedReveal !== undefined
  const anyShown = envSecrets.some((name) => secrets[name]?.values)
  const revealAll = () => {
    for (const name of envSecrets) if (!secrets[name]?.values) void reveal(name)
  }

  const valueOf = (env: Schemas.EnvVar): string | undefined => {
    const source = env.source
    if (source.kind === "Literal") return env.value ?? ""
    if (source.kind === "Secret" && source.name && source.key)
      return secrets[source.name]?.values?.[source.key]?.value
    if (source.kind === "ConfigMap" && source.name && source.key)
      return configMaps.get(source.name)?.[source.key]
    return undefined
  }

  const dotenv = [
    ...literal.map(({ env }) => `${env.name}=${quote(env.value ?? "")}`),
    ...referenced.map(({ env }) => {
      const value = valueOf(env)
      return `${env.name}=${value === undefined ? (env.source.kind === "Secret" ? "••••••••" : `# ${sourceWords(t, env.source)}`) : quote(value)}`
    }),
    ...imported.flatMap(({ imported: i }) => {
      const name = i.source.name ?? ""
      const entries =
        i.source.kind === "ConfigMap"
          ? Object.entries(configMaps.get(name) ?? {})
          : Object.entries(secrets[name]?.values ?? {}).map(
              ([k, v]) => [k, v.value] as [string, string],
            )
      return entries.length
        ? entries.map(([k, v]) => `${i.prefix ?? ""}${k}=${quote(v)}`)
        : [
            `# ${sourceWords(t, i.source, true)}${typeof i.keyCount === "number" ? `: ${t("vars.keys", i.keyCount)}` : ""}`,
          ]
    }),
  ].join("\n")

  const fromObjects = referenced.filter(
    ({ env }) => env.source.kind === "Secret" || env.source.kind === "ConfigMap",
  )
  const secretRefs = referenced.filter(({ env }) => env.source.kind === "Secret")
  const secretImports = imported.filter(({ imported: i }) => i.source.kind === "Secret")
  const fromCluster = referenced.filter(
    ({ env }) => env.source.kind !== "Secret" && env.source.kind !== "ConfigMap",
  )
  const pending = [
    ...fromObjects.flatMap(({ env }) => (env.pendingRestart ? [env.pendingRestart] : [])),
    ...imported.flatMap(({ imported: i }) => (i.pendingRestart ? [i.pendingRestart] : [])),
  ]
  const reloads =
    !service.configReload?.auto &&
    (service.kind === "Deployment" ||
      service.kind === "StatefulSet" ||
      service.kind === "DaemonSet")
  const restart = () =>
    planner.plan({
      title: t("title.restart", service.name),
      changes: [{ op: "restart", workload }],
    })
  const total =
    literal.length +
    referenced.length +
    imported.reduce((n, i) => n + (i.imported.keyCount ?? 0), 0)
  /** In the editor: the entries that hold a value or read a key; not a database's. */
  const editable = containers.flatMap((c) =>
    c.env
      .filter((e) => e.source.kind === "Literal" || (keyRefOf(e) && !databaseOf(c.name, e)))
      .map((e) => ({ container: c.name, env: e })),
  )
  const inEditor = (env: Schemas.EnvVar) =>
    editing !== undefined && editable.some((e) => e.env === env)
  const [query, setQuery] = useState("")
  const long = isLongList(literal.length + referenced.length + imported.length)
  const needle = long ? query.trim().toLowerCase() : ""
  const matches = (...texts: (string | null | undefined)[]) =>
    !needle || texts.some((text) => text?.toLowerCase().includes(needle))
  const shownLiteral = literal.filter(({ env }) => matches(env.name, env.value))
  const shownObjects = fromObjects.filter(
    ({ env }) => matches(env.name, env.source.name) && !inEditor(env),
  )
  const shownImported = imported.filter(({ imported: i }) => matches(i.prefix, i.source.name))
  const shownCluster = fromCluster.filter(({ env }) => matches(env.name))
  const secretCount = secretRefs.length + secretImports.length
  const elsewhere = [
    { id: "vars-secrets", count: secretCount, text: t("vars.alsoSecrets", secretCount) },
    {
      id: "vars-cluster",
      count: fromCluster.length,
      text: t("vars.alsoCluster", fromCluster.length),
    },
  ].filter((also) => also.count > 0)

  const startEditing = (add: boolean) => {
    const rows = startRows({
      entries: editable,
      staged: draft?.changes ?? [],
      workload,
      fallback: containers[0]?.name ?? "",
      newRow: blankRow,
    })
    const blank = add || rows.length === 0 ? blankRow() : undefined
    const all = blank ? [...rows, blank] : rows
    setEditing(raw && !multi ? { rows, text: toDotenv(rows) } : { rows: all })
    setDropped([])
    setFocus(blank?.id)
  }

  const taken = new Map<string, Set<string>>()
  for (const { container, env } of referenced.filter(({ env }) => !inEditor(env)))
    taken.set(container, new Set([...(taken.get(container) ?? []), env.name]))
  const parsed = editing?.text === undefined ? undefined : parseDotenv(editing.text)
  const effective =
    editing && parsed
      ? fromDotenv(editing.rows, containers[0]?.name ?? "", parsed.entries)
      : (editing?.rows ?? [])
  const problems = problemsOf(effective, taken)
  // Removing a database's variable in the editor disconnects it, with its MongoDB pair.
  const disconnects = containers.flatMap((c) => {
    const removed = [
      ...dropped
        .filter((key) => key.startsWith(`${c.name}/`))
        .map((key) => key.slice(c.name.length + 1)),
      ...removedFromEnv(effective, c.name),
    ]
    return removed.flatMap((name) => {
      const found = editing ? disconnection(name, c.env, databases) : undefined
      return found ? [{ container: c.name, ...found }] : []
    })
  })
  const going = new Set(disconnects.flatMap((d) => d.names.map((n) => `${d.container}/${n}`)))
  const dropRow = (container: string, name: string) => {
    const found = disconnection(name, envIn(container), databases)
    const names = found?.names ?? [name]
    const secretNames = names.filter(
      (n) => envIn(container).find((e) => e.name === n)?.source.kind === "Secret",
    )
    setDropped((d) => [...new Set([...d, ...secretNames.map((n) => `${container}/${n}`)])])
    setRows((rows) =>
      rows.map((r) =>
        r.container === container && r.was && names.includes(r.was.name)
          ? { ...r, removed: true }
          : r,
      ),
    )
  }
  const keepRow = (container: string, name: string) => {
    const names = disconnects.find((d) => d.container === container && d.names.includes(name))
      ?.names ?? [name]
    setDropped((d) => d.filter((key) => !names.some((n) => key === `${container}/${n}`)))
    setRows((rows) =>
      rows.map((r) =>
        r.container === container && r.was && names.includes(r.was.name)
          ? { ...r, removed: false }
          : r,
      ),
    )
  }
  const blocked =
    parsed && parsed.unread.length > 0
      ? t("vars.unread", parsed.unread)
      : problems.size > 0
        ? t("vars.blocked", problems.size)
        : undefined
  const held = editing
    ? containers.flatMap(({ name: container }): Schemas.Change[] => {
        const mine = changesOf(effective).find((c) => c.container === container)?.changes ?? []
        const extra = disconnects
          .filter((d) => d.container === container)
          .flatMap((d) => d.names)
          .filter((n, i, all) => all.indexOf(n) === i && !mine.some((e) => e.name === n))
          .map((name): Schemas.EnvEdit => ({ op: "remove", name }))
        const changes = [...extra, ...mine]
        return changes.length > 0 ? [{ op: "env", workload, container, changes }] : []
      })
    : undefined
  const knownSecrets = new Set([...projectSecrets, ...envSecrets])
  const takenKeys = takenKeysOf({ rows: effective, draft })
  const keyValue = keyValueOf(secrets, configMaps)
  const heldKeys = keyChanges(keyEditsOf(effective), existsIn(knownSecrets, configMaps))
  const notes = [...new Set(disconnects.map((d) => d.database))].map(disconnectNote)
  useHold(
    "variables",
    held
      ? {
          changes: [...held, ...heldKeys],
          blocked,
          editing: true,
          scope: { ops: ["env"], workload },
          notes: notes.length > 0 ? notes : undefined,
        }
      : undefined,
  )

  const setRows = (change: (rows: EnvRow[]) => EnvRow[]) =>
    setEditing((previous) => (previous ? { ...previous, rows: change(previous.rows) } : previous))
  const switchView = (next: "list" | "raw") => {
    if (!editing) {
      setRaw(next === "raw")
      return
    }
    if (next === "raw" && editing.text === undefined)
      setEditing({ rows: editing.rows, text: toDotenv(editing.rows) })
    if (next === "list" && editing.text !== undefined) {
      setEditing({ rows: effective })
      setRaw(false)
      return
    }
    setRaw(next === "raw")
  }
  const paste = (row: EnvRow, event: ClipboardEvent<HTMLInputElement>) => {
    const lines = pastedLines(event.clipboardData.getData("text"))
    if (!lines) return
    event.preventDefault()
    setRows((rows) => pasteInto(rows, row.id, lines, newId))
  }

  const secretToggle = (name: string) => (
    <SecretToggle
      name={name}
      state={secrets[name]}
      locked={locked}
      gate={gates("readSecrets")}
      onReveal={() => void reveal(name)}
      onHide={() => hide(name)}
    />
  )

  const sourceRow = ({ container, env }: { container: string; env: Schemas.EnvVar }) => {
    const value = valueOf(env)
    const secret = env.source.kind === "Secret" ? env.source.name : undefined
    const from = databaseOf(container, env)
    const removing = going.has(`${container}/${env.name}`)
    if (editing && from && removing)
      return (
        <li
          key={`${container}/${env.name}`}
          className="grid grid-cols-1 items-center gap-x-4 gap-y-1 py-2 sm:grid-cols-variable-actions"
        >
          <span
            className="min-w-0 break-all font-mono text-xs font-medium text-tertiary line-through"
            translate="no"
          >
            {env.name}
          </span>
          <span className="type-meta text-fail-strong">{t("vars.state.removed")}</span>
          <span className="flex min-w-0 items-center gap-1 sm:justify-end">
            <Button variant="ghost" size="xs" onClick={() => keepRow(container, env.name)}>
              <ArrowCounterClockwiseIcon aria-hidden="true" data-icon="inline-start" />
              {t("vars.undo")}
            </Button>
          </span>
        </li>
      )
    return (
      <li
        key={`${container}/${env.name}`}
        className="grid grid-cols-1 items-center gap-x-4 gap-y-1 py-2 sm:grid-cols-variable-actions"
      >
        <span className="min-w-0 break-all font-mono text-xs font-medium" translate="no">
          {env.name}
        </span>
        <span className="flex min-w-0 items-center gap-1">
          {value !== undefined ? (
            <>
              <span className="truncate font-mono text-xs" translate="no">
                {value}
              </span>
              <CopyButton value={value} />
            </>
          ) : secret ? (
            <Masked />
          ) : (
            <span className="text-xs text-muted-foreground">{t("vars.atRuntime")}</span>
          )}
          {secret ? secretToggle(secret) : null}
        </span>
        <span className="flex min-w-0 items-center gap-1 sm:max-w-72 sm:justify-end">
          {env.pendingRestart ? <PendingMark pending={env.pendingRestart} /> : null}
          {from ? (
            <>
              <FromDatabase project={project} database={from} detail={sourceWords(t, env.source)} />
              {editing ? (
                <Button
                  variant="muted"
                  size="icon-xs"
                  aria-label={t("edit.remove", env.name)}
                  title={t("edit.remove", env.name)}
                  onClick={() => dropRow(container, env.name)}
                >
                  <TrashIcon aria-hidden="true" />
                </Button>
              ) : (
                rowMenu(container, env.name)
              )}
            </>
          ) : (
            <>
              <SourceLink
                source={env.source}
                variable={env.name}
                onOpen={(kind, name) => setEditor({ kind, name, key: env.source.key ?? undefined })}
              />
              <StopReference
                env={env}
                container={container}
                multi={multi}
                editing={Boolean(editing)}
                managed={managed}
                gate={gates("changeServices")}
                planner={disconnector}
                workload={workload}
              />
            </>
          )}
        </span>
      </li>
    )
  }

  const importedRows = ({
    container,
    imported: i,
  }: {
    container: string
    imported: Schemas.ImportedEnv
  }) => {
    const name = i.source.name ?? ""
    const secret = i.source.kind === "Secret" && name ? name : undefined
    const c = containers.find((c) => c.name === container)
    const imports = (c?.importedEnv ?? []).map((other) => {
      const n = other.source.name ?? ""
      const keys = importedKeys(
        other,
        other.source.kind === "ConfigMap" ? configMaps.get(n) : undefined,
        other.source.kind === "Secret" ? secrets[n]?.values : undefined,
      )
      return { source: sourceWords(t, other.source, true), names: keys?.map((k) => k.name) }
    })
    const envNames = new Set((c?.env ?? []).map((e) => e.name))
    const at = (c?.importedEnv ?? []).indexOf(i)
    const unused = (variable: string) => {
      const by = overriddenBy(variable, at, envNames, imports)
      if (!by) return undefined
      return "env" in by ? t("vars.overriddenByEnv") : t("vars.overriddenBy", by.source)
    }
    return (
      <ImportedGroup
        unused={unused}
        key={`${container}/${i.origin.fieldPath ?? name}`}
        imported={i}
        data={i.source.kind === "ConfigMap" ? configMaps.get(name) : undefined}
        revealed={secret ? secrets[secret]?.values : undefined}
        toggle={secret ? secretToggle(secret) : null}
        onOpen={(kind, n) => setEditor({ kind, name: n })}
        stop={
          <StopImport
            imported={i}
            container={container}
            multi={multi}
            editing={Boolean(editing)}
            managed={managed}
            gate={gates("changeServices")}
            planner={planner}
            workload={workload}
          />
        }
      />
    )
  }

  const containerHeading = (name: string) => (
    <li
      key={`container/${name}`}
      className="pt-3 pb-1.5 font-mono type-meta text-muted-foreground"
      translate="no"
    >
      {name}
    </li>
  )
  /** Under a heading for each container when there are several. */
  const byContainer = <T extends { container: string }>(
    items: T[],
    row: (item: T, at: number) => ReactNode,
  ) =>
    items.flatMap((item, at) =>
      multi && items[at - 1]?.container !== item.container
        ? [containerHeading(item.container), row(item, at)]
        : [row(item, at)],
    )
  const configRows = objectRows(containers, shownObjects, shownImported, "ConfigMap")
  const secretGroup = objectRows(containers, shownObjects, shownImported, "Secret")
  const objectList = (rows: typeof configRows) =>
    rows.length === 0 ? null : (
      <ul className="flex flex-col divide-y">
        {byContainer(rows, ({ container, env, imported: i }) =>
          env ? sourceRow({ container, env }) : i ? importedRows({ container, imported: i }) : null,
        )}
      </ul>
    )

  const viewOptions = [
    {
      value: "list" as const,
      label: (
        <>
          <ListBulletsIcon className="size-3.5" aria-hidden="true" />
          {t("vars.list")}
        </>
      ),
    },
    {
      value: "raw" as const,
      label: (
        <>
          <BracketsCurlyIcon className="size-3.5" aria-hidden="true" />
          .env
        </>
      ),
    },
  ]
  const showRaw = editing ? editing.text !== undefined : raw
  const edited = editing ? editedCount(effective) : 0

  return (
    <div className="flex flex-col gap-4">
      <SectionHeader
        title={t("vars.title")}
        count={total > 0 ? total : undefined}
        description={t("vars.about")}
        action={
          <>
            {(editing && !multi) || (!editing && total > 0) ? (
              <Segmented
                label={t("vars.view")}
                value={showRaw ? "raw" : "list"}
                onChange={switchView}
                options={viewOptions}
              />
            ) : null}
            {editing || !mayConnect || managed ? null : (
              <ConnectButton gate={gates("changeServices")} onClick={() => setConnecting(true)} />
            )}
            {editing || !draft
              ? null
              : editTip(
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={Boolean(managed)}
                    onClick={() => startEditing(literal.length === 0)}
                  >
                    <PencilSimpleIcon aria-hidden="true" data-icon="inline-start" />
                    {t("vars.edit")}
                  </Button>,
                )}
            {connecting ? (
              <ConnectDrawer
                project={project}
                service={service}
                onClose={() => setConnecting(false)}
              />
            ) : null}
          </>
        }
      />
      <RefusedKinds errors={refused} line />
      {pending[0] ? (
        <RestartAlert
          pending={pending[0]}
          action={editTip(
            <Button variant="outline" size="sm" disabled={Boolean(managed)} onClick={restart}>
              {t("title.restart", service.name)}
            </Button>,
          )}
          settings={reloads ? settingsHref(project, service) : undefined}
        />
      ) : null}
      {refusedReveal?.[1].problem && !listRefused ? (
        <Refused refusal={refusedReveal[1].problem} what={t("refused.reveal")} line />
      ) : null}
      {envSecrets.map((name) => {
        const problem = secrets[name]?.problem
        return problem && !isRefusal(problem) ? (
          <Problem key={name} problem={problem} what={t("refused.reveal")} />
        ) : null
      })}

      {editing && editing.text !== undefined ? (
        <div className="flex flex-col gap-2">
          <Textarea
            mono
            size="sm"
            aria-label={t("vars.dotenv")}
            aria-invalid={blocked !== undefined}
            rows={Math.max(6, editing.text.split("\n").length + 1)}
            value={editing.text}
            onChange={(event) => setEditing({ rows: editing.rows, text: event.target.value })}
          />
          <DotenvHint rows={editing.rows} />
          {[...problems].map(([id, problem]) => {
            const row = effective.find((r) => r.id === id)
            return row ? (
              <p key={id} className="text-xs text-fail-strong">
                <span className="font-mono" translate="no">
                  {row.name || "="}
                </span>{" "}
                {problemText(t, problem)}
              </p>
            ) : null
          })}
        </div>
      ) : total === 0 && !editing ? (
        <Empty variant="outline" size="inline">
          <EmptyMedia variant="glyph">
            <KeyIcon aria-hidden="true" />
          </EmptyMedia>
          <EmptyHeader>
            <EmptyTitle>{t("vars.emptyTitle")}</EmptyTitle>
            <EmptyDescription>{t("vars.emptyBody")}</EmptyDescription>
          </EmptyHeader>
          {draft ? (
            <EmptyContent>
              {editTip(
                <Button
                  variant="outline"
                  size="sm"
                  disabled={Boolean(managed)}
                  onClick={() => startEditing(true)}
                >
                  <PlusIcon aria-hidden="true" data-icon="inline-start" />
                  {t("vars.add")}
                </Button>,
              )}
            </EmptyContent>
          ) : null}
        </Empty>
      ) : raw && !editing ? (
        <>
          <div className="relative rounded-lg border bg-muted/30">
            <span className="absolute top-2 right-2 flex items-center gap-1">
              {envSecrets.length === 0 ? null : anyShown ? (
                <Button
                  variant="muted"
                  size="icon-xs"
                  aria-label={t("vars.hideAll")}
                  title={t("vars.hideAll")}
                  onClick={() => setSecrets({})}
                >
                  <EyeSlashIcon aria-hidden="true" />
                </Button>
              ) : locked ? null : (
                <GateTip gate={gates("readSecrets")}>
                  <Button
                    variant="muted"
                    size="icon-xs"
                    aria-label={t("vars.revealAll")}
                    title={t("vars.revealAll")}
                    disabled={envSecrets.some((name) => secrets[name]?.pending)}
                    onClick={revealAll}
                  >
                    <EyeIcon aria-hidden="true" />
                  </Button>
                </GateTip>
              )}
              <CopyButton value={dotenv} />
            </span>
            <pre className="overflow-x-auto p-4 font-mono text-xs leading-6" translate="no">
              {dotenv || "# —"}
            </pre>
          </div>
        </>
      ) : (
        <>
          {long && !editing ? (
            <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
              <FilterField value={query} onChange={setQuery} label={t("vars.filter")} slash />
              {literal.length > 0 && elsewhere.length > 0 ? (
                <p className="type-meta text-secondary">
                  {t("vars.also")}
                  {elsewhere.map((part, i) => (
                    <span key={part.id}>
                      {i > 0 ? t("common.sep") : null}
                      <Button
                        variant="link"
                        size="xs"
                        onClick={() =>
                          document.getElementById(part.id)?.scrollIntoView({ block: "start" })
                        }
                      >
                        {part.text}
                      </Button>
                    </span>
                  ))}
                </p>
              ) : null}
            </div>
          ) : null}
          <div className="flex flex-col divide-y divide-v2-border overflow-hidden rounded-xl border border-v2-border bg-card">
            {editing ? (
              <VarGroup
                label={t("vars.envGroup")}
                action={
                  edited > 0 ? (
                    <span className="type-meta text-secondary">{t("vars.edited", edited)}</span>
                  ) : undefined
                }
              >
                <ul className="flex flex-col divide-y">
                  {editing.rows.map((row) => (
                    <EditRow
                      key={row.id}
                      row={row}
                      containers={multi ? containers.map((c) => c.name) : undefined}
                      problem={problems.get(row.id)}
                      focus={focus === row.id}
                      known={rowValue(row, keyValue)}
                      move={
                        <MoveButton
                          row={row}
                          project={project}
                          secrets={projectSecrets}
                          suggested={`${service.name}-env`}
                          taken={takenKeys}
                          known={rowValue(row, keyValue)}
                          onMove={(from) =>
                            setRows((rows) => moveRow(rows, row.id, from, keyValue))
                          }
                        />
                      }
                      source={
                        row.from ? (
                          <RowSource
                            from={row.from}
                            onEdit={() => setEditor(row.from)}
                            moved={row.moved}
                          />
                        ) : null
                      }
                      reveal={row.from?.kind === "Secret" ? secretToggle(row.from.name) : null}
                      onChange={(next) =>
                        row.removed && !next.removed && row.was
                          ? keepRow(row.container, row.was.name)
                          : setRows((rows) => rows.map((r) => (r.id === row.id ? next : r)))
                      }
                      onDrop={() => setRows((rows) => rows.filter((r) => r.id !== row.id))}
                      onPaste={(event) => paste(row, event)}
                    />
                  ))}
                </ul>
                <div className="flex flex-wrap items-center gap-x-3 gap-y-1 py-2">
                  <Button
                    variant="ghost"
                    size="xs"
                    onClick={() => {
                      const row = blankRow()
                      setRows((rows) => [...rows, row])
                      setFocus(row.id)
                    }}
                  >
                    <PlusIcon aria-hidden="true" data-icon="inline-start" />
                    {t("vars.addRow")}
                  </Button>
                  <span className="text-xs text-tertiary">{t("vars.pasteHint")}</span>
                </div>
                {objectList(configRows)}
              </VarGroup>
            ) : literal.length + configRows.length > 0 ? (
              <VarGroup label={t("vars.envGroup")} count={long ? literal.length : undefined}>
                <div className={cn(long && "max-h-90 overflow-y-auto")}>
                  {long ? (
                    <div
                      aria-hidden="true"
                      className="sticky top-0 z-raised grid grid-cols-variable gap-x-4 border-b bg-card py-1.5 type-meta text-muted-foreground max-sm:hidden"
                    >
                      <span>{t("vars.name")}</span>
                      <span>{t("vars.value")}</span>
                    </div>
                  ) : null}
                  {shownLiteral.length + configRows.length === 0 ? (
                    <p className="py-2 text-xs text-muted-foreground">{t("vars.noMatch")}</p>
                  ) : null}
                  <ul className="flex flex-col divide-y">
                    {byContainer(shownLiteral, ({ container, env }) => {
                      const targets = named.get(`${container}/${env.name}`) ?? []
                      const from = databaseOf(container, env)
                      return (
                        <li
                          key={`${container}/${env.name}`}
                          className={cn(
                            "grid grid-cols-1 items-center gap-x-4 gap-y-1 py-2 sm:grid-cols-variable",
                            entrance(createdKey.env(workload, env.name)),
                          )}
                        >
                          <span
                            className="min-w-0 break-all font-mono text-xs font-medium"
                            translate="no"
                          >
                            {env.name}
                          </span>
                          <span className="flex min-w-0 items-center gap-2">
                            <span
                              className="truncate font-mono text-xs"
                              translate="no"
                              title={env.value ?? ""}
                            >
                              {env.value}
                            </span>
                            <CopyButton value={env.value ?? ""} />
                            {from ? (
                              <span className="ml-auto flex shrink-0 items-center gap-1">
                                <FromDatabase project={project} database={from} />
                                {rowMenu(container, env.name)}
                              </span>
                            ) : null}
                            {targets.map((target) => (
                              <Tooltip key={target} content={t("vars.names", target)}>
                                <span className="ml-auto inline-flex shrink-0 items-center gap-1 type-meta text-muted-foreground">
                                  <ArrowRightIcon className="size-3" aria-hidden="true" />
                                  {target}
                                </span>
                              </Tooltip>
                            ))}
                          </span>
                        </li>
                      )
                    })}
                  </ul>
                </div>
                {objectList(configRows)}
              </VarGroup>
            ) : null}

            {secretGroup.length > 0 ? (
              <VarGroup
                id="vars-secrets"
                label={t("vars.secretGroup")}
                hint={
                  envSecrets.length > 0 ? (
                    <Hint label={t("vars.secretsHint")}>
                      {locked ? t("vars.lockedHint") : t("vars.revealHint")}
                    </Hint>
                  ) : undefined
                }
              >
                {objectList(secretGroup)}
              </VarGroup>
            ) : null}

            {shownCluster.length > 0 ? (
              <VarGroup id="vars-cluster" label={t("vars.fromCluster")}>
                <ul className="flex flex-col divide-y">{byContainer(shownCluster, sourceRow)}</ul>
              </VarGroup>
            ) : null}
          </div>
        </>
      )}
      <UseSharedEntry
        project={project}
        service={service}
        editing={Boolean(editing)}
        managed={managed}
        gate={gates("changeServices")}
      />
      {editor ? (
        <Suspense fallback={null}>
          <DataEditor
            project={project}
            kind={editor.kind}
            name={editor.name}
            highlight={editor.key}
            service={workload}
            onClose={() => setEditor(undefined)}
          />
        </Suspense>
      ) : null}
      {planner.dialog}
      {disconnector.dialog}
    </div>
  )
}

/** At phone width the label does not fit next to the other header actions. */
function ConnectButton({ gate, onClick }: { gate: Gate; onClick: () => void }) {
  const t = useT()
  return (
    <>
      <GateTip gate={gate} className="max-sm:hidden">
        <Button variant="outline" size="sm" className="max-sm:hidden" onClick={onClick}>
          <PlugsConnectedIcon aria-hidden="true" data-icon="inline-start" />
          {t("connect.addToService")}
        </Button>
      </GateTip>
      <GateTip gate={gate} className="sm:hidden">
        <Button
          variant="outline"
          size="icon-sm"
          className="sm:hidden"
          aria-label={t("connect.addToService")}
          onClick={onClick}
        >
          <PlugsConnectedIcon aria-hidden="true" />
        </Button>
      </GateTip>
    </>
  )
}

function StopImport({
  imported,
  container,
  multi,
  editing,
  managed,
  gate,
  planner,
  workload,
}: {
  imported: Schemas.ImportedEnv
  container: string
  multi: boolean
  editing: boolean
  managed: string | undefined
  gate: Gate
  planner: ReturnType<typeof usePlanner>
  workload: Schemas.WorkloadRef
}) {
  const t = useT()
  const name = imported.source.name
  if (editing || managed || imported.readOnly || !name) return null
  const stop = () =>
    planner.plan({
      title: t("useShared.stop", name),
      service: workload,
      changes: [
        {
          op: "envImport",
          workload,
          container: multi ? container : undefined,
          kind: imported.source.kind === "Secret" ? "Secret" : "ConfigMap",
          name,
          remove: true,
        },
      ],
    })
  return (
    <GateTip gate={gate}>
      <Button
        variant="muted"
        size="icon-xs"
        aria-label={t("useShared.stop", name)}
        title={t("useShared.stop", name)}
        onClick={stop}
      >
        <TrashIcon aria-hidden="true" />
      </Button>
    </GateTip>
  )
}

/** Removes a variable that reads one key of a config file or secret; the object stays. */
function StopReference({
  env,
  container,
  multi,
  editing,
  managed,
  gate,
  planner,
  workload,
}: {
  env: Schemas.EnvVar
  container: string
  multi: boolean
  editing: boolean
  managed: string | undefined
  gate: Gate
  planner: ReturnType<typeof usePlanner>
  workload: Schemas.WorkloadRef
}) {
  const t = useT()
  const source = env.source.name
  const shared = env.source.kind === "ConfigMap" || env.source.kind === "Secret"
  if (editing || managed || !shared || !source) return null
  const label = t("vars.removeReference", env.name, source)
  const stop = () =>
    planner.plan({
      title: label,
      service: workload,
      changes: [
        {
          op: "env",
          workload,
          container: multi ? container : undefined,
          changes: [{ op: "remove", name: env.name }],
        },
      ],
      summary: {
        lines: [
          t("vars.removeReferenceSaid", workload.name, env.name),
          t("vars.referenceKept", source),
        ],
        action: t("action.removeVariable"),
      },
    })
  return (
    <GateTip gate={gate}>
      <Button variant="muted" size="icon-xs" aria-label={label} title={label} onClick={stop}>
        <TrashIcon aria-hidden="true" />
      </Button>
    </GateTip>
  )
}

function UseSharedEntry({
  project,
  service,
  editing,
  managed,
  gate,
}: {
  project: string
  service: Service
  editing: boolean
  managed: string | undefined
  gate: Gate
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const sources = variableSourcesOf(useQuery(projectQuery(project)).data?.resources ?? [])
  if (editing || managed || sources.length === 0) return null
  return (
    <div>
      <GateTip gate={gate}>
        <Button variant="outline" size="sm" data-testid="use-shared" onClick={() => setOpen(true)}>
          <StackIcon aria-hidden="true" data-icon="inline-start" />
          {t("useShared.open")}
        </Button>
      </GateTip>
      {open ? (
        <Suspense fallback={null}>
          <UseShared project={project} service={service} onClose={() => setOpen(false)} />
        </Suspense>
      ) : null}
    </div>
  )
}

function DisconnectMenu({
  name,
  gate,
  onDisconnect,
}: {
  name: string
  gate: Gate
  onDisconnect: () => void
}) {
  const t = useT()
  return (
    <Menu>
      <MenuTrigger
        render={
          <Button variant="muted" size="icon-xs" aria-label={t("connect.actionsFor", name)} />
        }
      >
        <DotsThreeIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent align="end">
        <GatedMenuItem gate={gate} onClick={onDisconnect}>
          <PlugsIcon aria-hidden="true" />
          {t("connect.disconnect")}
        </GatedMenuItem>
      </MenuContent>
    </Menu>
  )
}

function EditRow({
  row,
  containers,
  problem,
  focus,
  known,
  move,
  source,
  reveal,
  onChange,
  onDrop,
  onPaste,
}: {
  row: EnvRow
  /** The containers a new row can go in, when there are several. */
  containers?: string[]
  problem?: RowProblem
  focus: boolean
  /** The value of the key a read-only row reads, when known. */
  known?: string
  /** Moves the row's value into a Secret key, and back. */
  move: ReactNode
  /** The key the row reads. */
  source: ReactNode
  /** Shows the value of a Secret key the row reads. */
  reveal: ReactNode
  onChange: (row: EnvRow) => void
  onDrop: () => void
  onPaste: (event: ClipboardEvent<HTMLInputElement>) => void
}) {
  const t = useT()
  const state = rowState(row)
  const label = row.was?.name || row.name
  if (state === "removed")
    return <RemovedRow row={row} onUndo={() => onChange({ ...row, removed: false })} />
  const problemId = `${row.id}-problem`
  return (
    <li className="grid grid-cols-2 items-start gap-x-4 gap-y-1 py-2 sm:grid-cols-variable-edit">
      <span className="col-span-2 flex min-w-0 flex-col gap-1 sm:col-span-1">
        {containers && !row.was ? (
          <Select
            size="sm"
            value={row.container}
            onValueChange={(container) => onChange({ ...row, container })}
            aria-label={t("vars.container")}
            items={containers.map((name) => ({ value: name, label: name }))}
          />
        ) : null}
        <Input
          size="sm"
          mono
          className="-ml-2.25"
          placeholder={t("vars.namePlaceholder")}
          aria-label={t("vars.name")}
          aria-invalid={problem !== undefined}
          aria-describedby={problem ? problemId : undefined}
          value={row.name}
          readOnly={keepsNameOf(row)}
          // oxlint-disable-next-line jsx-a11y/no-autofocus -- the row was added on request, to be typed in
          autoFocus={focus}
          onChange={(event) => onChange({ ...row, name: event.target.value })}
          onPaste={onPaste}
        />
        {problem ? (
          <span id={problemId} className="text-xs text-fail-strong">
            {problemText(t, problem)}
          </span>
        ) : containers && row.was ? (
          <span className="text-xs text-tertiary" translate="no">
            {row.container}
          </span>
        ) : null}
      </span>
      <ValueCell
        row={row}
        label={label}
        known={known}
        move={move}
        source={source}
        reveal={reveal}
        onChange={onChange}
      />
      <StateMark row={row} />
      <Button
        variant="muted"
        size="icon-xs"
        className="justify-self-end sm:justify-self-auto"
        aria-label={t("edit.remove", label)}
        title={t("edit.remove", label)}
        onClick={() => (row.was ? onChange({ ...row, removed: true }) : onDrop())}
      >
        <TrashIcon aria-hidden="true" />
      </Button>
    </li>
  )
}

function problemText(t: Translate, problem: RowProblem): string {
  return t(`vars.problem.${problem}`)
}

function PendingMark({ pending }: { pending: Schemas.PendingRestart }) {
  const t = useT()
  return (
    <Tooltip content={t("env.pendingRestartDetail", pending.pod)}>
      <span className="flex items-center gap-1 text-xs text-warn-strong">
        <ClockCounterClockwiseIcon className="size-3.5" aria-hidden="true" />
        <span className="sr-only">{t("env.pendingRestart")}</span>
      </span>
    </Tooltip>
  )
}

function VarGroup({
  id,
  label,
  count,
  hint,
  action,
  children,
}: {
  id?: string
  label: string
  count?: number
  hint?: ReactNode
  action?: ReactNode
  children: ReactNode
}) {
  return (
    <section id={id} className="flex scroll-mt-4 flex-col px-5 pt-3 pb-1">
      <div className="flex flex-wrap items-center gap-2 pb-1">
        <h3 className="type-meta font-medium text-secondary">
          {label}
          {count !== undefined ? (
            <span className="ml-1.5 text-muted-foreground">{count}</span>
          ) : null}
        </h3>
        {hint}
        {action ? <span className="ml-auto flex">{action}</span> : null}
      </div>
      {children}
    </section>
  )
}

/** A variable a database gives: its name, linking to it; the Secret and key behind it on hover. */
function FromDatabase({
  project,
  database,
  detail,
}: {
  project: string
  database: Database
  detail?: string
}) {
  const t = useT()
  const link = (
    <Link
      {...databaseLink(project, database)}
      className="inline-flex min-w-0 items-center gap-1 truncate type-meta text-secondary hover:underline"
    >
      <PlugsConnectedIcon className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
      <span className="truncate">{t("vars.fromDatabase", database.name)}</span>
    </Link>
  )
  return detail ? <Tooltip content={detail}>{link}</Tooltip> : link
}

function Masked() {
  return (
    // oxlint-disable-next-line ui/no-banned-class -- the bullets are spaced so their count reads at a glance
    <span className="font-mono text-xs tracking-widest text-muted-foreground" translate="no">
      ••••••••
    </span>
  )
}

/** Where a value comes from: for a config file or secret, its key and name, opening it to edit. */
function SourceLink({
  source,
  variable,
  whole = false,
  onOpen,
}: {
  source: Source
  /** The variable's own name; a key of the same name is not repeated. */
  variable?: string
  whole?: boolean
  onOpen: (kind: "ConfigMap" | "Secret", name: string) => void
}) {
  const t = useT()
  const words = sourceWords(t, source, whole)
  const kind = source.kind
  const name = source.name
  if ((kind !== "ConfigMap" && kind !== "Secret") || !name)
    return <span className="truncate text-xs text-secondary">{words}</span>
  const key = !whole && source.key && source.key !== variable ? source.key : undefined
  const Icon = kind === "Secret" ? KeyIcon : FileTextIcon
  return (
    <Tooltip
      content={
        <span className="flex flex-col">
          <span className="break-all">{words}</span>
          <span className="text-muted-foreground">{t("vars.editThere")}</span>
        </span>
      }
    >
      <Button
        variant="link"
        size="xs"
        className="max-w-full min-w-0 shrink"
        aria-label={words}
        onClick={() => onOpen(kind, name)}
      >
        <Icon className="text-muted-foreground" aria-hidden="true" />
        {key ? (
          <span className="truncate font-mono text-secondary" translate="no">
            {key}
          </span>
        ) : null}
        <span className="min-w-8 truncate text-muted-foreground" translate="no">
          {name}
        </span>
      </Button>
    </Tooltip>
  )
}

const fieldWords = {
  "metadata.name": "vars.field.podName",
  "metadata.namespace": "vars.field.namespace",
  "status.podIP": "vars.field.podIP",
  "status.hostIP": "vars.field.hostIP",
  "spec.nodeName": "vars.field.nodeName",
  "spec.serviceAccountName": "vars.field.serviceAccount",
  "limits.cpu": "vars.field.cpuLimit",
  "limits.memory": "vars.field.memoryLimit",
  "requests.cpu": "vars.field.cpuRequest",
  "requests.memory": "vars.field.memoryRequest",
} as const

type FieldKey = (typeof fieldWords)[keyof typeof fieldWords]

function sourceWords(t: Translate, source: Source, whole = false): string {
  const name = source.name ?? ""
  switch (source.kind) {
    case "Secret":
      return whole || !source.key
        ? t("vars.allOfSecret", name)
        : t("vars.inSecret", name, source.key)
    case "ConfigMap":
      return whole || !source.key
        ? t("vars.allOfConfig", name)
        : t("vars.inConfig", name, source.key)
    case "PodField":
    case "ResourceField": {
      const path = source.fieldPath ?? ""
      const key = (fieldWords as Record<string, FieldKey | undefined>)[path]
      return key ? t(key) : t("vars.field.other", path)
    }
    case "File":
      return t("vars.fromFile", source.fieldPath ?? name)
    case "Literal":
      return ""
  }
}

/** Shows or hides the values of one Secret; a lock when the person may not read Secrets. */
function SecretToggle({
  name,
  state,
  locked,
  gate,
  onReveal,
  onHide,
}: {
  name: string
  state: SecretState | undefined
  locked: boolean
  gate: Gate
  onReveal: () => void
  onHide: () => void
}) {
  const t = useT()
  if (state?.values)
    return (
      <Button
        variant="muted"
        size="icon-xs"
        aria-label={t("vars.hide", name)}
        title={t("vars.hide", name)}
        onClick={onHide}
      >
        <EyeSlashIcon aria-hidden="true" />
      </Button>
    )
  if (locked)
    return (
      <span className="inline-flex size-control-xs shrink-0 items-center justify-center text-muted-foreground">
        <LockSimpleIcon className="size-3.5" aria-hidden="true" />
      </span>
    )
  return (
    <GateTip gate={gate}>
      <Button
        variant="muted"
        size="icon-xs"
        aria-label={t("vars.reveal", name)}
        title={t("vars.reveal", name)}
        disabled={state?.pending}
        onClick={onReveal}
      >
        {state?.pending ? <Spinner /> : <EyeIcon aria-hidden="true" />}
      </Button>
    </GateTip>
  )
}

/** Pods still run with the old variables: restart them, or have the service restart by itself. */
function RestartAlert({
  pending,
  action,
  settings,
}: {
  pending: Schemas.PendingRestart
  action: ReactNode
  /** The settings section that turns on restarting by itself. */
  settings?: string
}) {
  const t = useT()
  const navigate = useNavigate()
  return (
    <Alert variant="warn" role="status">
      <ClockCounterClockwiseIcon aria-hidden="true" />
      <AlertDescription>
        <span className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
          <span className="min-w-0 flex-1">
            {t("env.pendingRestart")}
            {t("common.colon")}
            {t("env.pendingRestartDetail", pending.pod)}
          </span>
          {action}
          {settings ? (
            <Button variant="ghost" size="sm" onClick={() => void navigate({ href: settings })}>
              {t("env.restartByItself")}
            </Button>
          ) : null}
        </span>
      </AlertDescription>
    </Alert>
  )
}

const settingsHref = (project: string, service: Service) =>
  `/projects/${encodeURIComponent(project)}/services/${service.kind}/${encodeURIComponent(service.name)}?tab=settings#compute`

/** The variables a container reads from ConfigMaps or from Secrets, container by container. */
function objectRows<
  E extends { container: string; env: Schemas.EnvVar },
  I extends { container: string; imported: Schemas.ImportedEnv },
>(containers: { name: string }[], objects: E[], imported: I[], kind: "ConfigMap" | "Secret") {
  return containers.flatMap((c) => [
    ...objects
      .filter((o) => o.container === c.name && o.env.source.kind === kind)
      .map((o) => ({ ...o, imported: undefined })),
    ...imported
      .filter((o) => o.container === c.name && o.imported.source.kind === kind)
      .map((o) => ({ ...o, env: undefined })),
  ])
}

/** One `envFrom` import: a line naming the source, then each variable it gives. */
function ImportedGroup({
  unused,
  imported,
  data,
  revealed,
  toggle,
  onOpen,
  stop,
}: {
  /** Why a variable it gives is not used, when another source sets that name. */
  unused: (name: string) => string | undefined
  imported: Schemas.ImportedEnv
  data?: Record<string, string>
  revealed?: Revealed
  toggle: ReactNode
  onOpen: (kind: "ConfigMap" | "Secret", name: string) => void
  stop: ReactNode
}) {
  const t = useT()
  const keys = importedKeys(imported, data, revealed)
  const what = t(imported.source.kind === "Secret" ? "vars.everySecretKey" : "vars.everyConfigKey")
  return (
    <>
      <li className="flex flex-wrap items-center gap-x-2 gap-y-1 pt-2 pb-1">
        <SourceLink source={imported.source} whole onOpen={onOpen} />
        <span className="text-xs text-tertiary">
          {imported.prefix ? t("vars.everyKeyPrefixed", what, imported.prefix) : what}
        </span>
        <span className="ml-auto flex items-center gap-1">
          {imported.pendingRestart ? <PendingMark pending={imported.pendingRestart} /> : null}
          {toggle}
          {stop}
        </span>
      </li>
      {keys ? (
        keys.map((k) => <ImportedKeyRow key={k.key} entry={k} unused={unused(k.name)} />)
      ) : (
        <li className="grid grid-cols-1 items-center gap-x-4 gap-y-1 py-2 sm:grid-cols-variable-actions">
          <span className="text-xs text-muted-foreground">
            {t("vars.keys", imported.keyCount ?? 0)}
          </span>
        </li>
      )}
    </>
  )
}

function ImportedKeyRow({ entry, unused }: { entry: ImportedKey; unused?: string }) {
  const t = useT()
  return (
    <li className="grid grid-cols-1 items-center gap-x-4 gap-y-1 py-2 sm:grid-cols-variable-actions">
      <span
        className={cn(
          "min-w-0 break-all font-mono text-xs font-medium",
          unused && "text-tertiary line-through",
        )}
        translate="no"
      >
        {entry.name}
      </span>
      <span className="flex min-w-0 items-center gap-1">
        {entry.value !== undefined ? (
          <>
            <span className="truncate font-mono text-xs" translate="no">
              {entry.value}
            </span>
            <CopyButton value={entry.value} />
          </>
        ) : entry.binary ? (
          <span className="text-xs text-muted-foreground">{t("data.binary")}</span>
        ) : (
          <Masked />
        )}
      </span>
      {unused ? <span className="text-xs text-tertiary sm:text-right">{unused}</span> : null}
    </li>
  )
}

/** A row's value, to edit. A row that reads a key shows the key's value, dots for a Secret's
 * until shown, and names the key below with a link to edit it there. */
function ValueCell({
  row,
  label,
  known,
  move,
  source,
  reveal,
  onChange,
}: {
  row: EnvRow
  label: string
  known?: string
  move: ReactNode
  source: ReactNode
  reveal: ReactNode
  onChange: (row: EnvRow) => void
}) {
  const t = useT()
  const readOnly = row.from !== undefined && !row.moved
  return (
    <span className="col-span-2 -ml-2.25 flex min-w-0 flex-col gap-0.5 sm:col-span-1">
      <span className="flex min-h-8 min-w-0 items-center gap-1">
        {readOnly ? (
          <span className="min-w-0 flex-1 truncate pl-2.25 font-mono text-xs" translate="no">
            {known ?? "••••••••"}
          </span>
        ) : (
          <Input
            size="sm"
            mono
            className="min-w-0 flex-1"
            aria-label={t("vars.valueOf", label || t("vars.name"))}
            value={row.value}
            onChange={(event) => onChange({ ...row, value: event.target.value })}
          />
        )}
        {readOnly && known === undefined ? reveal : null}
        {move}
      </span>
      {source ? <span className="flex min-w-0 pl-1">{source}</span> : null}
    </span>
  )
}

/** Whether a Secret or ConfigMap of the project exists. */
const existsIn =
  (secrets: ReadonlySet<string>, configMaps: ReadonlyMap<string, unknown>) =>
  (kind: KeyRef["kind"], name: string) =>
    kind === "Secret" ? secrets.has(name) : configMaps.has(name)

/** A key's value, when known: a Secret's once it is shown. */
const keyValueOf =
  (
    secrets: Readonly<Record<string, SecretState>>,
    configMaps: ReadonlyMap<string, Readonly<Record<string, string>> | null | undefined>,
  ) =>
  (ref: KeyRef) =>
    ref.kind === "Secret"
      ? secrets[ref.name]?.values?.[ref.key]?.value
      : configMaps.get(ref.name)?.[ref.key]

/** The key a row reads, with a link to edit it in its Secret or ConfigMap. */
function RowSource({
  from,
  moved,
  onEdit,
}: {
  from: KeyRef
  /** Moving into the key here: there is nothing to edit there yet. */
  moved?: boolean
  onEdit: () => void
}) {
  const t = useT()
  return (
    <span className="flex min-w-0 items-center gap-2">
      <span className="truncate text-xs text-secondary" translate="no">
        {sourceWords(t, from)}
      </span>
      {moved ? null : (
        <Button variant="link" size="xs" onClick={onEdit}>
          {t(from.kind === "Secret" ? "vars.editInSecret" : "vars.editInConfig")}
        </Button>
      )}
    </span>
  )
}

function DotenvHint({ rows }: { rows: readonly EnvRow[] }) {
  const t = useT()
  return (
    <p className="text-xs text-secondary">
      {t("vars.dotenvHint")}
      {rows.some((r) => r.from) ? ` ${t("vars.dotenvRefs")}` : null}
    </p>
  )
}

function RemovedRow({ row, onUndo }: { row: EnvRow; onUndo: () => void }) {
  const t = useT()
  return (
    <li className="grid grid-cols-2 items-center gap-x-4 gap-y-1 py-2 sm:grid-cols-variable-edit">
      <span
        className="col-span-2 truncate font-mono text-xs text-tertiary line-through sm:col-span-1"
        translate="no"
      >
        {row.was?.name}
      </span>
      <span
        className="col-span-2 truncate font-mono text-xs text-tertiary line-through sm:col-span-1"
        translate="no"
      >
        {row.was?.from?.kind === "Secret" ? "••••••••" : row.was?.value}
      </span>
      <span className="type-meta text-fail-strong">{t("vars.state.removed")}</span>
      <Button
        variant="ghost"
        size="xs"
        className="justify-self-end sm:justify-self-auto"
        onClick={onUndo}
      >
        <ArrowCounterClockwiseIcon aria-hidden="true" data-icon="inline-start" />
        {t("vars.undo")}
      </Button>
    </li>
  )
}

/** Whether a row is added or changed. */
function StateMark({ row }: { row: EnvRow }) {
  const t = useT()
  const state = rowState(row)
  return (
    <span
      className={cn(
        "self-center type-meta sm:self-start sm:pt-1",
        state === "added" ? "text-ok-strong" : state === "changed" ? "text-warn-strong" : "",
      )}
    >
      {state === "added" && (row.name || row.value)
        ? t("vars.state.added")
        : state === "changed"
          ? t("vars.state.changed")
          : null}
    </span>
  )
}
