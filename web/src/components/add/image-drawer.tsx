import { useQuery } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import { useState } from "react"
import CaretRightIcon from "~icons/ph/caret-right"

import { clusterQuery, creatableQuery } from "@/api/queries"
import { rules } from "@/api/rules"
import * as zeabur from "@/api/zeabur"
import { useTakenNames } from "@/components/add/taken"
import { AmountInput } from "@/components/amount-input"
import { FormField } from "@/components/form-field"
import { parseQuantity } from "@/lib/amount"
import { PlanDrawer } from "@/components/plan/plan-drawer"
import { PortNoteHint, useImageInspection } from "@/components/add/image-port"
import { RegistryLoginFields, useRegistrySecrets } from "@/components/registry-login"
import { Note, PortField, PublicUrlFields, Toggle } from "@/components/add/built-service"
import { usePlanStep } from "@/components/plan/planner"
import { SecurityProfileField } from "@/components/security-profile"
import { growthWords, newDiskSize, useStorage } from "@/components/storage-class"
import { useTyped } from "@/lib/typed"
import { useT } from "@/i18n"
import { createdYaml, handOff } from "@/lib/adding"
import { serviceLink } from "@/lib/place"
import { portNote, shownPort } from "@/model/image-ports"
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
  portProblem,
  rightsOf,
  serviceNameProblem,
  suggestedHost,
  type ImageService,
  publishChoice,
} from "@/model/image-service"
import { loginComplete, newLogin, registryOf, type PullLogin } from "@/model/image-settings"
import { imageProfile, type Profile } from "@/model/pod-security"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@zeabur-oss/design-system/components/collapsible"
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

/** "Docker image": a Deployment, and a Service, Ingress, volume and Secrets as the form asks, in
 * one plan. */
export function ImageDrawer({
  project,
  start = "",
  onClose,
}: {
  project: string
  /** The image to start with. */
  start?: string
  onClose: () => void
}) {
  const t = useT()
  const storage = useStorage(project)
  const navigate = useNavigate()
  const domains = useQuery(clusterQuery).data?.domains ?? {}
  const options = imageOptions(rightsOf(useQuery(creatableQuery(project)).data))
  const taken = useTakenNames(project)
  const [form, setForm] = useState<ImageService>(() => ({ ...newImageService(), image: start }))
  const [extras, more] = useTyped(newExtras(newDiskSize(storage)))
  const [named, setNamed] = useState(false)
  const [hosted, setHosted] = useState(false)
  const [tried, setTried] = useState(false)
  const [moreShown, setMoreShown] = useState(false)
  const set = (patch: Partial<ImageService>) => setForm((f) => ({ ...f, ...patch }))

  const name = named ? form.name : form.image.trim() ? nameFromImage(form.image, taken) : ""
  const [typedPort, setTypedPort] = useState<string>()
  const login = options.secrets ? extras.login : undefined
  const pull = pullWith(login)
  const inspection = useImageInspection(project, {
    image: form.image.trim(),
    ...pull,
  }).data
  const { security, picked, choose } = useImageSecurity(inspection)
  const portValue = shownPort(typedPort, inspection)
  const note = portNote(portValue, inspection)
  const port = options.port ? portValue.trim() : ""
  const publish = publishChoice(form.publicChosen, form.publicUrl, domains.suffixes)
  const publicUrl = options.publicUrl && port !== "" && publish
  const host = hosted ? form.host : suggestedHost(name, project, domains.suffixes?.[0])
  const env = parseEnv(extras.env)
  const secrets = options.secrets
  const volume = options.volume && extras.volume

  const service = (): ImageService => ({
    ...form,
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

  const problems = {
    image: imageProblem(form.image),
    name: serviceNameProblem(name, taken),
    port: portProblem(port),
    host: publicUrl ? hostProblem(host) : undefined,
    env: env.bad.length > 0,
    mountPath: volume && !MOUNT_PATH.test(extras.mountPath.trim()),
    volumeSize: volume && parseQuantity(extras.volumeSize) === undefined,
    registry: login && !loginComplete(login),
  }
  const blocked = Object.values(problems).some(Boolean)
  const shown = (problem: unknown, text: () => string) => (tried && problem ? [text()] : [])

  const planner = usePlanStep(project, onClose, () => {
    void navigate(serviceLink(project, { kind: "Deployment", name }))
  })
  const review = () => {
    setTried(true)
    if (blocked) return
    planner.plan({
      title: t("add.planImage", name),
      changes: createImageService(service()),
    })
  }
  const editYaml = async () => {
    const { changes } = await zeabur.previewImageService(project, imageChange(service()))
    handOff(project, createdYaml(changes))
    onClose()
    void navigate({ to: "/projects/$project/create/yaml", params: { project } })
  }

  const moreOpen =
    tried && (problems.env || problems.mountPath || problems.volumeSize || problems.registry)

  return (
    <PlanDrawer
      step={planner}
      onClose={onClose}
      title={t("add.imageTitle")}
      description={t("add.imageBody", project)}
      footer={
        <div className="flex w-full flex-wrap items-center gap-2">
          <Button
            variant="ghost"
            size="sm"
            className="-ml-3"
            onClick={() => void editYaml().catch(() => setTried(true))}
            disabled={form.image.trim() === ""}
          >
            {t("add.editYaml")}
          </Button>
          <div className="ml-auto flex gap-2">
            <Button variant="ghost" size="sm" onClick={onClose}>
              {t("edit.cancel")}
            </Button>
            <Button size="sm" onClick={review}>
              {t("edit.review")}
            </Button>
          </div>
        </div>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault()
          review()
        }}
      >
        <FormField
          label={t("add.field.image")}
          hint={form.image.trim() && !hasTag(form.image) ? t("add.noTag") : undefined}
          errors={shown(problems.image, () => t(`add.problem.image.${problems.image ?? "empty"}`))}
        >
          <Input
            size="sm"
            mono
            value={form.image}
            placeholder="ghcr.io/acme/web:1.4"
            autoComplete="off"
            spellCheck={false}
            autoFocus
            onChange={(event) => set({ image: event.target.value })}
          />
        </FormField>
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <FormField
            label={t("db.field.name")}
            errors={shown(problems.name, () => t(`add.problem.name.${problems.name ?? "empty"}`))}
          >
            <Input
              size="sm"
              mono
              value={name}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => {
                setNamed(true)
                set({ name: event.target.value.trim() })
              }}
            />
          </FormField>
          {options.port ? (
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
              error={shown(problems.port, () => t("add.problem.port.invalid"))}
            />
          ) : null}
        </div>
        <PublicUrlFields
          project={project}
          port={port}
          canPublish={options.publicUrl}
          on={publish}
          onToggle={(publicUrl) => set({ publicUrl, publicChosen: true })}
          host={host}
          onHost={(typed) => {
            setHosted(true)
            set({ host: typed })
          }}
          domains={domains}
          error={shown(problems.host, () => t(`add.problem.host.${problems.host ?? "empty"}`))}
        />
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <FormField label={t("add.replicas")} hint={volume ? t("add.replicasFixed") : undefined}>
            <Select
              size="sm"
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
        <Collapsible open={moreShown || moreOpen} onOpenChange={setMoreShown}>
          <CollapsibleTrigger variant="disclosure">
            <CaretRightIcon aria-hidden="true" />
            {t("add.more")}
          </CollapsibleTrigger>
          {moreShown || moreOpen ? null : (
            <p className="mt-1 type-meta text-muted-foreground">{t("add.moreSummary")}</p>
          )}
          <CollapsibleContent>
            <div className="flex flex-col gap-4 pt-4">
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
                  image={form.image}
                  value={extras.login}
                  tried={tried}
                  onChange={(login) => more({ login })}
                />
              ) : null}
              <SecurityProfileField
                project={project}
                value={security}
                picked={picked}
                onChange={choose}
              />
            </div>
          </CollapsibleContent>
        </Collapsible>
      </form>
    </PlanDrawer>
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
