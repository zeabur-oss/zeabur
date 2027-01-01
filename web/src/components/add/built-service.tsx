// The fields "Deploy from Git" and "Upload a folder" share: a service whose image a Zeabur Builder
// Build makes. The hook keeps the form and what is derived from it; the pieces draw a field each,
// so each form lays them out around its own source.
import { useQuery } from "@tanstack/react-query"
import { useId, useLayoutEffect, useRef, useState, type ReactNode } from "react"

import { clusterQuery } from "@/api/queries/cluster"
import { creatableQuery } from "@/api/queries/objects"
import { SecurityProfileField } from "@/components/security-profile"
import type { Check } from "@/components/add/check"
import { PublicFields } from "@/components/add/create-form"
import { FoldedFields } from "@/components/folded-fields"
import { StartFields } from "@/components/start-fields"
import { useTakenNames } from "@/components/add/taken"
import { MethodField, useAiMissing } from "@/components/add/method-field"
import { FormField, TrimmedInput } from "@/components/form-field"
import { useT } from "@/i18n"
import {
  buildProfile,
  defaultPort,
  derivedMethod,
  outputDirIn,
  withOutputDir,
  type BuildMethod,
  type BuiltService,
  type GitService,
} from "@/model/git-service"
import {
  builtName,
  imageOptions,
  envVariables,
  rightsOf,
  suggestedHost,
} from "@/model/image-service"
import type { Profile } from "@/model/pod-security"
import type { FieldProblem } from "@/model/image-service"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"
import { Label } from "@zeabur-oss/design-system/components/label"
import { Switch } from "@zeabur-oss/design-system/components/switch"

export type BuiltForm = BuiltService & Pick<GitService, "directory" | "dockerfile">

export const Note = ({ children }: { children: ReactNode }) => (
  <p className="type-meta text-muted-foreground">{children}</p>
)

export type Shown = (problem: unknown, text: () => string) => string[]

export interface Choices {
  named: boolean
  methoded: boolean
  ported: boolean
  hosted: boolean
  published: boolean
  securitySet: boolean
}

/** What Zeabur found in the repository or folder before its first build. */
export interface FoundFiles {
  /** Whether the folder to build has a `Dockerfile`; `undefined` when Zeabur could not look. */
  dockerfile?: boolean
  /** The TCP ports that Dockerfile declares, lowest first. */
  ports?: readonly number[]
}

/** The form as the objects take it, with what the person has not typed filled in. */
export function resolveBuilt<F extends BuiltForm>(
  form: F,
  choices: Choices,
  context: {
    project: string
    suggested: string
    found: FoundFiles
    options: ReturnType<typeof imageOptions>
    suffix: string | undefined
    env: ReturnType<typeof envVariables>
    buildEnv: ReturnType<typeof envVariables>
  },
) {
  const { found, options } = context
  const name = choices.named ? form.name : context.suggested
  const method = derivedMethod(choices.methoded, form.method, found.dockerfile ?? false)
  const declared =
    method === "dockerfile" && form.dockerfile === "" ? found.ports?.at(0) : undefined
  const portText = choices.ported ? form.port : (declared?.toString() ?? defaultPort(method))
  const port = options.port ? portText.trim() : ""
  // On by default only when the cluster has a domain suffix to fill the host from.
  const publish = choices.published ? form.publicUrl : Boolean(context.suffix)
  const publicUrl = options.publicUrl && options.port && publish
  const host = choices.hosted ? form.host : suggestedHost(name, context.project, context.suffix)
  const security = choices.securitySet ? form.security : buildProfile(method, found.dockerfile)
  const { variables: typed } = context.buildEnv
  const resolved: F = {
    ...form,
    method,
    name,
    port,
    publicUrl,
    host,
    variables: context.env.variables,
    dockerfile: method === "dockerfile" ? form.dockerfile : "",
    buildVariables:
      method === "railpack" && form.outputDir !== undefined
        ? withOutputDir(typed, form.outputDir)
        : typed,
    outputDir: form.outputDir ?? outputDirIn(typed),
    security,
  }
  return {
    name,
    method,
    /** Zeabur chooses the method from what it found. */
    automatic: !choices.methoded && found.dockerfile !== undefined,
    port,
    portText,
    /** Nothing says which port the app listens on. */
    portUnknown: options.port && method !== "railpack" && declared === undefined,
    publicUrl,
    host,
    security,
    resolved,
  }
}

/** What the person typed and chose. */
export function useBuiltFields<F extends BuiltForm>(project: string, initial: () => F) {
  const cluster = useQuery(clusterQuery).data
  const [form, setForm] = useState<F>(initial)
  const [env, setEnv] = useState("")
  const [buildEnv, setBuildEnv] = useState("")
  const [choices, setChoices] = useState<Choices>({
    named: false,
    methoded: false,
    ported: false,
    hosted: false,
    published: false,
    securitySet: false,
  })
  const set = (patch: Partial<F>) => setForm((f) => ({ ...f, ...patch }))
  const typed = (choice: keyof Choices, patch: Partial<F>, chosen = true) => {
    setChoices((c) => ({ ...c, [choice]: chosen }))
    set(patch)
  }
  return {
    project,
    form,
    set,
    choices,
    env,
    setEnv,
    buildEnv,
    setBuildEnv,
    typed: [form, choices, env, buildEnv],
    domains: cluster?.domains ?? {},
    options: imageOptions(rightsOf(useQuery(creatableQuery(project)).data)),
    taken: useTakenNames(project),
    ai: useAiMissing(project, choices.methoded ? form.method : "railpack"),
    typeName: (name: string) => typed("named", { name } as Partial<F>),
    chooseMethod: (method: BuildMethod | "auto") =>
      method === "auto"
        ? typed("methoded", { dockerfile: "" } as Partial<F>, false)
        : typed("methoded", { method } as Partial<F>),
    // Typing a path keeps Dockerfile even while the path does not match a file yet.
    typeDockerfile: (dockerfile: string) =>
      typed("methoded", { method: "dockerfile", dockerfile } as Partial<F>),
    typePort: (port: string) => typed("ported", { port } as Partial<F>),
    typeHost: (host: string) => typed("hosted", { host } as Partial<F>),
    togglePublic: (publicUrl: boolean) => typed("published", { publicUrl } as Partial<F>),
    chooseSecurity: (security: F["security"]) => typed("securitySet", { security } as Partial<F>),
  }
}

type BuiltFields<F extends BuiltForm> = ReturnType<typeof useBuiltFields<F>>

/** The fields with what is derived from them. `source` gives the name until the person types
 * one. */
export function builtForm<F extends BuiltForm>(
  fields: BuiltFields<F>,
  source: string,
  found: FoundFiles,
) {
  const { form, choices, project, options, domains, taken } = fields
  const env = envVariables(fields.env)
  const buildEnv = envVariables(fields.buildEnv)
  return {
    ...fields,
    ...resolveBuilt(form, choices, {
      project,
      suggested: builtName(source, taken),
      found,
      options,
      suffix: domains.suffixes?.[0],
      env,
      buildEnv,
    }),
    found,
    badEnv: env.bad,
    badBuildEnv: buildEnv.bad,
  }
}

export type BuiltFormState = ReturnType<typeof builtForm<BuiltForm>>

export interface BuiltProblems {
  name: FieldProblem | undefined
  port: "invalid" | "missing" | "mismatch" | undefined
  host: "empty" | "invalid" | undefined
  directory: unknown
  dockerfile: unknown
  outputDir: unknown
  env: boolean
  buildEnv: boolean
  start: boolean
}

interface FieldsProps {
  built: BuiltFormState
  problems: BuiltProblems
  check: Check
}

export function ServiceNameField({ built, problems, check }: FieldsProps) {
  const t = useT()
  return (
    <FormField
      label={t("db.field.name")}
      errors={check.shown(problems.name, () => t(`add.problem.name.${problems.name ?? "empty"}`))}
    >
      <TrimmedInput
        size="sm"
        mono
        value={built.name}
        autoComplete="off"
        spellCheck={false}
        onValue={built.typeName}
      />
    </FormField>
  )
}

function BuiltMethod({ built, source }: { built: BuiltFormState; source: "git" | "upload" }) {
  const { project, method, automatic, found } = built
  return (
    <MethodField
      project={project}
      value={method}
      auto={
        found.dockerfile === undefined
          ? undefined
          : { chosen: automatic, dockerfile: found.dockerfile }
      }
      source={source === "upload" ? "upload" : "add"}
      onChange={built.chooseMethod}
    />
  )
}

/** The port the app listens on. */
export function PortField({
  value,
  onChange,
  hint,
  error,
}: {
  value: string
  onChange: (port: string) => void
  hint: ReactNode
  error: string[]
}) {
  const t = useT()
  const field = useRef<HTMLInputElement>(null)
  const typed = useRef(value)
  // The port read from the image can arrive while the person is in the field. It is selected then,
  // so what they type replaces it.
  useLayoutEffect(() => {
    if (typed.current !== value && field.current === document.activeElement) field.current?.select()
  }, [value])
  return (
    <FormField label={t("add.field.port")} hint={hint} errors={error}>
      <Input
        ref={field}
        size="sm"
        mono
        inputMode="numeric"
        value={value}
        placeholder="8080"
        onChange={(event) => {
          typed.current = event.target.value
          onChange(event.target.value)
        }}
      />
    </FormField>
  )
}

/** A switch with its label. */
export function Toggle({
  checked,
  onChange,
  label,
}: {
  checked: boolean
  onChange: (checked: boolean) => void
  label: string
}) {
  const id = useId()
  return (
    <div className="flex items-center gap-2">
      <Switch id={id} size="sm" checked={checked} onCheckedChange={onChange} />
      <Label htmlFor={id}>{label}</Label>
    </div>
  )
}

/** "More settings" of a built service; `access` is how the build reads its repository. */
export function BuiltMore({
  built,
  problems,
  check,
  source,
  access,
  refused = false,
}: FieldsProps & { source: "git" | "upload"; access?: ReactNode; refused?: boolean }) {
  const t = useT()
  const { port, directory, dockerfile, outputDir, env, buildEnv, start } = problems
  const paths = [directory, dockerfile, outputDir].some(Boolean)
  const inside = paths || env || buildEnv || start || refused
  return (
    <FoldedFields refused={check.tried && (inside || (!!port && !built.portUnknown))}>
      <div className="grid grid-cols-1 gap-5 sm:grid-cols-2">
        {built.found.dockerfile === undefined ? null : (
          <BuiltMethod built={built} source={source} />
        )}
        {built.portUnknown ? null : <BuiltPort built={built} problems={problems} check={check} />}
      </div>
      <StartFields
        title={t("start.title")}
        hint={t("start.optional")}
        value={built.form.start}
        set={(patch) => built.set({ start: { ...built.form.start, ...patch } })}
        tried={check.tried}
      />
      <MoreFields
        project={built.project}
        source={source}
        form={{
          ...built.form,
          method: built.method,
          outputDir: built.resolved.outputDir ?? "",
        }}
        set={built.set}
        onDockerfile={built.typeDockerfile}
        security={built.security}
        onSecurity={built.chooseSecurity}
        env={built.env}
        onEnv={built.setEnv}
        buildEnv={built.buildEnv}
        onBuildEnv={built.setBuildEnv}
        problems={problems}
        bad={{ env: built.badEnv, buildEnv: built.badBuildEnv }}
        shown={check.shown}
      />
      {access}
    </FoldedFields>
  )
}

type BuildFields = Pick<GitService, "directory" | "dockerfile" | "outputDir" | "method">

/** The fields behind "More settings": where and how to build, variables and security. */
function MoreFields({
  project,
  source = "git",
  form,
  set,
  onDockerfile,
  security,
  onSecurity,
  env,
  onEnv,
  buildEnv,
  onBuildEnv,
  problems,
  bad,
  shown,
}: {
  project: string
  /** What the directory is inside: the repository or the uploaded folder. */
  source?: "git" | "upload"
  form: BuildFields
  set: (patch: Partial<BuildFields>) => void
  onDockerfile: (dockerfile: string) => void
  security: Profile
  onSecurity: (profile: Profile) => void
  env: string
  onEnv: (env: string) => void
  buildEnv: string
  onBuildEnv: (env: string) => void
  problems: Pick<BuiltProblems, "directory" | "dockerfile" | "outputDir" | "env" | "buildEnv">
  bad: { env: number[]; buildEnv: number[] }
  shown: (problem: unknown, text: () => string) => string[]
}) {
  const t = useT()
  return (
    <>
      <PathFields
        source={source}
        form={form}
        onDirectory={(directory) => set({ directory })}
        onDockerfile={onDockerfile}
        problems={problems}
        shown={shown}
      >
        {form.method === "railpack" ? (
          <OutputDirField
            value={form.outputDir ?? ""}
            onChange={(outputDir) => set({ outputDir })}
            errors={shown(problems.outputDir, () => t("add.problem.outputDir"))}
          />
        ) : null}
      </PathFields>
      <FormField
        label={t("add.variables")}
        hint={t("add.variablesHint")}
        errors={shown(problems.env, () => t("add.variablesBad", bad.env.join(", ")))}
      >
        <Textarea
          mono
          rows={4}
          value={env}
          placeholder={"DATABASE_URL=postgres://…\nLOG_LEVEL=info"}
          spellCheck={false}
          onChange={(event) => onEnv(event.target.value)}
        />
      </FormField>
      <FormField
        label={t("add.buildVariables")}
        hint={
          <>
            <span className="block">{t("add.buildVariablesHint")}</span>
            {form.method === "dockerfile" ? (
              <span className="block">{t("add.buildVariablesDockerfile")}</span>
            ) : null}
          </>
        }
        errors={shown(problems.buildEnv, () => t("add.variablesBad", bad.buildEnv.join(", ")))}
      >
        <Textarea
          mono
          rows={3}
          value={buildEnv}
          placeholder="NPM_TOKEN=…"
          spellCheck={false}
          onChange={(event) => onBuildEnv(event.target.value)}
        />
      </FormField>
      <SecurityProfileField project={project} built value={security} onChange={onSecurity} />
    </>
  )
}

/** What Zeabur asks beside the name when it could not find it out: how to build, and which port
 * the app listens on. */
export function BuiltAsked({
  built,
  problems,
  check,
  source,
  unread = built.found.dockerfile === undefined,
}: FieldsProps & {
  source: "git" | "upload"
  /** Zeabur looked at the files and could not read them. */
  unread?: boolean
}) {
  if (!unread && !built.portUnknown) return null
  return (
    <div className="grid grid-cols-1 gap-5 sm:grid-cols-2">
      {unread ? <BuiltMethod built={built} source={source} /> : null}
      {built.portUnknown ? <BuiltPort built={built} problems={problems} check={check} /> : null}
    </div>
  )
}

/** The port field of a service built by Zeabur Builder; nothing where the person may not set one. */
function BuiltPort({ built, problems, check }: FieldsProps) {
  const t = useT()
  if (!built.options.port) return null
  return (
    <PortField
      value={built.portText}
      onChange={built.typePort}
      hint={t(`add.${built.method}PortHint`)}
      error={check.shown(problems.port, () => t(`add.problem.port.${problems.port ?? "invalid"}`))}
    />
  )
}

/** The public domain of a service built by Zeabur Builder. */
export function BuiltPublic({ built, problems, check }: FieldsProps) {
  const t = useT()
  return (
    <PublicFields
      project={built.project}
      canPublish={built.options.publicUrl && built.options.port}
      on={built.publicUrl}
      onToggle={built.togglePublic}
      host={built.host}
      onHost={built.typeHost}
      domains={built.domains}
      error={check.shown(problems.host, () => t(`add.problem.host.${problems.host ?? "empty"}`))}
    />
  )
}

/** The folder Railpack serves as a static website. */
export function OutputDirField({
  value,
  onChange,
  errors,
  disabled,
}: {
  value: string
  onChange: (outputDir: string) => void
  errors: string[]
  disabled?: boolean
}) {
  const t = useT()
  return (
    <FormField label={t("add.field.outputDir")} hint={t("add.outputDirHint")} errors={errors}>
      <Input
        size="sm"
        mono
        value={value}
        placeholder="dist"
        autoComplete="off"
        spellCheck={false}
        disabled={disabled}
        onChange={(event) => onChange(event.target.value)}
      />
    </FormField>
  )
}

/** The folder to build and, for a Dockerfile build, where its Dockerfile is. */
export function PathFields({
  source = "git",
  form,
  onDirectory,
  onDockerfile,
  problems,
  shown,
  children,
}: {
  /** What the directory is inside: the repository or the uploaded folder. */
  source?: "git" | "upload"
  form: Pick<BuildFields, "directory" | "dockerfile" | "method">
  onDirectory: (directory: string) => void
  onDockerfile: (dockerfile: string) => void
  problems: Pick<BuiltProblems, "directory" | "dockerfile">
  shown: (problem: unknown, text: () => string) => string[]
  children?: ReactNode
}) {
  const t = useT()
  return (
    <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
      <FormField
        label={t("add.field.directory")}
        hint={t(source === "upload" ? "upload.directoryHint" : "add.directoryHint")}
        errors={shown(problems.directory, () =>
          t(source === "upload" ? "upload.problem.directory" : "add.problem.directory"),
        )}
      >
        <Input
          size="sm"
          mono
          value={form.directory}
          placeholder="apps/web"
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => onDirectory(event.target.value)}
        />
      </FormField>
      {form.method === "dockerfile" ? (
        <FormField
          label={t("add.field.dockerfile")}
          hint={t("add.dockerfileHint")}
          errors={shown(problems.dockerfile, () =>
            t(source === "upload" ? "upload.problem.dockerfile" : "add.problem.dockerfile"),
          )}
        >
          <Input
            size="sm"
            mono
            value={form.dockerfile}
            placeholder="Dockerfile"
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => onDockerfile(event.target.value)}
          />
        </FormField>
      ) : null}
      {children}
    </div>
  )
}
