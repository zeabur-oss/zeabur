import { useQuery } from "@tanstack/react-query"
import { Link } from "@tanstack/react-router"
import { lazy, Suspense, useState } from "react"
import { toast } from "sonner"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import DotsThreeIcon from "~icons/ph/dots-three"
import PlusIcon from "~icons/ph/plus"
import StackIcon from "~icons/ph/stack"
import TextAlignLeftIcon from "~icons/ph/text-align-left"

import { toProblem, reading, type Schemas } from "@/api/client"
import { configMapsQuery, databasesQuery, projectQuery } from "@/api/queries"
import { ManagedTip, Segmented } from "@/components/bits"
import { ConnectDrawer, useTargets } from "@/components/connect"
import { FilterField } from "@/components/filter-field"
import { GatedMenuItem, useGates } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { isRefusal, Refused, RefusedKinds } from "@/components/refused"
import { useT, type Translate } from "@/i18n"
import { copyText } from "@/lib/copy"
import { serviceLink } from "@/lib/place"
import { resourceOf } from "@/lib/status"
import { disconnectChange, disconnection } from "@/model/connect"
import type { Edge } from "@/model/connections"
import type { Database } from "@/model/databases"
import { quote, type EnvRow, type KeyRef } from "@/model/env-edit"
import { groupVariables } from "@/model/env-groups"
import { importedKeys } from "@/model/imported-keys"
import { isLongList } from "@/model/lists"
import { envSecretsOf, variableSourcesOf, type Service } from "@/model/service"
import { MoveDialog } from "@/routes/service/move-to-secret"
import { useEnvEditor, type EnvEditor } from "@/routes/service/use-env-editor"
import { useSecretValues } from "@/routes/service/use-secret-values"
import { ConnectButton } from "@/routes/service/variable-connections"
import { useVariables, VariablesContext, type Variables } from "@/routes/service/variable-context"
import { ObjectFrame, OwnGroup, SystemGroup } from "@/routes/service/variable-groups"
import { existsIn, keyValueOf, sourceWords } from "@/routes/service/variable-sources"
import { VariableText } from "@/routes/service/variable-text"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@zeabur-oss/design-system/components/menu"

const DataEditor = lazy(() =>
  import("@/components/data-editor").then((m) => ({ default: m.DataEditor })),
)
const UseShared = lazy(() => import("@/routes/service/use-shared"))

interface TabProps {
  project: string
  service: Service
  edges: Edge[]
  refused: Schemas.Status[]
}

/** The ConfigMaps by name. A refusal is not in `failure`: the page says it for all its kinds. */
function useConfigMaps(project: string) {
  const read = reading(useQuery(configMapsQuery(project)))
  const problem = read.state === "failed" ? toProblem(read.error) : undefined
  return {
    configMaps: new Map(
      read.state === "known" ? read.data.items.map((c) => [c.origin.name, c.data]) : [],
    ),
    listed: read.state === "known",
    failure: problem && !isRefusal(problem) ? problem : undefined,
  }
}

/** What the rows share, and the dialogs they open. */
function useVariablesOf({ project, service, edges, refused }: TabProps) {
  const t = useT()
  const gates = useGates(project)
  const listRefused = refused.some((u) => resourceOf(u) === "secrets")
  const secrets = useSecretValues(project, envSecretsOf(service), listRefused)
  const { configMaps, listed, failure } = useConfigMaps(project)
  const databasesRead = reading(useQuery(databasesQuery(project)))
  const databases = databasesRead.state === "known" ? databasesRead.data.items : []
  const projectSecrets = useProjectSecrets(project)
  const valueOf = keyValueOf(secrets.states, configMaps)
  const disconnectNote = (database: Database) =>
    t(
      "connect.disconnectNote",
      database.name,
      database.app?.secretName ?? database.connection.secretName,
    )
  const editor = useEnvEditor({
    service,
    databases,
    exists: existsIn(
      new Set([...projectSecrets, ...secrets.names]),
      listed ? configMaps : undefined,
    ),
    valueOf,
    disconnectNote,
  })
  const [query, setQuery] = useState("")
  const needle = query.trim().toLowerCase()
  const [object, openObject] = useState<{ kind: KeyRef["kind"]; name: string; key?: string }>()
  const [moving, askMove] = useState<string>()
  const disconnector = usePlanner(project, undefined, true)
  const disconnect = (container: string, name: string) => {
    const env = service.containers.find((c) => c.name === container)?.env ?? []
    const found = disconnection(name, env, databases)
    if (!found) return
    disconnector.plan({
      title: t("connect.disconnectTitle", service.name, found.database.name),
      changes: [disconnectChange(service, container, found.names)],
      notes: [disconnectNote(found.database)],
    })
  }
  const targets = targetsBy(edges)

  const variables: Variables = {
    project,
    service,
    multi: service.containers.length > 1,
    editor,
    secrets,
    configMaps,
    databases,
    databasesUnread: databasesRead.state === "failed",
    valueOf,
    editable: !service.provenance.tool,
    change: gates("changeServices"),
    readSecrets: gates("readSecrets"),
    targetsOf: (container, name) => targets.get(`${container}/${name}`) ?? [],
    matches: (...words) => !needle || words.some((word) => word?.toLowerCase().includes(needle)),
    query,
    clearQuery: () => setQuery(""),
    openObject,
    disconnect,
    askMove,
  }
  const row = editor.rows.find(({ id }) => id === moving)
  const dialogs = (
    <>
      {object ? (
        <Suspense fallback={null}>
          <DataEditor
            project={project}
            kind={object.kind}
            name={object.name}
            highlight={object.key}
            service={{ kind: service.kind, name: service.name }}
            onClose={() => openObject(undefined)}
          />
        </Suspense>
      ) : null}
      {row ? (
        <MoveRow
          variables={variables}
          row={row}
          secrets={projectSecrets}
          onClose={() => askMove(undefined)}
        />
      ) : null}
      {disconnector.dialog}
    </>
  )
  return {
    variables,
    dialogs,
    listRefused,
    configMapsFailure: failure,
    query,
    setQuery,
  }
}

/** Asks which key of which Secret a row's value moves into. */
function MoveRow({
  variables: { project, service, editor },
  row,
  secrets,
  onClose,
}: {
  variables: Variables
  row: EnvRow
  secrets: string[]
  onClose: () => void
}) {
  return (
    <MoveDialog
      project={project}
      variable={row.name.trim()}
      secrets={secrets}
      suggested={`${service.name}-env`}
      taken={editor.takenKeys}
      onClose={onClose}
      onMove={(to) => {
        onClose()
        editor.move(row.id, to)
      }}
    />
  )
}

/** The Secrets of the project a person can move a value into. */
const useProjectSecrets = (project: string) =>
  (useQuery(projectQuery(project)).data?.resources ?? [])
    .filter((r) => r.kind === "Secret" && !r.name.startsWith("sh.helm.release."))
    .map((r) => r.name)
    .toSorted()

/** The services each variable's value names, by `container/variable`. */
function targetsBy(edges: Edge[]) {
  const targets = new Map<string, { kind: string; name: string }[]>()
  for (const edge of edges) {
    const [kind = "", name = ""] = edge.to.split("/")
    for (const evidence of edge.evidence)
      if (evidence.type === "envValue") {
        const key = `${evidence.container}/${evidence.variable}`
        targets.set(key, [...(targets.get(key) ?? []), { kind, name }])
      }
  }
  return targets
}

export function VariablesTab(props: TabProps) {
  const { project, service, refused } = props
  const t = useT()
  const { variables, dialogs, listRefused, configMapsFailure, query, setQuery } =
    useVariablesOf(props)
  const { editor, secrets } = variables
  const [asText, setAsText] = useState(false)
  const planner = usePlanner(project)
  const groups = groupVariables(service, editor.rows)
  const count = editor.rows.length + groups.system.length
  const long = isLongList(count + groups.objects.length)
  return (
    <VariablesContext value={variables}>
      <div className="flex flex-col gap-5">
        <Toolbar
          asText={asText}
          onAsText={(next) => {
            if (next) editor.close()
            else editor.leaveText()
            setAsText(next)
          }}
        />
        <RefusedKinds errors={refused} line />
        <RestartAlert planner={planner} />
        {secrets.refusal && !listRefused ? (
          <Refused refusal={secrets.refusal} what={t("refused.reveal")} line />
        ) : null}
        {configMapsFailure && groups.objects.some((g) => g.kind === "ConfigMap") ? (
          <Problem problem={configMapsFailure} />
        ) : null}
        {secrets.failures.map((problem, at) => (
          <Problem key={at} problem={problem} what={t("refused.reveal")} />
        ))}
        {asText ? (
          <VariableText others={textOf(t, variables)} />
        ) : (
          <>
            {long ? (
              <FilterField value={query} onChange={setQuery} label={t("vars.filter")} slash />
            ) : null}
            <OwnGroup rows={groups.own} />
            {groups.objects.map((group) => (
              <ObjectFrame key={`${group.kind}/${group.name}`} group={group} planner={planner} />
            ))}
            <SystemGroup items={groups.system} />
          </>
        )}
      </div>
      {dialogs}
      {planner.dialog}
    </VariablesContext>
  )
}

/** The view on the left, what adds variables on the right. */
function Toolbar({ asText, onAsText }: { asText: boolean; onAsText: (asText: boolean) => void }) {
  const t = useT()
  const { project, service, databases, databasesUnread, editor, change } = useVariables()
  const tool = service.provenance.tool ?? undefined
  const targets = useTargets(project)
  const [connecting, setConnecting] = useState(false)
  const mayConnect =
    !tool &&
    (databasesUnread || databases.some((d) => d.app)) &&
    targets.some((s) => s.kind === service.kind && s.name === service.name)
  return (
    <div className="flex flex-wrap items-center justify-between gap-3">
      <Segmented
        label={t("vars.view")}
        value={asText ? "text" : "list"}
        onChange={(view) => onAsText(view === "text")}
        options={[
          { value: "list", label: t("vars.list") },
          { value: "text", label: ".env" },
        ]}
      />
      <div className="flex items-center gap-2">
        <OptionsMenu />
        {mayConnect ? <ConnectButton gate={change} onClick={() => setConnecting(true)} /> : null}
        <ManagedTip tool={tool} gate={change}>
          <Button size="sm" disabled={tool !== undefined} onClick={() => addRow(editor, onAsText)}>
            <PlusIcon aria-hidden="true" data-icon="inline-start" />
            {t("vars.add")}
          </Button>
        </ManagedTip>
      </div>
      {connecting ? (
        <ConnectDrawer project={project} service={service} onClose={() => setConnecting(false)} />
      ) : null}
    </div>
  )
}

function addRow(editor: EnvEditor, onAsText: (asText: boolean) => void) {
  onAsText(false)
  editor.add()
}

function OptionsMenu() {
  const t = useT()
  const variables = useVariables()
  const { project, service, editor, editable, change } = variables
  const [sharing, setSharing] = useState(false)
  const sources = variableSourcesOf(useQuery(projectQuery(project)).data?.resources ?? [])
  const all = [editor.text, textOf(t, variables)].filter(Boolean).join("\n")
  return (
    <>
      <Menu>
        <MenuTrigger
          render={<Button variant="outline" size="icon-sm" aria-label={t("vars.options")} />}
        >
          <DotsThreeIcon aria-hidden="true" />
        </MenuTrigger>
        <MenuContent align="end">
          {editable && sources.length > 0 ? (
            <GatedMenuItem gate={change} testid="use-shared" onClick={() => setSharing(true)}>
              <StackIcon aria-hidden="true" />
              {t("useShared.open")}
            </GatedMenuItem>
          ) : null}
          <MenuItem
            disabled={all === ""}
            onClick={() => void copyText(all, () => toast.success(t("common.copied")))}
          >
            <TextAlignLeftIcon aria-hidden="true" />
            {t("vars.copyAll")}
          </MenuItem>
        </MenuContent>
      </Menu>
      {sharing ? (
        <Suspense fallback={null}>
          <UseShared project={project} service={service} onClose={() => setSharing(false)} />
        </Suspense>
      ) : null}
    </>
  )
}

/** The variables read from elsewhere as `.env` lines; a hidden value stays hidden. */
function textOf(t: Translate, { service, configMaps, secrets, valueOf }: Variables): string {
  const reference = (env: Schemas.EnvVar) => {
    const { kind, name, key } = env.source
    if ((kind !== "Secret" && kind !== "ConfigMap") || !name || !key)
      return `${env.name}=# ${sourceWords(t, env.source)}`
    const value = valueOf({ kind, name, key })
    return `${env.name}=${value === undefined ? "••••••••" : quote(value)}`
  }
  const whole = (imported: Schemas.ImportedEnv) => {
    const { kind, name } = imported.source
    const keys = importedKeys(
      imported,
      kind === "ConfigMap" ? configMaps.get(name ?? "") : undefined,
      kind === "Secret" ? secrets.states[name ?? ""]?.values : undefined,
    )
    if (!keys?.some((entry) => entry.value !== undefined))
      return [
        `# ${sourceWords(t, imported.source, true)}${typeof imported.keyCount === "number" ? `: ${t("vars.keys", imported.keyCount)}` : ""}`,
      ]
    return keys.flatMap((entry) =>
      entry.value === undefined ? [] : [`${entry.name}=${quote(entry.value)}`],
    )
  }
  return service.containers
    .flatMap((c) => [
      ...c.env.filter((env) => env.source.kind !== "Literal").map(reference),
      ...c.importedEnv.flatMap(whole),
    ])
    .join("\n")
}

/** Pods still run with the old variables: restart them, or have the service restart by itself. */
function RestartAlert({ planner }: { planner: ReturnType<typeof usePlanner> }) {
  const t = useT()
  const { project, service, change } = useVariables()
  const tool = service.provenance.tool ?? undefined
  const pending = service.containers
    .flatMap((c) => [...c.env, ...c.importedEnv])
    .find((variable) => variable.pendingRestart)?.pendingRestart
  if (!pending) return null
  const restarts = ["Deployment", "StatefulSet", "DaemonSet"].includes(service.kind)
  const title = t("title.restart", service.name)
  const restart = () =>
    planner.plan({
      title,
      changes: [{ op: "restart", workload: { kind: service.kind, name: service.name } }],
    })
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
          <ManagedTip tool={tool} gate={change}>
            <Button variant="outline" size="sm" disabled={tool !== undefined} onClick={restart}>
              {title}
            </Button>
          </ManagedTip>
          {restarts && !service.configReload?.auto ? (
            <Button
              variant="ghost"
              size="sm"
              render={<Link {...serviceLink(project, service, { tab: "compute" })} />}
            >
              {t("env.restartByItself")}
            </Button>
          ) : null}
        </span>
      </AlertDescription>
    </Alert>
  )
}
