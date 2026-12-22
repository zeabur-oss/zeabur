import { useState, useEffect, useRef } from "react"
import { useQuery } from "@tanstack/react-query"
import { Button } from "@zeabur-oss/design-system/components/button"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"

import { Select } from "@zeabur-oss/design-system/components/select"
import { Input } from "@zeabur-oss/design-system/components/input"
import { inspectImage, listSecretKeys, type RegistryLogin } from "@/api/zeabur"
import { repositoryOf } from "@/model/builds"
import { creatableQuery, namespaceQuery, objectQuery, type ObjectAddress } from "@/api/queries"
import { FormField, TrimmedInput } from "@/components/form-field"
import { GateNote, gateOf, objectPermission } from "@/components/gate"
import { LoadingRows } from "@/components/page"
import { usePlanner } from "@/components/plan/planner"
import { Problem } from "@/components/problem"
import { useT, type Translate } from "@/i18n"
import { addressOf } from "@/lib/objects"
import { imageProblem, imageOptions, rightsOf } from "@/model/image-service"
import {
  imageChanges,
  imageSettings,
  imageVersion,
  withVersion,
  registrySecrets,
  createLogin,
  type Images,
} from "@/model/image-settings"
import { imageTag, type Service } from "@/model/service"

type Props = { project: string; service: Service }

export function ImageSection({ project, service }: Props) {
  const address = addressOf(service.kind, service.name)
  return address ? <ImageObject project={project} service={service} address={address} /> : null
}

function ImageObject({ project, service, address }: Props & { address: ObjectAddress }) {
  const t = useT()
  const object = useQuery(objectQuery(project, address))
  const readOnly = useQuery(namespaceQuery(project)).data?.readOnly
  if (object.isPending) return <LoadingRows label={t("common.loading")} rows={2} />
  if (object.isError) return <Problem error={object.error} />
  const gate = gateOf("changeObject", objectPermission(readOnly, object.data.canEdit), "project")
  const managed = service.provenance.tool || object.data.provenance.tool
  const initial = imageSettings(object.data.yaml, service.kind)
  return (
    <section aria-labelledby="images-title" className="flex flex-col gap-3">
      <SectionHeader id="images-title" title={t("part.images")} />
      {managed ? (
        <p className="type-meta text-muted-foreground">{t("common.managedByDetail", managed)}</p>
      ) : (
        <GateNote gate={gate} />
      )}
      {initial ? (
        <ImageForm
          key={JSON.stringify(initial)}
          project={project}
          service={service}
          address={address}
          initial={initial}
          disabled={!!managed || !gate.open}
        />
      ) : (
        <p>{t("images.unreadable")}</p>
      )}
    </section>
  )
}

type EditorProps = Props & { address: ObjectAddress; initial: Images; disabled: boolean }

function ImageForm(props: EditorProps) {
  const { initial, disabled } = props
  const [index, select] = useState(0)
  const [dirty, setDirty] = useState(false)
  const container = initial.containers[index]
  if (!container) return null
  return (
    <>
      {initial.containers.length > 1 ? (
        <div className="flex flex-col gap-2">
          {initial.containers.map(({ name, image }, i) => (
            <Button
              key={name}
              variant={i === index ? "secondary" : "outline"}
              aria-pressed={i === index}
              disabled={disabled || dirty}
              onClick={() => select(i)}
            >
              {name} <span className="truncate">{image}</span>
            </Button>
          ))}
        </div>
      ) : null}
      <ImageEditor key={container.name} {...props} container={container} setDirty={setDirty} />
    </>
  )
}

type Container = Images["containers"][number]

function ImageEditor({
  container,
  setDirty,
  ...props
}: EditorProps & { container: Container; setDirty: (value: boolean) => void }) {
  const t = useT()
  const original = container.image
  const { repository, version, pinned } = imageVersion(original)
  const [full, setFull] = useState(pinned)
  const defaultValue = pinned ? original : version
  const [value, setValue] = useState(defaultValue)
  // Pull references belong to the Pod. Only the login fields reset with the registry host.
  const [refs, setRefs] = useState(props.initial.secrets)
  const [generation, reset] = useState(0)
  const image = full ? value : withVersion(original, value)
  const problem = imageError(t, full, value)
  const server = repositoryOf(image).split("/")[0] ?? ""
  const cancel = () => {
    setRefs(props.initial.secrets)
    setFull(pinned)
    setValue(defaultValue)
    reset((g) => g + 1)
    setDirty(false)
  }
  const change = (text: string) => {
    setValue(text)
    setDirty(true)
  }
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="break-all font-mono text-sm" translate="no">
          {original}
        </span>
        {!full ? (
          <Button
            size="xs"
            variant="outline"
            disabled={props.disabled}
            onClick={() => {
              setValue(image)
              setFull(true)
            }}
          >
            {t("images.replace")}
          </Button>
        ) : null}
      </div>
      <FormField
        label={full ? t("add.field.image") : t("images.version")}
        disabled={props.disabled}
        errors={[problem]}
        hint={full ? undefined : t("images.versionHint", repository)}
      >
        <TrimmedInput
          value={value}
          disabled={props.disabled}
          onFocus={(event) => event.currentTarget.select()}
          onPaste={(event) => {
            const pasted = event.clipboardData.getData("text").trim()
            if (!full && /[/:@]/.test(pasted)) {
              event.preventDefault()
              setFull(true)
              change(pasted)
            }
          }}
          onValue={change}
        />
      </FormField>
      <AccessForm
        key={JSON.stringify([generation, server])}
        {...props}
        container={{ name: container.name, image }}
        refs={refs}
        setRefs={setRefs}
        server={server}
        valid={!problem}
        cancel={cancel}
        setDirty={setDirty}
      />
    </>
  )
}

function imageError(t: Translate, full: boolean, value: string) {
  if (!full)
    return /^[a-zA-Z0-9_][a-zA-Z0-9_.-]{0,127}$/.test(value) ? undefined : t("images.tagError")
  const problem = imageProblem(value)
  return problem ? t(`add.problem.image.${problem}`) : undefined
}

type AccessProps = EditorProps & {
  refs: string[]
  setRefs: (refs: string[]) => void
  container: Container
  server: string
  valid: boolean
  cancel: () => void
  setDirty: (value: boolean) => void
}

function loginChoice(
  choice: string,
  name: string,
  refs: string[],
  credentials: RegistryLogin,
  canCreate: boolean,
) {
  const { username, password } = credentials
  const login = choice === "new" ? credentials : undefined
  const existing = choice.startsWith("use:") ? choice.slice(4) : undefined
  const selected = login ? name : existing
  const secrets = selected ? [selected, ...refs.filter((ref) => ref !== selected)] : refs
  const complete = !login || (canCreate && !!username && !!password.trim())
  return { login, existing, selected, secrets, complete }
}

function imageReview(
  t: Translate,
  initial: Images,
  container: Container,
  secrets: string[],
  newServer?: string,
) {
  const before = initial.containers.find((c) => c.name === container.name)?.image
  const changed = before !== container.image
  const lines: string[] = []
  if (changed) lines.push(`${container.name}   ${before} → ${container.image}`)
  if (newServer) lines.push(t("images.saveLogin", newServer))
  if (initial.secrets.join(",") === secrets.join(",")) lines.push(t("images.unchanged"))
  else {
    lines.push(t("images.shared", initial.containers.map((c) => c.name).join(", ")))
    const list = (names: string[]) => names.join(", ") || t("images.none")
    lines.push(`${list(initial.secrets)} → ${list(secrets)}`)
  }
  const version = imageTag(container.image)
  return { lines, action: changed ? t("images.deploy", version) : t("images.apply") }
}

function AccessForm(props: AccessProps) {
  const { project, service, initial, container, disabled, server, valid, cancel, setDirty } = props
  const t = useT()
  const planner = usePlanner(project, cancel)
  const options = imageOptions(rightsOf(useQuery(creatableQuery(project)).data))
  const [choice, choose] = useState("keep")
  const [username, setUser] = useState("")
  const [password, setPassword] = useState("")
  const { refs, setRefs } = props
  const [name] = useState(
    () =>
      `${service.name.slice(0, 40).replace(/[.-]+$/, "")}-registry-${crypto.getRandomValues(new Uint32Array(1))[0]?.toString(16)}`,
  )
  const { login, existing, selected, secrets, complete } = loginChoice(
    choice,
    name,
    refs,
    { server, username, password },
    options.secrets,
  )
  const workload = { kind: service.kind, name: service.name }
  const changes = imageChanges(workload, props.address, initial, {
    containers: [container],
    secrets,
  })
  const ready = valid && !disabled && complete
  const review = () => {
    const plan = login ? [createLogin(name, login), ...changes] : changes
    planner.plan({
      title: t("images.review"),
      changes: plan,
      service: workload,
      summary: imageReview(t, initial, container, secrets, login?.server),
    })
  }
  return (
    <>
      <LoginPicker
        project={project}
        server={server}
        choice={choice}
        disabled={disabled}
        canCreate={options.secrets}
        onChange={(value) => {
          choose(value)
          setPassword("")
          setUser("")
          setDirty(true)
        }}
      />
      {login ? (
        <div className="grid gap-3 sm:grid-cols-2">
          <FormField label={t("add.registryUser")}>
            <TrimmedInput
              autoComplete="off"
              value={username}
              onValue={setUser}
              disabled={disabled}
            />
          </FormField>
          <FormField label={t("images.password")}>
            <Input
              type="password"
              autoComplete="new-password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              disabled={disabled}
            />
          </FormField>
        </div>
      ) : null}
      <AccessTest
        project={project}
        image={container.image}
        login={login}
        names={existing ? [existing] : [...refs, undefined]}
        disabled={!ready || !options.deploy}
      />
      <References
        project={project}
        refs={refs}
        selected={selected}
        disabled={disabled}
        onChange={(values) => {
          setRefs(values)
          setDirty(true)
        }}
      />
      {selected || refs.join(",") !== initial.secrets.join(",") ? (
        <p className="type-meta text-muted-foreground">
          {t("images.shared", initial.containers.map((c) => c.name).join(", "))}
        </p>
      ) : null}
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" disabled={!ready || !changes.length} onClick={review}>
          {t("images.review")}
        </Button>
        <Button size="sm" variant="ghost" onClick={cancel}>
          {t("edit.cancel")}
        </Button>
      </div>
      {planner.dialog}
    </>
  )
}

function useLogins(project: string, enabled: boolean) {
  const query = useQuery({
    queryKey: ["project", project, "secret-keys"],
    queryFn: ({ signal }) => listSecretKeys(project, { signal }),
    enabled,
    retry: false,
  })
  return { names: registrySecrets(query.data?.items ?? []), failed: query.isError }
}

function LoginPicker({
  project,
  server,
  choice,
  disabled,
  canCreate,
  onChange,
}: {
  project: string
  server: string
  choice: string
  disabled: boolean
  canCreate: boolean
  onChange: (choice: string) => void
}) {
  const t = useT()
  const { names, failed } = useLogins(project, !disabled)
  const items = [
    { value: "keep", label: t("images.keep") },
    ...names.map((name) => ({ value: "use:" + name, label: name })),
  ]
  if (canCreate) items.push({ value: "new", label: t("images.new") })
  return (
    <FormField
      label={t("images.access", server)}
      hint={failed ? t("images.noList") : !canCreate ? t("images.noCreate") : undefined}
    >
      <Select value={choice} onValueChange={onChange} items={items} disabled={disabled} />
    </FormField>
  )
}

function References({
  project,
  refs,
  selected,
  disabled,
  onChange,
}: {
  project: string
  refs: string[]
  selected?: string
  disabled: boolean
  onChange: (names: string[]) => void
}) {
  const t = useT()
  const { names } = useLogins(project, !disabled)
  const available = names.filter((name) => !refs.includes(name) && name !== selected)
  return (
    <details>
      <summary className="cursor-pointer text-sm">{t("add.advanced")}</summary>
      <div className="mt-2 flex flex-col gap-2">
        <p className="type-meta text-muted-foreground">{t("images.hint")}</p>
        {refs.map((name) => (
          <div key={name} className="flex flex-wrap items-center gap-2">
            <span className="break-all font-mono text-sm">{name}</span>
            <Button
              size="xs"
              variant="outline"
              disabled={disabled || name === selected}
              onClick={() => onChange(refs.filter((ref) => ref !== name))}
            >
              {t("images.remove", name)}
            </Button>
          </div>
        ))}
        {available.length ? (
          <FormField label={t("images.secrets")}>
            <Select
              value=""
              items={[
                { value: "", label: t("images.add") },
                ...available.map((name) => ({ value: name, label: name })),
              ]}
              disabled={disabled}
              onValueChange={(name) => {
                if (name) onChange([...refs, name])
              }}
            />
          </FormField>
        ) : null}
      </div>
    </details>
  )
}

async function checkImage(
  project: string,
  image: string,
  names: (string | undefined)[],
  registry: RegistryLogin | undefined,
  signal: AbortSignal,
) {
  // An explicit login tests only that login. Inherited references may belong to other registries.
  const candidates = registry ? [undefined] : names
  for (const pullSecret of candidates) {
    const result = await inspectImage(
      project,
      { image, registry, pullSecret },
      { signal, cache: "no-store" },
    )
    if (!result.unreadable) return "ok"
    if (result.unreadable === "not-found") return "missing"
    if (result.unreadable !== "credentials" && result.unreadable !== "unauthorized") return "failed"
  }
  return "denied"
}

function AccessTest({
  project,
  image,
  names,
  login,
  disabled,
}: {
  project: string
  image: string
  names: (string | undefined)[]
  login?: RegistryLogin
  disabled: boolean
}) {
  const t = useT()
  const [result, setResult] = useState<"busy" | "ok" | "missing" | "denied" | "failed">()
  const request = useRef<AbortController | null>(null)
  const list = JSON.stringify(names)
  useEffect(() => {
    setResult(undefined)
    return () => request.current?.abort()
  }, [project, image, list, login?.username, login?.password, login?.server])
  const test = async () => {
    const controller = new AbortController()
    request.current = controller
    setResult("busy")
    try {
      const outcome = await checkImage(project, image, names, login, controller.signal)
      if (!controller.signal.aborted) setResult(outcome)
    } catch {
      if (!controller.signal.aborted) setResult("failed")
    }
  }
  return (
    <div className="flex flex-wrap items-center gap-2">
      <Button
        size="sm"
        variant="outline"
        disabled={disabled || result === "busy"}
        onClick={() => void test()}
      >
        {t("images.test")}
      </Button>
      <span role="status" className="type-meta">
        {result ? t(`images.${result}`) : null}
      </span>
    </div>
  )
}
