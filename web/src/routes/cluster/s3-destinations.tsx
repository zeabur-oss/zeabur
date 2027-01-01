import { useMutation, useQuery } from "@tanstack/react-query"
import { useState } from "react"
import PlusIcon from "~icons/ph/plus"
import WarningIcon from "~icons/ph/warning"

import { isUnread, type Schemas } from "@/api/client"
import * as zeabur from "@/api/zeabur"
import { refresh as refreshQuery } from "@/api/query-client"
import { s3DestinationsPlanQuery, s3DestinationsQuery } from "@/api/queries/backups"
import { PlanDiffs, PlanFrame, writeAction } from "@/components/cluster-plan"
import { FormField } from "@/components/form-field"
import { GateTip, gateOf, useGateReason } from "@/components/gate"
import { FormDrawer, ReviewFooter, ReviewForm } from "@/components/plan/plan-drawer"
import { UnreadList } from "@/components/refused"
import { useT } from "@/i18n"
import { listItems, unreadError } from "@/lib/status"
import type { Gate } from "@/components/gate"
import {
  type Destination,
  type DestinationForm,
  type DestinationProblem,
  destinationForm,
  destinationProblems,
  saveRequest,
} from "@/model/s3-destinations"
import { Alert, AlertDescription } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"
import { SectionHeader } from "@zeabur-oss/design-system/components/section-header"
import { Input } from "@zeabur-oss/design-system/components/input"
import { Textarea } from "@zeabur-oss/design-system/components/textarea"

type Request = Schemas.S3DestinationsPlanRequest
type Planned = { request: Request; title: string; destructive?: boolean }

const refresh = () => {
  void refreshQuery(s3DestinationsQuery)
}

/** The S3 destinations backup forms offer, as rows of the settings list, with the row that adds
 * one. Each is a ConfigMap and a Secret of its own namespace; a plan copies the keys into a
 * project, so no backup reads them here. New keys go to the copies in the same plan. */
export function S3DestinationRows() {
  const t = useT()
  const query = useQuery(s3DestinationsQuery)
  const gate = gateOf("changeS3Destinations", query.data?.canChange, "cluster")
  const [editing, setEditing] = useState<Destination | "new">()
  const [plan, setPlan] = useState<Planned>()
  const reason = useGateReason()(gate)
  if (query.isPending || isUnread(query))
    return (
      <li className="px-4 py-2.5 type-body text-secondary">
        {t(query.isPending ? "common.loading" : "s3d.unread")}
      </li>
    )
  const data = query.data
  const unread = unreadError(data.destinations)
  const items = listItems(data.destinations) ?? []
  const review = (planned: Planned) => {
    setEditing(undefined)
    setPlan(planned)
  }
  return (
    <>
      {unread ? (
        <li className="px-4 py-2.5">
          <UnreadList error={unread} what={t("s3d.what")} />
        </li>
      ) : null}
      {items.map((d) => (
        <DestinationRow
          key={d.name}
          destination={d}
          gate={gate}
          onEdit={() => setEditing(d)}
          onRemove={() =>
            review({
              request: { op: "remove", name: d.name },
              title: t("s3d.plan.remove", d.name),
              destructive: true,
            })
          }
        />
      ))}
      {!unread && reason ? (
        <li className="px-4 py-2.5 type-body text-secondary">{reason}</li>
      ) : null}
      {gate.open ? (
        <DestinationActions
          editing={editing}
          setEditing={setEditing}
          items={items}
          review={review}
          plan={plan}
          onClose={() => setPlan(undefined)}
        />
      ) : null}
    </>
  )
}

function DestinationActions({
  editing,
  setEditing,
  items,
  review,
  plan,
  onClose,
}: {
  editing?: Destination | "new"
  setEditing: (value: Destination | "new" | undefined) => void
  items: Destination[]
  review: (planned: Planned) => void
  plan?: Planned
  onClose: () => void
}) {
  const t = useT()
  return (
    <li id="s3-destinations" className="px-2 py-1.5">
      <Button size="sm" variant="ghost" onClick={() => setEditing("new")}>
        <PlusIcon aria-hidden="true" data-icon="inline-start" />
        {t("s3d.add")}
      </Button>
      {editing ? (
        <DestinationEditor
          editing={editing === "new" ? undefined : editing}
          taken={items.map((d) => d.name)}
          onCancel={() => setEditing(undefined)}
          onReview={(request) => review({ request, title: t("s3d.plan.save", request.name) })}
        />
      ) : null}
      {plan ? <DestinationsPlan planned={plan} onClose={onClose} /> : null}
    </li>
  )
}

/** The destinations on their own: the backups of databases and disks use them without Velero. */
export function S3Destinations() {
  const t = useT()
  return (
    <section aria-label={t("s3d.title")} className="flex flex-col gap-3">
      <SectionHeader title={t("s3d.title")} />
      <Card variant="list">
        <ul className="flex flex-col divide-y divide-main">
          <S3DestinationRows />
        </ul>
      </Card>
    </section>
  )
}

function DestinationRow({
  destination,
  gate,
  onEdit,
  onRemove,
}: {
  destination: Destination
  gate: Gate
  onEdit: () => void
  onRemove: () => void
}) {
  const t = useT()
  const where = [destination.bucket, destination.prefix].filter(Boolean).join("/")
  return (
    <li className="flex min-h-14 min-w-0 flex-wrap items-center gap-x-4 gap-y-1 px-4 py-2.5">
      <div className="flex min-w-0 flex-1 basis-48 flex-col gap-0.5">
        <span className="truncate type-body font-medium text-main" translate="no">
          {destination.name}
        </span>
        <span className="type-meta wrap-anywhere text-secondary">
          {[
            t("s3d.pick"),
            where,
            destination.endpoint,
            destination.region,
            destination.caCert ? t("s3d.ownCa") : "",
          ]
            .filter(Boolean)
            .join(t("common.sep"))}
        </span>
      </div>
      <div className="ml-auto flex shrink-0 items-center gap-1">
        <GateTip gate={gate}>
          <Button size="sm" variant="ghost" onClick={onRemove}>
            {t("projectSettings.removeAction")}
          </Button>
        </GateTip>
        <GateTip gate={gate}>
          <Button size="sm" variant="secondary" onClick={onEdit}>
            {t("clusterBackups.edit")}
          </Button>
        </GateTip>
      </div>
    </li>
  )
}

type Label =
  | "clusterBackups.endpoint"
  | "clusterBackups.bucket"
  | "clusterBackups.folder"
  | "clusterBackups.region"
  | "clusterBackups.accessKey"

const fields: {
  key: Exclude<keyof DestinationForm, "caCert">
  label: Label
  problem?: DestinationProblem
  placeholder?: string
}[] = [
  {
    key: "endpoint",
    label: "clusterBackups.endpoint",
    problem: "endpoint",
    placeholder: "https://<account>.r2.cloudflarestorage.com",
  },
  { key: "bucket", label: "clusterBackups.bucket", problem: "bucket" },
  { key: "prefix", label: "clusterBackups.folder", problem: "prefix", placeholder: "zeabur" },
  { key: "region", label: "clusterBackups.region", placeholder: "auto" },
  { key: "accessKeyId", label: "clusterBackups.accessKey", problem: "keys" },
]

const ownProblems = {
  name: "projects.problem.invalid",
  taken: "s3d.problem.taken",
} as const

const problemText = (p: DestinationProblem) =>
  p === "name" || p === "taken" ? ownProblems[p] : (`clusterBackups.problem.${p}` as const)

function DestinationEditor({
  editing,
  taken,
  onCancel,
  onReview,
}: {
  editing?: Destination
  taken: string[]
  onCancel: () => void
  onReview: (request: Extract<Request, { op: "save" }>) => void
}) {
  const t = useT()
  const [form, setForm] = useState(() => destinationForm(editing))
  const [tried, setTried] = useState(false)
  const problems = destinationProblems(form, taken, editing !== undefined)
  const errors = (...these: (DestinationProblem | undefined)[]) =>
    these
      .filter((p): p is DestinationProblem => !!p && tried && problems.includes(p))
      .map((p) => t(problemText(p)))
  const input = (key: keyof DestinationForm, placeholder?: string) => (
    <Input
      size="sm"
      mono
      autoFocus={key === (editing ? "endpoint" : "name")}
      value={form[key]}
      placeholder={placeholder}
      autoComplete="off"
      spellCheck={false}
      onChange={(event) => setForm((f) => ({ ...f, [key]: event.target.value }))}
    />
  )
  const review = () => {
    setTried(true)
    if (problems.length === 0) onReview(saveRequest(form))
  }
  return (
    <FormDrawer
      onClose={onCancel}
      title={editing ? t("s3d.edit", editing.name) : t("s3d.add")}
      footer={<ReviewFooter onCancel={onCancel} onReview={review} />}
    >
      <ReviewForm onReview={review}>
        {editing ? null : (
          <FormField label={t("vars.name")} errors={errors("name", "taken")}>
            {input("name", "r2-backups")}
          </FormField>
        )}
        {fields.map((f) => (
          <FormField key={f.key} label={t(f.label)} errors={errors(f.problem)}>
            {input(f.key, f.placeholder)}
          </FormField>
        ))}
        <FormField
          label={t("clusterBackups.secretKey")}
          hint={editing ? t("clusterBackups.keepKeys") : undefined}
        >
          <Input
            size="sm"
            mono
            type="password"
            value={form.secretAccessKey}
            autoComplete="new-password"
            onChange={(event) => setForm((f) => ({ ...f, secretAccessKey: event.target.value }))}
          />
        </FormField>
        <CaField value={form.caCert} onChange={(caCert) => setForm((f) => ({ ...f, caCert }))} />
        {/* The footer's button is outside the form, so Enter needs one in it. */}
        <button type="submit" hidden />
      </ReviewForm>
    </FormDrawer>
  )
}

/** The CA certificates of a store whose certificate a private CA signs, such as a self-hosted
 * MinIO's. */
export function CaField({
  value,
  hint,
  onChange,
}: {
  value: string
  hint?: string
  onChange: (value: string) => void
}) {
  const t = useT()
  return (
    <FormField label={t("s3d.caCert")} hint={hint ?? t("s3d.caCertHint")}>
      <Textarea
        rows={3}
        size="sm"
        mono
        value={value}
        placeholder="-----BEGIN CERTIFICATE-----"
        autoComplete="off"
        onChange={(event) => onChange(event.target.value)}
      />
    </FormField>
  )
}

const writeText = {
  create: "clusterBackups.plan.create",
  patch: "clusterBackups.plan.patch",
  delete: "notify.plan.delete",
} as const

/** The namespace the destinations live in; a key Secret outside it is a copy. */
const DESTINATIONS_NAMESPACE = "zeabur-s3-destinations"

const isCopy = ({ target }: Schemas.ClusterWrite) =>
  target.kind === "Secret" && target.namespace !== DESTINATIONS_NAMESPACE

function DestinationsPlan({ planned, onClose }: { planned: Planned; onClose: () => void }) {
  const t = useT()
  const plan = useQuery(s3DestinationsPlanQuery(planned.request))
  const apply = useMutation({
    mutationFn: async (data: Schemas.S3DestinationsPlan) =>
      await zeabur.applyS3Destinations({ request: planned.request, writes: data.writes }),
    onSuccess: () => {
      refresh()
      onClose()
    },
    onError: refresh,
  })
  return (
    <PlanFrame
      title={planned.title}
      plan={plan}
      apply={apply}
      action={planned.destructive ? t("projectSettings.removeAction") : t("s3d.save")}
      destructive={planned.destructive}
      ready={(data) => (data?.writes.length ?? 0) > 0}
      onClose={onClose}
    >
      {(data) => (
        <>
          {data.writes.length === 0 ? <p>{t("clusterBackups.plan.nothing")}</p> : null}
          <ul className="flex flex-col gap-1">
            {data.writes.map((w) => (
              <li key={`${w.target.namespace}/${w.target.kind}/${w.target.name}`}>
                {isCopy(w)
                  ? t("s3d.plan.copy", w.target.name, w.target.namespace ?? "")
                  : t(writeText[writeAction(w)], `${w.target.kind}/${w.target.name}`)}
              </li>
            ))}
          </ul>
          <KeptCopies plan={data} />
          <p className="type-meta text-muted-foreground">{t("clusterBackups.plan.keysHidden")}</p>
          <PlanDiffs writes={data.writes} />
        </>
      )}
    </PlanFrame>
  )
}

/** The copies that keep the old keys, and why. */
function KeptCopies({ plan }: { plan: Schemas.S3DestinationsPlan }) {
  const t = useT()
  const names = (reason: Schemas.CopyKept) =>
    plan.keptCopies.filter((c) => c.reason === reason).map((c) => `${c.namespace}/${c.name}`)
  const denied = names("denied")
  const unknown = names("unknownKeys")
  const lines = [
    plan.copiesUnknown ? t("s3d.plan.unsearched") : undefined,
    denied.length > 0 ? t("s3d.plan.keptDenied", t("common.list", denied)) : undefined,
    unknown.length > 0 ? t("s3d.plan.keptUnknown", t("common.list", unknown)) : undefined,
  ].filter((line) => line !== undefined)
  if (lines.length === 0) return null
  return (
    <Alert variant="warn">
      <WarningIcon aria-hidden="true" />
      <AlertDescription>{t("common.sentences", lines)}</AlertDescription>
    </Alert>
  )
}
