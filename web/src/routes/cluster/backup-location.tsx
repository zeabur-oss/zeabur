// Where Velero's backups go: what the location is, and the form that sets it.
import {
  CollapsibleTrigger,
  CollapsibleContent,
  Collapsible,
} from "@zeabur-oss/design-system/components/collapsible"
import { Fact, Facts } from "@zeabur-oss/design-system/components/facts"
import { Card } from "@zeabur-oss/design-system/components/card"
import WarningIcon from "~icons/ph/warning"
import type { ReactNode } from "react"
import { Input } from "@zeabur-oss/design-system/components/input"

import type { Schemas } from "@/api/client"
import { Ago } from "@/components/bits"
import { FormField } from "@/components/form-field"
import type { Gate } from "@/components/gate"
import { DestinationPicker } from "@/components/s3-fields"
import { StatusPill } from "@/components/status"
import { useT } from "@/i18n"
import {
  insideCluster,
  locationBadge,
  locationProblems,
  locationRequest,
  pickLocation,
  type LocationForm,
} from "@/model/cluster-backups"
import { formBox, useCheckedForm } from "@/routes/cluster/backup-form"
import { CaField } from "@/routes/cluster/s3-destinations"
import { FormButtons } from "@/routes/cluster/form-parts"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"

type Request = Schemas.BackupsPlanRequest

export function LocationView({
  location,
  keysFrom,
}: {
  location: Schemas.VeleroLocation
  keysFrom?: string | null
}) {
  const t = useT()
  return (
    <>
      <Card>
        <Facts>
          <Fact label={t("clusterBackups.bucket")}>
            <span className="min-w-0 truncate type-mono" translate="no">
              {location.prefix ? `${location.bucket}/${location.prefix}` : location.bucket}
            </span>
          </Fact>
          <Fact label={t("clusterBackups.endpoint")}>
            <span className="min-w-0 truncate type-mono" translate="no">
              {location.endpoint ?? t("clusterBackups.awsS3")}
            </span>
            {location.region ? (
              <span className="type-meta text-secondary" translate="no">
                {location.region}
              </span>
            ) : null}
          </Fact>
          <Fact label={t("clusterBackups.status")}>
            <LocationState location={location} />
            {location.lastValidatedAt ? (
              <span className="type-meta text-secondary">
                {t("clusterBackups.checked")} <Ago iso={location.lastValidatedAt} />
              </span>
            ) : null}
          </Fact>
          <CaFrom name={location.caCertRef} />
          <KeysFrom name={keysFrom} />
        </Facts>
      </Card>
      <LocationNotes location={location} />
    </>
  )
}

export function LocationState({ location }: { location: Schemas.VeleroLocation }) {
  const t = useT()
  const badge = locationBadge(t, location)
  return <StatusPill health={badge.health}>{badge.label}</StatusPill>
}

function CaFrom({ name }: { name?: string | null }) {
  const t = useT()
  if (!name) return null
  return (
    <Fact label={t("s3d.caCert")}>
      <span className="min-w-0 truncate type-mono" translate="no">
        {name}
      </span>
    </Fact>
  )
}

export function LocationProblem({ location }: { location: Schemas.VeleroLocation }) {
  const t = useT()
  if (location.phase !== "Unavailable" || !location.problem) return null
  return (
    <p className="type-meta text-secondary">
      {t(`clusterBackups.locationProblem.${location.problem}`)}
    </p>
  )
}

/** Why Velero cannot reach the location, and a store inside the cluster. */
function LocationNotes({ location }: { location: Schemas.VeleroLocation }) {
  return (
    <>
      <LocationProblem location={location} />
      {location.endpoint && insideCluster(location.endpoint) ? <InsideWarning /> : null}
    </>
  )
}

function KeysFrom({ name }: { name?: string | null }) {
  const t = useT()
  if (!name) return null
  return (
    <Fact label={t("clusterBackups.kube.keys")}>
      <span className="type-meta text-secondary">{t("s3d.from", name)}</span>
    </Fact>
  )
}

function InsideWarning() {
  const t = useT()
  return (
    <Alert variant="warn">
      <WarningIcon aria-hidden="true" />
      <AlertDescription>{t("clusterBackups.inside")}</AlertDescription>
    </Alert>
  )
}

function LocationKeys({
  form,
  set,
  hint,
  errors,
}: {
  form: LocationForm
  set: (patch: Partial<LocationForm>) => void
  hint?: string
  errors: string[]
}) {
  const t = useT()
  const key = (field: "accessKeyId" | "secretAccessKey") => ({
    mono: true,
    value: form[field],
    onChange: (event: { target: { value: string } }) => set({ [field]: event.target.value }),
  })
  return (
    <>
      <FormField label={t("clusterBackups.accessKey")} hint={hint} errors={errors}>
        <Input {...key("accessKeyId")} autoComplete="off" spellCheck={false} />
      </FormField>
      <FormField label={t("clusterBackups.secretKey")}>
        <Input {...key("secretAccessKey")} type="password" autoComplete="new-password" />
      </FormField>
    </>
  )
}

export function LocationEditor({
  editing,
  initial,
  gate,
  onCancel,
  onReview,
  footer,
}: {
  footer?: ReactNode
  editing: boolean
  initial: LocationForm
  gate: Gate
  onCancel?: () => void
  onReview: (request: Request) => void
}) {
  const t = useT()
  const { form, set, setTried, problems, error } = useCheckedForm(initial, (f) =>
    locationProblems(f, editing),
  )
  const text = (field: keyof LocationForm, placeholder?: string) => ({
    mono: true,
    value: form[field],
    placeholder,
    autoComplete: "off",
    spellCheck: false,
    onChange: (event: { target: { value: string } }) => set({ [field]: event.target.value }),
  })
  return (
    <form
      className={formBox}
      onSubmit={(event) => {
        event.preventDefault()
        setTried(true)
        if (problems.length === 0) onReview(locationRequest(form))
      }}
    >
      <DestinationPicker
        value={form.destination}
        blank={!editing && !form.endpoint && !form.bucket && !form.accessKeyId}
        onPick={(d) => set(pickLocation(d))}
      />
      <FormField
        label={t("clusterBackups.endpoint")}
        hint={t("clusterBackups.endpointHint")}
        errors={error("endpoint")}
      >
        <Input {...text("endpoint", "https://<account>.r2.cloudflarestorage.com")} />
      </FormField>
      {insideCluster(form.endpoint) ? <InsideWarning /> : null}
      <FormField label={t("clusterBackups.bucket")} errors={error("bucket")}>
        <Input {...text("bucket")} />
      </FormField>
      {form.destination === undefined ? (
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <LocationKeys
            form={form}
            set={set}
            hint={editing ? t("clusterBackups.keepKeys") : undefined}
            errors={[...error("keys"), ...error("bothKeys")]}
          />
        </div>
      ) : null}
      <Collapsible>
        <CollapsibleTrigger>{t("clusterBackups.advanced")}</CollapsibleTrigger>
        <CollapsibleContent keepMounted>
          <div className="mt-3 flex flex-col gap-4">
            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <FormField
                label={t("clusterBackups.folder")}
                hint={t("clusterBackups.folderHint")}
                errors={error("prefix")}
              >
                <Input {...text("prefix", "zeabur")} />
              </FormField>
              <FormField label={t("clusterBackups.region")} hint={t("clusterBackups.regionHint")}>
                <Input {...text("region", "us-east-1")} />
              </FormField>
            </div>
            {form.destination === undefined ? (
              <CaField
                value={form.caCert}
                hint={editing ? t("clusterBackups.keepCa") : undefined}
                onChange={(caCert) => set({ caCert })}
              />
            ) : null}
          </div>
        </CollapsibleContent>
      </Collapsible>
      {footer ?? <FormButtons gate={gate} onCancel={onCancel} />}
    </form>
  )
}
