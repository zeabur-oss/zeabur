import { keepPreviousData, useQuery } from "@tanstack/react-query"
import { useNavigate, useRouter } from "@tanstack/react-router"
import { useId, useState, type ReactNode } from "react"

import { TrimmedInput } from "@/components/form-field"
import { toProblem } from "@/api/client"
import { capabilitiesQuery, clusterQuery } from "@/api/queries/cluster"
import { composeConversionQuery, templatesQuery } from "@/api/queries/create"
import { creatableQuery } from "@/api/queries/objects"
import { databasesQuery, objectStorageQuery } from "@/api/queries/databases"
import { useCheck, type Check } from "@/components/add/check"
import { CreateForm, madeDomain } from "@/components/add/create-form"
import type { Made } from "@/components/add/deploy-layout"
import { useSettled } from "@/components/add/image-port"
import { useStoreNames, useTakenNames } from "@/components/add/taken"
import { useGates } from "@/components/gate"
import { useDeploy } from "@/components/plan/deploy"
import type { PlanAsk } from "@/components/plan/planner"
import { TextFile } from "@/components/text-file"
import { useT, type Translate } from "@/i18n"
import {
  composeChange,
  composeChoices,
  differences,
  imageServices,
  managedOffer,
  type ComposeChoices,
  type ComposeService,
  type Conversion,
  type Difference,
  type KeptReason,
  type Managed,
} from "@/model/compose"
import { creatable, engineName } from "@/model/databases"
import { missingTemplate, unfinishedRequirement, type TemplateFor } from "@/model/database-create"
import {
  hostProblem,
  servedPortProblem,
  imageOptions,
  rightsOf,
  serviceNameProblem,
  suggestedHost,
} from "@/model/image-service"
import { Card, CardRow, SectionLabel } from "@zeabur-oss/design-system/components/card"
import { Label } from "@zeabur-oss/design-system/components/label"
import { Switch } from "@zeabur-oss/design-system/components/switch"
import { providerState, type ProviderState } from "@/lib/status"

type Finding = ComposeService["findings"][number]
type Offer = ReturnType<typeof managedOffer>
type Files = Record<string, string>

/** What the project allows and has, for the choices of each service. */
function useComposeContext(project: string) {
  const domains = useQuery(clusterQuery).data?.domains ?? {}
  const options = imageOptions(rightsOf(useQuery(creatableQuery(project)).data))
  const operators = useQuery(databasesQuery(project)).data?.operators ?? []
  const store = useQuery(objectStorageQuery(project)).data
  const templates = useQuery(templatesQuery).data?.items ?? []
  const gates = useGates(project)
  const databases = gates("changeDatabases").open
  const objectStorage = gates("changeObjectStorage").open
  const mayCreate = (engine: Managed) => (engine === "objectStorage" ? objectStorage : databases)
  const taken = { services: useTakenNames(project), stores: useStoreNames(project) }
  const installations = useQuery(capabilitiesQuery).data?.items.flatMap((c) => c.installations)
  const states = providerStates(
    operators,
    store,
    (engine) =>
      missingTemplate(engine, templates) ||
      unfinishedRequirement(engine, templates, installations) !== undefined,
  )
  return { domains, options, states, mayCreate, taken }
}

/** Each engine the project can make, and whether its operator is ready. One is offered
 * once Zeabur has its template and the template's component is fully installed. */
export function providerStates(
  operators: Parameters<typeof creatable>[0],
  store: { error?: Parameters<typeof providerState>[0] } | undefined,
  blocked: (engine: TemplateFor) => boolean,
) {
  const states: Partial<Record<Managed, ProviderState>> = {}
  for (const o of creatable(operators))
    if (!blocked(o.engine)) states[o.engine] = providerState(o.error)
  if (store && !blocked("objectStorage")) states.objectStorage = providerState(store.error)
  return states
}

/** The file as the server reads it, once its text stops changing. While a change is read, the
 * services of the last text stay. */
function useConversion(project: string, yaml: string, envFiles: Files) {
  const key = JSON.stringify([yaml, envFiles])
  const settled = useSettled(key)
  const [text, files] = JSON.parse(settled) as [string, Files]
  const empty = yaml.trim() === ""
  const query = useQuery({
    ...composeConversionQuery(project, { yaml: text, envFiles: files }),
    enabled: !empty && settled === key,
    placeholderData: keepPreviousData,
  })
  return {
    conversion: empty ? undefined : query.data,
    error: !empty && settled === key ? query.error : null,
    reading: !empty && (settled !== key || query.isPending || query.isPlaceholderData),
  }
}

/** What each service offers, and what the person chose for it. */
function useChoices(
  conversion: Conversion | undefined,
  { states, mayCreate, options }: ReturnType<typeof useComposeContext>,
) {
  const [unmanaged, setUnmanaged] = useState<ReadonlySet<string>>(new Set())
  const [published, setPublished] = useState<ReadonlyMap<string, string>>(new Map())
  const services = conversion?.services ?? []
  const offers = new Map(services.map((s) => [s.name, managedOffer(s, states, mayCreate)]))
  const managed = services
    .filter((s) => offersEngine(offers.get(s.name)) && !unmanaged.has(s.name))
    .map((s) => s.name)
  const choices = composeChoices(options.publicUrl ? services : [], new Set(managed), published)
  const offered = services.filter((s) => offersEngine(offers.get(s.name))).map((s) => s.name)
  const setAll = (on: boolean) => setUnmanaged(new Set(on ? [] : offered))
  return {
    offers,
    offered,
    choices,
    chosen: [unmanaged, published],
    setUnmanaged,
    setAll,
    setPublished,
  }
}

/** For each service an operator would make: how it differs from the Compose service. */
function differencesOf(
  conversion: Conversion | undefined,
  offers: Map<string, Offer>,
): Map<string, Difference[]> {
  const out = new Map<string, Difference[]>()
  for (const service of conversion?.services ?? []) {
    if (offersEngine(offers.get(service.name))) out.set(service.name, differences(service))
  }
  return out
}

/** "Docker Compose": the server reads the file, and creates its services with the choices made here
 * in one plan. */
export function ComposeForm({ project }: { project: string }) {
  const t = useT()
  const navigate = useNavigate()
  const router = useRouter()
  const context = useComposeContext(project)
  const [yaml, setYaml] = useState("")
  const [envFiles, setEnvFiles] = useState<Files>({})
  const { conversion, error, reading } = useConversion(project, yaml, envFiles)
  const { offers, offered, choices, chosen, setUnmanaged, setAll, setPublished } = useChoices(
    conversion,
    context,
  )
  const diffs = differencesOf(conversion, offers)
  const made = (conversion?.services ?? []).filter((s) => s.image)
  const problems = problemsOf(t, conversion?.services, choices, context.taken)
  const check = useCheck(reading || !!error || made.length === 0 || problems.size > 0)
  const place = { to: "/projects/$project", params: { project } } as const
  const deployment = useDeploy(project, () => void navigate(place))
  const ask = (): PlanAsk => ({
    title: t("add.composePlan", made.length),
    via: "compose",
    view: router.buildLocation(place).href,
    changes: conversion ? [composeChange({ yaml, envFiles }, choices)] : [],
    notes: conversion ? notesOf(t, conversion, offers, diffs, choices.managed, envFiles) : [],
  })
  return (
    <CreateForm
      project={project}
      check={check}
      ask={ask}
      deployment={deployment}
      read={{ pending: reading, typed: [yaml, envFiles, ...chosen] }}
      action={t("action.deploy")}
      made={madeOf(t, made, offers, choices, context.domains)}
      below={
        conversion ? (
          <Services
            project={project}
            conversion={conversion}
            offers={offers}
            offered={offered.length}
            diffs={diffs}
            choices={choices}
            suffix={context.domains.suffixes?.[0]}
            publicUrl={context.options.publicUrl}
            problems={check.tried ? problems : new Map()}
            onManaged={(name, on) => setUnmanaged((names) => toggled(names, name, !on))}
            onAll={setAll}
            onHost={(name, host) => setPublished((hosts) => withHost(hosts, name, host))}
          />
        ) : null
      }
    >
      <ComposeFiles
        yaml={yaml}
        onYaml={setYaml}
        error={error}
        check={check}
        conversion={conversion}
        envFiles={envFiles}
        onEnvFile={(path, text) => setEnvFiles((files) => ({ ...files, [path]: text }))}
      />
    </CreateForm>
  )
}

/** The file, and the `env_file`s it names. */
function ComposeFiles({
  yaml,
  onYaml,
  error,
  check,
  conversion,
  envFiles,
  onEnvFile,
}: {
  yaml: string
  onYaml: (yaml: string) => void
  error: unknown
  check: Check
  conversion: ReturnType<typeof useConversion>["conversion"]
  envFiles: Files
  onEnvFile: (path: string, text: string) => void
}) {
  const t = useT()
  return (
    <>
      <TextFile
        label={t("add.composeFile")}
        hint={t("add.composeHint")}
        upload={t("add.composeUpload")}
        value={yaml}
        rows={10}
        placeholder={"services:\n  web:\n    image: ghcr.io/acme/web:1.4"}
        errors={
          error
            ? [toProblem(error).detail]
            : check.shown(yaml.trim() === "", () => t("add.problem.compose"))
        }
        onChange={onYaml}
        autoFocus
      />
      <EnvFiles conversion={conversion} files={envFiles} onChange={onEnvFile} />
    </>
  )
}

/** Each service of the file, as what runs it, and the domains it gets; before a file is read, that
 * they will be listed. */
function madeOf(
  t: Translate,
  services: ComposeService[],
  offers: Map<string, Offer>,
  { managed, published }: ComposeChoices,
  domains: Parameters<typeof madeDomain>[2],
): Made[] {
  if (services.length === 0)
    return [{ name: t("deploy.composeServices"), detail: t("deploy.composeLater") }]
  return services.flatMap((service) => {
    const offer = offers.get(service.name)
    if (managed.has(service.name) && offersEngine(offer))
      return [{ name: service.name, detail: managedName(t, offer.engine) }]
    return [
      { name: service.name, detail: service.image ?? "" },
      ...madeDomain(t, published.get(service.name) ?? "", domains),
    ]
  })
}

const offersEngine = (offer: Offer): offer is { engine: Managed } =>
  offer !== undefined && "engine" in offer

const keptOf = (offer: Offer): KeptReason | undefined =>
  offer && "kept" in offer ? offer.kept : undefined

const toggled = (names: ReadonlySet<string>, name: string, on: boolean) => {
  const next = new Set(names)
  if (on) next.add(name)
  else next.delete(name)
  return next
}

const withHost = (hosts: ReadonlyMap<string, string>, name: string, host?: string) => {
  const next = new Map(hosts)
  if (host === undefined) next.delete(name)
  else next.set(name, host)
  return next
}

function problemOf(
  t: Translate,
  service: ComposeService,
  { published, managed }: ComposeChoices,
  taken: string[],
): string | undefined {
  if (service.replicas === 0) return t("add.problem.zeroReplicas")
  if (!service.image) return undefined
  const port = managed.has(service.name) ? "" : (service.ports[0]?.toString() ?? "")
  if (servedPortProblem(port, false, service.variables) === "mismatch")
    return t("add.problem.port.mismatch")
  const name = serviceNameProblem(service.name, taken)
  if (name) return t(`add.problem.name.${name}`)
  const host = published.get(service.name)
  const wrong = host === undefined ? undefined : hostProblem(host)
  return wrong && t(`add.problem.host.${wrong}`)
}

function problemsOf(
  t: Translate,
  services: ComposeService[] = [],
  choices: ComposeChoices,
  taken: ReturnType<typeof useComposeContext>["taken"],
): Map<string, string> {
  return new Map(
    services.flatMap((service) => {
      const names = choices.managed.has(service.name)
        ? [...taken.services, ...taken.stores]
        : taken.services
      const problem = problemOf(t, service, choices, names)
      return problem ? [[service.name, problem]] : []
    }),
  )
}

const Note = ({ children }: { children: ReactNode }) => (
  <p className="type-meta text-muted-foreground">{children}</p>
)

/** The env files the Compose file names, and `.env` when a variable it interpolates is unset. */
function EnvFiles({
  conversion,
  files,
  onChange,
}: {
  conversion?: Conversion
  files: Files
  onChange: (path: string, text: string) => void
}) {
  const t = useT()
  const unset = conversion?.unset ?? []
  const needed = [...(conversion?.missingEnvFiles ?? []), ...(unset.length > 0 ? [".env"] : [])]
  const shown = [...new Set([...needed, ...Object.keys(files)])]
  return shown.map((path) => (
    <TextFile
      key={path}
      label={t("add.composeEnvFile", path)}
      upload={t("add.composeUpload")}
      hint={
        path === ".env" && unset.length > 0
          ? t("add.composeUnset", unset.join(t("common.sep")))
          : t("add.composeEnvHint")
      }
      value={files[path] ?? ""}
      rows={4}
      onChange={(text) => onChange(path, text)}
    />
  ))
}

function Services({
  project,
  conversion,
  offers,
  offered,
  diffs,
  choices,
  suffix,
  publicUrl,
  problems,
  onManaged,
  onAll,
  onHost,
}: {
  project: string
  conversion: Conversion
  offers: Map<string, Offer>
  offered: number
  diffs: Map<string, Difference[]>
  choices: ComposeChoices
  suffix?: string | null
  publicUrl: boolean
  problems: Map<string, string>
  onManaged: (name: string, on: boolean) => void
  onAll: (on: boolean) => void
  onHost: (name: string, host?: string) => void
}) {
  const t = useT()
  const allManaged = choices.managed.size === offered
  return (
    <div className="flex flex-col gap-2">
      <SectionLabel className="mb-1">
        {t("add.composeServices", conversion.services.length)}
      </SectionLabel>
      {offered > 1 ? (
        <Toggle checked={allManaged} onChange={onAll}>
          {t("add.composeManagedAll", offered)}
        </Toggle>
      ) : null}
      <Card variant="list">
        {conversion.services.map((service) => (
          <ServiceRow
            key={service.name}
            service={service}
            offer={offers.get(service.name)}
            diffs={diffs.get(service.name) ?? []}
            managed={choices.managed.has(service.name)}
            onManaged={(on) => onManaged(service.name, on)}
            domain={
              publicUrl ? (
                <PublicDomain
                  host={choices.published.get(service.name)}
                  suggested={suggestedHost(service.name, project, suffix)}
                  placeholder={suffix ? undefined : "web.example.com"}
                  onHost={(host) => onHost(service.name, host)}
                />
              ) : null
            }
            problem={problems.get(service.name)}
          />
        ))}
      </Card>
      {imageServices(conversion, choices).length > 0 ? (
        <Note>{t("add.composeSecurity")}</Note>
      ) : null}
    </div>
  )
}

function ServiceRow({
  service,
  offer,
  diffs,
  managed,
  onManaged,
  domain,
  problem,
}: {
  service: ComposeService
  offer: Offer
  diffs: Difference[]
  managed: boolean
  onManaged: (on: boolean) => void
  domain: ReactNode
  problem?: string
}) {
  const t = useT()
  const image = service.image ?? ""
  const runs = image !== "" && !managed
  return (
    <CardRow
      align="start"
      label={
        <span className="flex min-w-0 flex-wrap items-baseline gap-x-2">
          <span className="type-mono" translate="no">
            {service.name}
          </span>
          <span className="min-w-0 truncate type-meta text-muted-foreground" translate="no">
            {image}
          </span>
        </span>
      }
      description={
        <span className="flex flex-col gap-2">
          {image ? null : <span>{t("add.composeBuildOnly")}</span>}
          <Counterpart
            service={service}
            offer={offer}
            diffs={diffs}
            managed={managed}
            onManaged={onManaged}
          />
          <ServiceFacts service={service} runs={runs} />
          {runs && service.ports.length > 0 ? domain : null}
          {problem ? (
            <span className="type-meta text-destructive" role="alert">
              {problem}
            </span>
          ) : null}
        </span>
      }
    />
  )
}

/** The operator-managed choice for a database image, or why it runs as it is. */
function Counterpart({
  service,
  offer,
  diffs,
  managed,
  onManaged,
}: {
  service: ComposeService
  offer: Offer
  diffs: Difference[]
  managed: boolean
  onManaged: (on: boolean) => void
}) {
  const t = useT()
  const kept = keptOf(offer)
  const image = service.image ?? ""
  if (kept && image) return <span>{keptText(t, kept, image, service)}</span>
  if (!offersEngine(offer)) return null
  return (
    <>
      <Toggle checked={managed} onChange={onManaged}>
        {t("add.composeManaged", managedName(t, offer.engine))}
      </Toggle>
      {managed ? (
        <>
          <span>{t("add.composeManagedHint", image)}</span>
          {diffs.length > 0 ? (
            <ul className="flex list-disc flex-col gap-1 pl-5 type-meta text-muted-foreground">
              {diffs.map((d) => (
                <li key={d.kind}>{differenceText(t, d, offer.engine)}</li>
              ))}
            </ul>
          ) : null}
        </>
      ) : null}
    </>
  )
}

function Toggle({
  checked,
  onChange,
  children,
}: {
  checked: boolean
  onChange: (on: boolean) => void
  children: ReactNode
}) {
  const id = useId()
  return (
    <span className="flex items-center gap-2">
      <Switch id={id} size="sm" checked={checked} onCheckedChange={onChange} />
      <Label htmlFor={id}>{children}</Label>
    </span>
  )
}

function PublicDomain({
  host,
  suggested,
  placeholder,
  onHost,
}: {
  host?: string
  suggested: string
  placeholder?: string
  onHost: (host?: string) => void
}) {
  const t = useT()
  return (
    <span className="flex flex-col gap-2">
      <Toggle checked={host !== undefined} onChange={(on) => onHost(on ? suggested : undefined)}>
        {t("deploy.public")}
      </Toggle>
      {host === undefined ? null : (
        <TrimmedInput
          size="sm"
          mono
          inputMode="url"
          aria-label={t("deploy.public")}
          value={host}
          placeholder={placeholder}
          autoComplete="off"
          spellCheck={false}
          onValue={onHost}
        />
      )}
    </span>
  )
}

/** Ports, volumes, what it waits for, and what is left out. */
function ServiceFacts({ service, runs }: { service: ComposeService; runs: boolean }) {
  const t = useT()
  const { ports } = service
  const sep = t("common.sep")
  const lines = [
    runs && ports.length > 0 ? t("add.composePorts", ports.join(sep)) : "",
    runs && service.volumes.length > 0
      ? t("add.composeVolumes", service.volumes.map((v) => v.mountPath).join(sep))
      : "",
    runs && service.dependsOn.length > 0 ? t("add.composeWaits", service.dependsOn.join(sep)) : "",
    ...service.findings.map((f) => findingText(t, f, service)),
    ...mentions(t, service),
  ].filter(Boolean)
  return lines.map((line) => (
    <span key={line} className="type-meta text-muted-foreground">
      {line}
    </span>
  ))
}

const managedName = (t: Translate, engine: Managed) =>
  engine === "objectStorage" ? t("s3.engine") : engineName(engine)

function differenceText(t: Translate, d: Difference, engine: Managed): string {
  const sep = t("common.sep")
  switch (d.kind) {
    case "version":
      return t("add.composeDiff.version", d.image, `${managedName(t, engine)} ${d.version}`)
    case "command":
      return t("add.composeDiff.command")
    case "ports":
      return t("add.composeDiff.ports", String(d.to), d.from.join(sep))
    case "volumes":
      return t("add.composeDiff.volumes", d.paths.join(sep), d.gib)
    case "variables":
      return t("add.composeDiff.variables", d.names.join(sep))
    case "instances":
      return t("add.composeDiff.instances", d.from, d.to)
  }
}

const KEPT: Record<KeptReason, (t: Translate, image: string, engine: string) => string> = {
  notInstalled: (t, image, engine) => t("add.composeKept.notInstalled", image, engine),
  unknown: (t, image, engine) => t("add.composeKept.unknown", image, engine),
  role: (t, image) => t("add.composeKept.role", image),
}

function keptText(t: Translate, kept: KeptReason, image: string, service: ComposeService) {
  const counterpart = service.counterpart
  if (kept === "role" && counterpart === "objectStorage")
    return t("add.composeKept.roleObjectStorage", image)
  return KEPT[kept](t, image, counterpart ? managedName(t, counterpart) : "")
}

type Of<C extends Finding["type"]> = Extract<Finding, { type: C }>
const FINDING: {
  [C in Finding["type"]]: (t: Translate, finding: Of<C>, service: ComposeService) => string
} = {
  privileged: (t) => t("add.composeFinding.privileged"),
  hostNetwork: (t) => t("add.composeFinding.hostNetwork"),
  hostPid: (t) => t("add.composeFinding.hostPid"),
  devices: (t) => t("add.composeFinding.devices"),
  healthcheck: (t) => t("add.composeFinding.healthcheck"),
  capAdd: (t, f) => t("add.composeFinding.capAdd", f.capabilities.join(t("common.sep"))),
  dockerSocket: (t, f) => t("add.composeFinding.dockerSocket", f.source),
  ambiguousConnection: (t, f) =>
    t("add.composeFinding.ambiguous", f.variable, t("common.list", f.services)),
  tmpfs: (t, f) => t("add.composeFinding.tmpfs", f.target),
  hostPath: (t, f) => t("add.composeFinding.hostPath", f.source, f.target),
  build: (t, _, s) =>
    s.image ? t("add.composeFinding.build", s.image) : t("add.composeBuildOnly"),
  udpPort: (t, f) => t("add.composeFinding.udpPort", String(f.port)),
  sharedVolume: (t, f) => t("add.composeFinding.sharedVolume", f.volume),
  renamed: (t, _, s) => t("add.composeFinding.renamed", s.composeName, s.name),
  unreadable: (t, f) => t("add.composeFinding.unreadable", f.field),
}

const findingText = (t: Translate, finding: Finding, service: ComposeService) =>
  (FINDING[finding.type] as (t: Translate, f: Finding, s: ComposeService) => string)(
    t,
    finding,
    service,
  )

/** One service's lines for the plan: why it stays an image, or what is left out of it. */
function serviceNotes(
  t: Translate,
  service: ComposeService,
  offer: Offer,
  diffs: Difference[],
  managed: boolean,
): string[] {
  const kept = keptOf(offer)
  if (managed && offersEngine(offer))
    return [
      t("add.composeManagedHint", service.image ?? ""),
      ...service.findings.map((f) => findingText(t, f, service)),
      ...diffs.map((d) => differenceText(t, d, offer.engine)),
    ]
  return [
    ...(kept && service.image ? [keptText(t, kept, service.image, service)] : []),
    ...service.findings.map((f) => findingText(t, f, service)),
    ...mentions(t, service),
  ]
}

/** Variables that name another service in a form Zeabur does not rewrite. */
const mentions = (t: Translate, service: ComposeService) =>
  service.variables
    .filter((v) => v.refers?.part === "mention")
    .map((v) => t("add.composeMention", v.name, v.refers?.service ?? ""))

/** What the plan cannot say itself: what is left out and why. */
function notesOf(
  t: Translate,
  conversion: Conversion,
  offers: Map<string, Offer>,
  diffs: Map<string, Difference[]>,
  managed: ReadonlySet<string>,
  envFiles: Files,
): string[] {
  const sep = t("common.sep")
  const given = (path: string) => (envFiles[path] ?? "").trim() !== ""
  const missing = conversion.missingEnvFiles.filter((path) => !given(path))
  return [
    ...conversion.services.flatMap((s) =>
      serviceNotes(t, s, offers.get(s.name), diffs.get(s.name) ?? [], managed.has(s.name)).map(
        (line) => `${s.name}${t("common.colon")}${line}`,
      ),
    ),
    ...(missing.length > 0 ? [t("add.composeNoEnvFile", missing.join(sep))] : []),
    ...(conversion.unset.length > 0 && !given(".env")
      ? [t("add.composeUnset", conversion.unset.join(sep))]
      : []),
  ]
}
