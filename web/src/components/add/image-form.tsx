import { useMutation, useQuery } from "@tanstack/react-query"
import { useNavigate, useRouter } from "@tanstack/react-router"
import { useState } from "react"

import { toProblem } from "@/api/client"
import { clusterQuery, creatableQuery } from "@/api/queries"
import { rules } from "@/api/rules"
import * as zeabur from "@/api/zeabur"
import { useCheck, type Check } from "@/components/add/check"
import { CreateForm, madeDomain, PublicFields } from "@/components/add/create-form"
import { LinkButton } from "@/components/add/deploy-layout"
import { useTakenNames } from "@/components/add/taken"
import { AmountInput } from "@/components/amount-input"
import { FoldedFields } from "@/components/folded-fields"
import { FormField, NameField, TrimmedInput } from "@/components/form-field"
import { parseQuantity } from "@/lib/amount"
import { PortNoteHint, useImageInspection } from "@/components/add/image-port"
import { RegistryLoginFields, useRegistrySecrets } from "@/components/registry-login"
import { Note, PortField, Toggle } from "@/components/add/built-service"
import { useDeploy } from "@/components/plan/deploy"
import { SecurityProfileField } from "@/components/security-profile"
import { growthWords, newDiskSize, useStorage } from "@/components/storage-class"
import { StartFields } from "@/components/start-fields"
import { useTyped } from "@/lib/typed"
import { useT } from "@/i18n"
import { createdYaml, handOff } from "@/lib/adding"
import { serviceLink } from "@/lib/place"
import { portNote, shownPort, tcpPorts } from "@/model/image-ports"
import {
  createImageService,
  hasTag,
  hostProblem,
  imageChange,
  imageOptions,
  imageProblem,
  nameFromImage,
  newImageService,
  envVariables,
  servedPortProblem,
  rightsOf,
  serviceNameProblem,
  suggestedHost,
  type ImageService,
  publishChoice,
} from "@/model/image-service"
import {
  joinImage,
  loginComplete,
  newLogin,
  registryOf,
  splitImage,
  type PullLogin,
} from "@/model/image-settings"
import { imageProfile, type Profile } from "@/model/pod-security"
import { startInvalid } from "@/model/start-command"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Select } from "@zeabur-oss/design-system/components/select"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

const MOUNT_PATH = /^\/\S*$/
const MAX_REPLICAS = rules["ImageServiceChange.replicas"].maximum

interface Extras {
  env: string
  volume: boolean
  mountPath: string
  volumeSize: string
  /** The private registry's login; none for a public image. */
  login?: PullLogin
}

const newExtras = (volumeSize: string): Extras => ({
  env: "",
  volume: false,
  mountPath: "/data",
  volumeSize,
})

/** A volume is on one server at a time, so only one replica can have it. */
const onDisk = (
  { replicas }: ImageService,
  volume: boolean,
  { mountPath, volumeSize }: Extras,
): Pick<ImageService, "replicas" | "volumes"> =>
  volume
    ? { replicas: 1, volumes: [{ name: "data", mountPath: mountPath.trim(), size: volumeSize }] }
    : { replicas }

/** What the project and the cluster let a new service have. */
function useImagePlace(project: string) {
  const options = imageOptions(rightsOf(useQuery(creatableQuery(project)).data))
  return {
    options,
    canPublish: options.publicUrl && options.port,
    domains: useQuery(clusterQuery).data?.domains ?? {},
    storage: useStorage(project),
    taken: useTakenNames(project),
  }
}

/** What the registry says about the image, and the port that follows from it. */
function useReadImage(
  project: string,
  request: Parameters<typeof useImageInspection>[1],
  asksPort: boolean,
) {
  const [typedPort, setTypedPort] = useState<string>()
  const { data: inspection, reading } = useImageInspection(project, request)
  return {
    inspection,
    reading,
    typedPort,
    portValue: shownPort(typedPort, inspection),
    setTypedPort,
    // Asked beside the name when the image does not say it.
    portUnknown: asksPort && !!inspection && tcpPorts(inspection).length === 0,
  }
}

/** What the person typed or chose, and the service it makes with the rest filled in. */
function useImageFields(project: string, start: string) {
  const place = useImagePlace(project)
  const { options, domains, taken } = place
  const [form, setForm] = useState<ImageService>(newImageService)
  const [parts, setImage] = useState(() => splitImage(start))
  const [extras, more, typedExtras] = useTyped(newExtras(newDiskSize(place.storage)))
  const [typedName, setName] = useState<string>()
  const [typedHost, setHost] = useState<string>()
  const set = (patch: Partial<ImageService>) => setForm((f) => ({ ...f, ...patch }))

  const image = joinImage(parts.name.trim(), parts.version)
  const name = typedName ?? nameFromImage(image, taken)
  const login = options.secrets ? extras.login : undefined
  const pull = pullWith(login)
  const read = useReadImage(project, { image, ...pull }, options.port)
  const { security, picked, chosen, choose } = useImageSecurity(read.inspection)
  const env = envVariables(extras.env)
  const volume = options.volume && extras.volume
  const service: ImageService = {
    ...form,
    image,
    security,
    name,
    port: options.port ? read.portValue.trim() : "",
    publicUrl:
      place.canPublish && publishChoice(form.publicChosen, form.publicUrl, domains.suffixes),
    host: typedHost ?? suggestedHost(name, project, domains.suffixes?.[0]),
    variables: env.variables,
    secretVariables: options.secrets && form.secretVariables,
    ...onDisk(form, volume, extras),
    pull,
  }
  return {
    project,
    ...place,
    service,
    parts,
    setImage,
    extras,
    more,
    set,
    setName,
    setHost,
    login,
    ...read,
    badEnv: env.bad,
    volume,
    // The image as one: leaving its field moves a tag to the version.
    typed: [image, form, typedExtras, typedName, typedHost, read.typedPort, chosen],
    profile: { value: security, picked, onChange: choose },
  }
}

type ImageFields = ReturnType<typeof useImageFields>

function problemsOf({ service, extras, login, volume, badEnv, taken }: ImageFields) {
  const image = imageProblem(service.image)
  // Without an image there is no port to read yet: ask for the image alone.
  const early = image && !service.port
  return {
    image,
    name: serviceNameProblem(service.name, taken),
    host: service.publicUrl ? hostProblem(service.host) : undefined,
    port: early ? undefined : servedPortProblem(service.port, service.publicUrl, service.variables),
    env: badEnv.length > 0,
    mountPath: volume && !MOUNT_PATH.test(extras.mountPath.trim()),
    volumeSize: volume && parseQuantity(extras.volumeSize) === undefined,
    registry: login && !loginComplete(login),
    start: startInvalid(service.start),
  }
}

/** The fields, and how each shows what is wrong with it. */
interface FieldProps {
  fields: ImageFields
  problems: ReturnType<typeof problemsOf>
  check: Check
}

/** "Docker image": a Deployment, and a Service, Ingress, volume and Secrets as the form asks.
 * `start` is the image to begin with. */
export function ImageForm({ project, start }: { project: string; start: string }) {
  const t = useT()
  const navigate = useNavigate()
  const router = useRouter()
  const fields = useImageFields(project, start)
  const { service, domains, set } = fields
  const { name, publicUrl, host } = service
  const problems = problemsOf(fields)
  const check = useCheck(fields.reading || Object.values(problems).some(Boolean))
  const place = (deployed: string) => serviceLink(project, { kind: "Deployment", name: deployed })
  const deployment = useDeploy(project, () => void navigate(place(name)))
  const ask = () => ({
    title: t("add.planImage", name),
    changes: createImageService(service),
    view: router.buildLocation(place(name)).href,
  })
  const edit = useMutation({
    mutationFn: async () => await zeabur.previewImageService(project, imageChange(service)),
    onSuccess: ({ changes }) => {
      handOff(project, createdYaml(changes))
      void navigate({ to: "/projects/$project/create/yaml", params: { project } })
    },
  })
  const parts = { fields, problems, check }
  return (
    <CreateForm
      choosesServers
      project={project}
      check={check}
      ask={ask}
      deployment={
        edit.error
          ? { ...deployment, refusal: deployment.refusal ?? toProblem(edit.error) }
          : deployment
      }
      read={{ pending: fields.reading, typed: fields.typed }}
      action={t("action.deploy")}
      made={[
        { name, detail: t("deploy.fromImage") },
        ...madeDomain(t, publicUrl ? host : "", domains),
      ]}
      links={
        <LinkButton
          onClick={() => {
            if (check.check()) edit.mutate()
          }}
        >
          {t("add.editYaml")}
        </LinkButton>
      }
    >
      <ImageField {...parts} />
      <NameField
        label={t("db.field.name")}
        error={
          check.shown(problems.name, () => t(`add.problem.name.${problems.name ?? "empty"}`))[0]
        }
        value={name}
        onChange={fields.setName}
      />
      {fields.portUnknown ? <ImagePort {...parts} /> : null}
      <PublicFields
        project={project}
        canPublish={fields.canPublish}
        on={publicUrl}
        onToggle={(on) => set({ publicUrl: on, publicChosen: true })}
        host={host}
        onHost={fields.setHost}
        domains={domains}
        error={check.shown(problems.host, () => t(`add.problem.host.${problems.host ?? "empty"}`))}
      />
      <ImageMore {...parts} />
    </CreateForm>
  )
}

function ImageField({ fields, problems, check }: FieldProps) {
  const t = useT()
  const { parts, setImage, service } = fields
  const { name, version } = parts
  const { image } = service
  return (
    <div className="grid grid-cols-1 gap-5 sm:grid-cols-3">
      <div className="sm:col-span-2">
        <FormField
          label={t("add.field.image")}
          errors={check.shown(problems.image, () =>
            t(`add.problem.image.${problems.image ?? "empty"}`),
          )}
        >
          <Input
            size="sm"
            mono
            value={name}
            placeholder="ghcr.io/acme/web"
            autoComplete="off"
            spellCheck={false}
            autoFocus
            onChange={(event) => setImage({ name: event.target.value, version })}
            onBlur={() => {
              if (hasTag(name)) setImage(splitImage(name.trim()))
            }}
          />
        </FormField>
      </div>
      <FormField label={t("images.version")} hint={image && !hasTag(image) ? t("add.noTag") : null}>
        <TrimmedInput
          size="sm"
          mono
          value={version}
          placeholder="latest"
          autoComplete="off"
          spellCheck={false}
          onValue={(next) => setImage({ name, version: next })}
        />
      </FormField>
    </div>
  )
}

function ImagePort({ fields, problems, check }: FieldProps) {
  const t = useT()
  const { portValue, setTypedPort, inspection } = fields
  const note = portNote(portValue, inspection)
  return (
    <PortField
      value={portValue}
      onChange={setTypedPort}
      hint={
        note ? (
          <PortNoteHint note={note} port={portValue} onPick={setTypedPort} />
        ) : (
          t("add.portHint")
        )
      }
      error={check.shown(problems.port, () => t(`add.problem.port.${problems.port ?? "invalid"}`))}
    />
  )
}

/** The settings most people leave alone. */
function ImageMore(props: FieldProps) {
  const t = useT()
  const { fields, problems, check } = props
  const { project, options, service, extras, more, volume, portUnknown, set } = fields
  const { env, mountPath, volumeSize, registry, start } = problems
  const port = portUnknown ? undefined : problems.port
  return (
    <FoldedFields
      refused={check.tried && [env, mountPath, volumeSize, registry, port, start].some(Boolean)}
    >
      <div className="grid grid-cols-1 gap-5 sm:grid-cols-2">
        {options.port && !portUnknown ? <ImagePort {...props} /> : null}
        <FormField label={t("add.replicas")} hint={volume ? t("add.replicasFixed") : undefined}>
          <Select
            size="sm"
            className="w-full"
            value={String(service.replicas)}
            disabled={volume}
            onValueChange={(replicas) => set({ replicas: Number(replicas) })}
            items={Array.from({ length: MAX_REPLICAS }, (_, i) => ({
              value: String(i + 1),
              label: String(i + 1),
            }))}
          />
        </FormField>
      </div>
      <StartFields
        title={t("start.title")}
        hint={t("start.optional")}
        value={service.start}
        set={(patch) => set({ start: { ...service.start, ...patch } })}
        tried={check.tried}
        program={fields.inspection?.entrypoint}
      />
      <Variables {...props} />
      {options.volume ? <VolumeFields {...props} /> : <Note>{t("add.noVolume")}</Note>}
      {options.secrets ? (
        <PrivateRegistry
          project={project}
          image={service.image}
          value={extras.login}
          tried={check.tried}
          onChange={(login) => more({ login })}
        />
      ) : null}
      <SecurityProfileField project={project} {...fields.profile} />
    </FoldedFields>
  )
}

function Variables({ fields, problems, check }: FieldProps) {
  const t = useT()
  const { service, options, extras, more, set, badEnv } = fields
  const { name, variables } = service
  return (
    <>
      <FormField
        label={t("add.variables")}
        hint={t("add.variablesHint")}
        errors={check.shown(problems.env, () => t("add.variablesBad", badEnv.join(", ")))}
      >
        <Textarea
          mono
          rows={4}
          value={extras.env}
          placeholder={"DATABASE_URL=postgres://…\nLOG_LEVEL=info"}
          spellCheck={false}
          onChange={(event) => more({ env: event.target.value })}
        />
      </FormField>
      {options.secrets ? (
        variables.length > 0 ? (
          <Toggle
            checked={service.secretVariables}
            onChange={(secretVariables) => set({ secretVariables })}
            label={t("add.variablesSecret", `${name || "…"}-env`)}
          />
        ) : null
      ) : (
        <Note>{t("add.noSecrets")}</Note>
      )}
    </>
  )
}

function VolumeFields({ fields, problems, check }: FieldProps) {
  const t = useT()
  const { storage, extras, more, volume } = fields
  return (
    <div className="flex flex-col gap-3">
      <Toggle
        checked={extras.volume}
        onChange={(on) => more({ volume: on })}
        label={t("add.volume")}
      />
      {volume ? (
        <>
          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <FormField
              label={t("add.volumePath")}
              errors={check.shown(problems.mountPath, () => t("add.problem.volumePath"))}
            >
              <Input
                size="sm"
                mono
                value={extras.mountPath}
                onChange={(event) => more({ mountPath: event.target.value })}
              />
            </FormField>
            <FormField
              label={t("add.volumeSize")}
              hint={growthWords(t, storage)}
              errors={check.shown(problems.volumeSize, () => t("storage.problem.badSize"))}
            >
              <AmountInput
                dimension="bytes"
                value={extras.volumeSize}
                onChange={(volumeSize) => more({ volumeSize })}
              />
            </FormField>
          </div>
          <Note>{t("add.volumeRecreate")}</Note>
        </>
      ) : null}
    </div>
  )
}

function pullWith(login: PullLogin | undefined): ImageService["pull"] {
  if (!login || !loginComplete(login)) return undefined
  return "secret" in login
    ? { pullSecret: login.secret }
    : { registry: { ...login, server: login.server.trim() } }
}

function PrivateRegistry({
  project,
  image,
  value,
  tried,
  onChange,
}: {
  project: string
  image: string
  value: PullLogin | undefined
  tried: boolean
  onChange: (login: PullLogin | undefined) => void
}) {
  const t = useT()
  const { saved } = useRegistrySecrets(project)
  const server = image.trim() ? registryOf(image) : undefined
  return (
    <div className="flex flex-col gap-3">
      <Toggle
        checked={value !== undefined}
        onChange={(on) => onChange(on ? newLogin(server) : undefined)}
        label={t("add.registry")}
      />
      {value ? (
        <RegistryLoginFields
          value={value}
          saved={saved}
          server={server}
          tried={tried}
          onChange={onChange}
        />
      ) : null}
    </div>
  )
}

/** Strict when the image runs as a numeric user other than root, until the person chooses; and
 * why, while Zeabur chose. */
function useImageSecurity(inspection: { user?: string | null } | undefined) {
  const t = useT()
  const user = inspection?.user
  const [chosen, choose] = useState<Profile>()
  const security = chosen ?? imageProfile(user)
  let picked: string | undefined
  if (chosen === undefined && user != null)
    picked =
      security === "restricted"
        ? t("security.picked.restricted", user)
        : t("security.picked.baseline")
  return { security, picked, chosen, choose }
}
