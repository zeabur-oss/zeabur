// What a person can do with one object besides editing it, and why it cannot be edited.
import { kindName } from "@/i18n/kind-name"
import { useQuery } from "@tanstack/react-query"
import { useNavigate } from "@tanstack/react-router"
import { useState } from "react"
import { toast } from "sonner"
import CopyIcon from "~icons/ph/copy"
import DotsThreeIcon from "~icons/ph/dots-three"
import PulseIcon from "~icons/ph/pulse"
import TrashIcon from "~icons/ph/trash"

import type { Schemas } from "@/api/client"
import { namespaceQuery } from "@/api/queries/projects"
import { type ObjectAddress } from "@/api/queries/objects"
import { gateOf, objectPermission, type Gate } from "@/components/gate"
import { usePlanner } from "@/components/plan/planner"
import { useT } from "@/i18n"
import { copyText } from "@/lib/copy"
import { deletionShown, sameRef, type Ref } from "@/lib/objects"
import { objectsLink } from "@/lib/place"
import { StatusSheet } from "@/routes/objects/status-sheet"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Menu,
  MenuContent,
  MenuItem,
  MenuSeparator,
  MenuTrigger,
} from "@zeabur-oss/design-system/components/menu"

/** Kinds Kubernetes makes on its own or that a plan cannot edit as a whole. */
export const readOnlyResources = new Set([
  "pods",
  "events",
  "replicasets",
  "controllerrevisions",
  "endpoints",
  "endpointslices",
])

/** Made again when deleted; the server refuses one a tool or a controller would make again. */
const undeletableResources = new Set([
  "events",
  "replicasets",
  "controllerrevisions",
  "endpoints",
  "endpointslices",
])

/** Whether the person may change or delete the object: closed when the project is read-only or
 * the object's own review says no. */
export function useObjectGates(
  project: string,
  object: Schemas.ObjectDocument | undefined,
): { edit: Gate; delete: Gate } {
  const readOnly = useQuery(namespaceQuery(project)).data?.readOnly
  return {
    edit: gateOf("changeObject", objectPermission(readOnly, object?.canEdit), "project"),
    delete: gateOf("deleteObject", objectPermission(readOnly, object?.canDelete), "project"),
  }
}

export function ObjectMenu({
  project,
  address,
  object,
  root,
  deleteGate,
  onDeleted,
}: {
  project: string
  address: ObjectAddress
  object: Schemas.ObjectDocument
  root?: Ref
  deleteGate: Gate
  onDeleted: () => void
}) {
  const t = useT()
  const navigate = useNavigate()
  const [status, setStatus] = useState(false)
  const deleter = usePlanner(
    project,
    () => {
      onDeleted()
      void navigate(
        root &&
          !sameRef(root, { group: address.group, kind: object.origin.kind, name: address.name })
          ? objectsLink(project, root)
          : { to: "/projects/$project/objects", params: { project }, search: {} },
      )
    },
    true,
  )
  const { resource, name } = address
  const deletable =
    deleteGate.open && !object.provenance.tool && !undeletableResources.has(resource)
  const planDeletion = () =>
    deleter.plan({
      title: t("title.delete", kindName(t, object.origin.kind), name),
      changes: [deletionShown(address, object)],
    })
  return (
    <>
      <Menu>
        <MenuTrigger
          render={<Button variant="outline" size="icon-sm" aria-label={t("service.more")} />}
        >
          <DotsThreeIcon aria-hidden="true" />
        </MenuTrigger>
        <MenuContent align="end" className="w-56">
          <MenuItem onClick={() => setStatus(true)}>
            <PulseIcon aria-hidden="true" />
            {t("objects.showStatus")}
          </MenuItem>
          <MenuItem
            onClick={() => void copyText(object.yaml, () => toast.success(t("common.copied")))}
          >
            <CopyIcon aria-hidden="true" />
            {t("objects.copyYaml")}
          </MenuItem>
          {deletable ? (
            <>
              <MenuSeparator />
              <MenuItem onClick={planDeletion}>
                <TrashIcon aria-hidden="true" />
                {t("yaml.delete")}
              </MenuItem>
            </>
          ) : null}
        </MenuContent>
      </Menu>
      {deleter.dialog}
      {status ? (
        <StatusSheet
          project={project}
          address={address}
          object={object}
          onClose={() => setStatus(false)}
        />
      ) : null}
    </>
  )
}
