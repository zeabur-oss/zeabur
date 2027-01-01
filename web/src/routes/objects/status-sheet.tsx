// An object's status, its events and the workloads it runs, beside its YAML.
import { useQuery } from "@tanstack/react-query"
import XIcon from "~icons/ph/x"

import type { Schemas } from "@/api/client"
import { projectQuery } from "@/api/queries/projects"
import { type ObjectAddress } from "@/api/queries/objects"
import { ObjectOverview } from "@/components/object-overview"
import { useT } from "@/i18n"
import { controlledBy } from "@/model/owners"
import type { Service } from "@/model/service"
import { label } from "@/routes/objects/words"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"

/** The workloads the object controls, from the project document's owner references. */
function useControls(project: string, id: string): Service[] {
  // Owned Jobs included: they are what an owner such as a K8up `Backup` runs.
  const document = useQuery({ ...projectQuery(project), select: undefined }).data
  return document ? controlledBy(document.services, document.owners ?? [], id) : []
}

export function StatusSheet({
  project,
  address,
  object,
  onClose,
}: {
  project: string
  address: ObjectAddress
  object: Schemas.ObjectDocument
  onClose: () => void
}) {
  const t = useT()
  const controls = useControls(project, object.id)
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent variant="panel">
        <div className="flex items-center gap-2 border-b px-6 py-3">
          <div className="min-w-0 flex-1 truncate">
            <DialogTitle>
              <span className="font-mono" translate="no">
                {label({ kind: object.origin.kind, name: address.name })}
              </span>
            </DialogTitle>
          </div>
          <DialogClose
            render={
              <Button
                variant="ghost"
                size="icon-sm"
                className="-mr-1"
                aria-label={t("common.close")}
              />
            }
          >
            <XIcon aria-hidden="true" />
          </DialogClose>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto px-6 py-5">
          <ObjectOverview
            project={project}
            address={address}
            kind={object.origin.kind}
            status={object.status}
            failed={object.failedCondition}
            controls={controls}
          />
        </div>
      </DialogContent>
    </Dialog>
  )
}
