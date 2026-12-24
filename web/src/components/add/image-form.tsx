import { useMutation, useQuery } from "@tanstack/react-query"
import { useNavigate, useRouter } from "@tanstack/react-router"
import { useRef, useState } from "react"

import { toProblem } from "@/api/client"
import { clusterQuery, creatableQuery } from "@/api/queries"
import { rules } from "@/api/rules"
import * as zeabur from "@/api/zeabur"
import { useCheck } from "@/components/add/check"
import {
  CreateForm,
  madeDomain,
  More,
  PublicFields,
  useAfterRead,
} from "@/components/add/create-form"
import { LinkButton } from "@/components/add/deploy-layout"
import { useTakenNames } from "@/components/add/taken"
import { AmountInput } from "@/components/amount-input"
import { FormField, NameField, TrimmedInput } from "@/components/form-field"
import { parseQuantity } from "@/lib/amount"
import { PortNoteHint, useImageInspection } from "@/components/add/image-port"
import { RegistryLoginFields, useRegistrySecrets } from "@/components/registry-login"
import { Note, PortField, Toggle } from "@/components/add/built-service"
import { useDeploy } from "@/components/plan/deploy"
import { SecurityProfileField } from "@/components/security-profile"
import { growthWords, newDiskSize, useStorage } from "@/components/storage-class"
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
  parseEnv,
  joinImage,
  imageParts,
  servedPortProblem,
  rightsOf,
  serviceNameProblem,
  suggestedHost,
  type ImageService,
  publishChoice,
} from "@/model/image-service"
import { loginComplete, newLogin, registryOf, type PullLogin } from "@/model/image-settings"
import { imageProfile, type Profile } from "@/model/pod-security"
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

/** "Docker image": a Deployment, and a Service, Ingress, volume and Secrets as the form asks.
 * `start` is the image to begin with. */
export function ImageForm({ project, start }: { project: string; start: string }) {
  const t = useT()
  const storage = useStorage(project)
  const navigate = useNavigate()
  const router = useRouter()
  const domains = useQuery(clusterQuery).data?.domains ?? {}
  const options = imageOptions(rightsOf(useQuery(creatableQuery(project)).data))
  const taken = useTakenNames(project)
  const [form, setForm] = useState<ImageService>(newImageService)
  const [{ repository, tag }, setImage] = useState(() => imageParts(start))
  const [extras, more] = useTyped(newExtras(newDiskSize(storage)))
  const [named, setNamed] = useState(false)
  const [hosted, setHosted] = useState(false)
  const set = (patch: Partial<ImageService>) => setForm((f) => ({ ...f, ...patch }))

  const image = joinImage(repository.trim(), tag)
  const name = named ? form.name : nameFromImage(image, taken)
  const [typedPort, setTypedPort] = useState<string>()
  const login = options.secrets ? extras.login : undefined
  const pull = pullWith(login)
  const { data: inspection, reading } = useImageInspection(project, { image, ...pull })
  const { security, picked, choose } = useImageSecurity(inspection)
  const portValue = shownPort(typedPort, inspection)
  const port = options.port ? portValue.trim() : ""
  // Asked beside the name when the image does not say it.
  const portUnknown = options.port && !!inspection && tcpPorts(inspection).length === 0
  const publicUrl =
    options.publicUrl &&
    options.port &&
    publishChoice(form.publicChosen, form.publicUrl, domains.suffixes)
  const host = hosted ? form.host : suggestedHost(name, project, domains.suffixes?.[0])
  const env = parseEnv(extras.env)
  const secrets = options.secrets
  const volume = options.volume && extras.volume

  const service = (): ImageService => ({
    ...form,
    image,
    security,
    name,
    port,
    publicUrl,
    host,
    variables: env.variables,
    secretVariables: secrets && form.secretVariables,
    volumes: volume
      ? [{ name: "data", mountPath: extras.mountPath.trim(), size: extras.volumeSize }]
      : undefined,
    replicas: volume ? 1 : form.replicas,
    pull,
  })

  const badImage = imageProblem(image)
  // Without an image there is no port to read yet: ask for the image alone.
  const portProblem = badImage && !port.trim() ? undefined : servedPortProblem(port, publicUrl)
  const inside = {
    env: env.bad.length > 0,
    mountPath: volume && !MOUNT_PATH.test(extras.mountPath.trim()),
    volumeSize: volume && parseQuantity(extras.volumeSize) === undefined,
    registry: login && !loginComplete(login),
    port: portUnknown ? undefined : portProblem,
  }
  const problems = {
    ...inside,
    port: portProblem,
    image: badImage,
    name: serviceNameProblem(name, taken),
    host: publicUrl ? hostProblem(host) : undefined,
  }
  const check = useCheck(reading || Object.values(problems).some(Boolean))
  const { shown } = check

  const planned = useRef(name)
  const place = (deployed: string) => serviceLink(project, { kind: "Deployment", name: deployed })
  const deployment = useDeploy(project, () => void navigate(place(planned.current)))
  const ask = () => ({
    title: t("add.planImage", name),
    changes: createImageService(service()),
    view: router.buildLocation(place(name)).href,
  })
  const { run: submit, waiting } = useAfterRead(reading, () => {
    if (!check.check()) return
    planned.current = name
    void deployment.deploy(ask())
  })
  const edit = useMutation({
    mutationFn: async () => await zeabur.previewImageService(project, imageChange(service())),
    onSuccess: ({ changes }) => {
      handOff(project, createdYaml(changes))
      void navigate({ to: "/projects/$project/create/yaml", params: { project } })
    },
  })

  const note = portNote(portValue, inspection)
  const portField = (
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
      error={shown(problems.port, () => t(`add.problem.port.${problems.port ?? "invalid"}`))}
    />
  )

  return (
    <CreateForm
      project={project}
      check={check}
      ask={ask}
      deployment={
        edit.error
          ? { ...deployment, refusal: deployment.refusal ?? toProblem(edit.error) }
          : deployment
      }
      submit={submit}
      waiting={waiting}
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
      <div className="grid grid-cols-1 gap-5 sm:grid-cols-3">
        <div className="sm:col-span-2">
          <FormField
            label={t("add.field.image")}
            errors={shown(problems.image, () =>
              t(`add.problem.image.${problems.image ?? "empty"}`),
            )}
          >
            <Input
              size="sm"
              mono
              value={repository}
              placeholder="ghcr.io/acme/web"
              autoComplete="off"
              spellCheck={false}
              autoFocus
              onChange={(event) => setImage({ repository: event.target.value, tag })}
              onBlur={() => {
                if (hasTag(repository)) setImage(imageParts(repository))
              }}
            />
          </FormField>
        </div>
        <FormField label={t("deploy.tag")} hint={image && !hasTag(image) ? t("add.noTag") : null}>
          <TrimmedInput
            size="sm"
            mono
            value={tag}
            placeholder="latest"
            autoComplete="off"
            spellCheck={false}
            onValue={(next) => setImage({ repository, tag: next })}
          />
        </FormField>
      </div>
      <NameField
        label={t("db.field.name")}
        error={shown(problems.name, () => t(`add.problem.name.${problems.name ?? "empty"}`))[0]}
        value={name}
        onChange={(next) => {
          setNamed(true)
          set({ name: next })
        }}
      />
      {portUnknown ? portField : null}
      <PublicFields
        project={project}
        canPublish={options.publicUrl && options.port}
        on={publicUrl}
        onToggle={(on) => set({ publicUrl: on, publicChosen: true })}
        host={host}
        onHost={(typed) => {
          setHosted(true)
          set({ host: typed })
        }}
        domains={domains}
        error={shown(problems.host, () => t(`add.problem.host.${problems.host ?? "empty"}`))}
      />
      <More refused={check.tried && Object.values(inside).some(Boolean)}>
        <div className="grid grid-cols-1 gap-5 sm:grid-cols-2">
          {options.port && !portUnknown ? portField : null}
          <FormField label={t("add.replicas")} hint={volume ? t("add.replicasFixed") : undefined}>
            <Select
              size="sm"
              className="w-full"
              value={String(volume ? 1 : form.replicas)}
              disabled={volume}
              onValueChange={(replicas) => set({ replicas: Number(replicas) })}
              items={Array.from({ length: MAX_REPLICAS }, (_, i) => ({
                value: String(i + 1),
                label: String(i + 1),
              }))}
            />
          </FormField>
        </div>
        <FormField
          label={t("add.variables")}
          hint={t("add.variablesHint")}
          errors={shown(problems.env, () => t("add.variablesBad", env.bad.join(", ")))}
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
        {secrets ? (
          env.variables.length > 0 ? (
            <Toggle
              checked={form.secretVariables}
              onChange={(secretVariables) => set({ secretVariables })}
              label={t("add.variablesSecret", `${name || "…"}-env`)}
            />
          ) : null
        ) : (
          <Note>{t("add.noSecrets")}</Note>
        )}
        {options.volume ? (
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
                    errors={shown(problems.mountPath, () => t("add.problem.volumePath"))}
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
                    errors={shown(problems.volumeSize, () => t("storage.problem.badSize"))}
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
        ) : (
          <Note>{t("add.noVolume")}</Note>
        )}
        {secrets ? (
          <PrivateRegistry
            project={project}
            image={image}
            value={extras.login}
            tried={check.tried}
            onChange={(login) => more({ login })}
          />
        ) : null}
        <SecurityProfileField
          project={project}
          value={security}
          picked={picked}
          onChange={choose}
        />
      </More>
    </CreateForm>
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
  return { security, picked, choose }
}
