import { useQuery } from "@tanstack/react-query"
import { lazy, Suspense, useState } from "react"
import PencilSimpleIcon from "~icons/ph/pencil-simple"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { namespaceQuery, type ObjectAddress } from "@/api/queries"
import { gateOf, GateTip, objectPermission, type Gate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Skeleton } from "@zeabur-oss/design-system/components/skeleton"
import { Tooltip } from "@zeabur-oss/design-system/components/tooltip"
import { YamlBlock } from "@/components/yaml"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"

const YamlEditor = lazy(() =>
  import("@/components/yaml-editor").then((m) => ({ default: m.YamlEditor })),
)

type Can = { edit?: Schemas.AccessReview; delete?: Schemas.AccessReview }

/** Kinds Kubernetes makes on its own or that a plan cannot edit as a whole. */
const readOnlyResources = new Set(["pods", "events", "replicasets", "controllerrevisions"])

/** Recreated when deleted; the server refuses one a tool or a controller would make again. */
const undeletableResources = new Set([
  "events",
  "replicasets",
  "controllerrevisions",
  "endpoints",
  "endpointslices",
])

function Intro({ address, note }: { address: ObjectAddress; note?: string }) {
  const t = useT()
  return (
    <p className="min-w-0 basis-full type-meta text-muted-foreground sm:basis-0 sm:flex-1">
      {t("yaml.intro", address.name)}
      {note ? ` ${note}` : ""}
    </p>
  )
}

/** Whether the person may change and delete the object: closed when the project is read-only or
 * the object's own review says no. */
function useObjectGates(project: string, can: Can): { editGate: Gate; deleteGate: Gate } {
  const readOnly = useQuery(namespaceQuery(project)).data?.readOnly
  return {
    editGate: gateOf("changeObject", objectPermission(readOnly, can.edit), "project"),
    deleteGate: gateOf("deleteObject", objectPermission(readOnly, can.delete), "project"),
  }
}

/** Why Edit and Delete cannot be offered at all, whatever the person may do. */
function useBlocks(
  resource: string,
  managedBy: string | null | undefined,
): { blocked?: string; undeletable?: string } {
  const t = useT()
  if (managedBy) {
    const managed = t("common.managedByDetail", managedBy)
    return { blocked: managed, undeletable: managed }
  }
  return {
    blocked: readOnlyResources.has(resource) ? t("yaml.notEditable") : undefined,
    undeletable: undeletableResources.has(resource) ? t("yaml.notDeletable") : undefined,
  }
}

/** A Delete or Edit button: disabled with the reason when blocked, else behind its gate. */
function YamlAction({
  icon: Icon,
  text,
  blocked,
  gate,
  onClick,
}: {
  icon: typeof TrashIcon
  text: string
  blocked?: string
  gate: Gate
  onClick: () => void
}) {
  if (blocked)
    return (
      <Tooltip content={blocked}>
        <span>
          <Button variant="outline" size="xs" disabled>
            <Icon aria-hidden="true" data-icon="inline-start" />
            {text}
          </Button>
        </span>
      </Tooltip>
    )
  return (
    <GateTip gate={gate}>
      <Button variant="outline" size="xs" onClick={onClick}>
        <Icon aria-hidden="true" data-icon="inline-start" />
        {text}
      </Button>
    </GateTip>
  )
}

export function YamlView({
  project,
  address,
  yaml,
  managedBy,
  kind,
  note,
  can,
  onDeleted,
}: {
  project: string
  address: ObjectAddress
  yaml: string
  /** The object's own answers for a change and a delete. */
  can: Can
  managedBy?: string | null
  kind?: string
  /** Follows the intro. */
  note?: string
  /** Offers Delete when given. */
  onDeleted?: () => void
}) {
  const t = useT()
  const [draft, setDraft] = useState<string | null>(null)
  const planner = usePlanner(project, () => setDraft(null))
  const deleter = usePlanner(project, onDeleted)
  const label = t("yaml.label", address.name)
  const { editGate, deleteGate } = useObjectGates(project, can)
  const { blocked, undeletable } = useBlocks(address.resource, managedBy)
  const planDeletion = () =>
    deleter.plan({
      title: t("title.delete", kind ? kindName(t, kind) : address.resource, address.name),
      changes: [
        {
          op: "delete",
          resource: {
            group: address.group,
            version: address.version,
            resource: address.resource,
          },
          name: address.name,
        },
      ],
    })

  if (draft === null)
    return (
      <div className="flex flex-col gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <Intro address={address} note={note} />
          <span className="flex shrink-0 gap-1.5 sm:ml-auto">
            {onDeleted ? (
              <YamlAction
                icon={TrashIcon}
                text={t("yaml.delete")}
                blocked={undeletable}
                gate={deleteGate}
                onClick={planDeletion}
              />
            ) : null}
            <YamlAction
              icon={PencilSimpleIcon}
              text={t("yaml.edit")}
              blocked={blocked}
              gate={editGate}
              onClick={() => setDraft(yaml)}
            />
          </span>
        </div>
        <YamlBlock yaml={yaml} label={label} />
        {deleter.dialog}
      </div>
    )

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        {address.resource === "secrets" ? (
          <p className="type-meta text-muted-foreground">{t("yaml.editSecret")}</p>
        ) : null}
        <span className="ml-auto flex gap-1.5">
          <Button variant="ghost" size="xs" onClick={() => setDraft(null)}>
            {t("edit.cancel")}
          </Button>
          <Button
            size="xs"
            disabled={draft === yaml}
            onClick={() =>
              planner.plan({
                title: t("title.editYaml", address.name),
                changes: [
                  {
                    op: "edit",
                    resource: {
                      group: address.group,
                      version: address.version,
                      resource: address.resource,
                    },
                    name: address.name,
                    yaml: draft,
                  },
                ],
              })
            }
          >
            {t("edit.review")}
          </Button>
        </span>
      </div>
      <Suspense fallback={<Skeleton variant="card" className="h-96 w-full" />}>
        <YamlEditor initial={yaml} label={label} onChange={setDraft} />
      </Suspense>
      {planner.dialog}
    </div>
  )
}
