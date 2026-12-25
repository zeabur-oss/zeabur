// The server's YAML leaves out bookkeeping fields and hides a Secret's values; the status comes
// beside it.
import { useQuery } from "@tanstack/react-query"
import GitBranchIcon from "~icons/ph/git-branch"
import XIcon from "~icons/ph/x"

import { isUnread } from "@/api/client"
import { objectQuery, projectQuery, type ObjectAddress } from "@/api/queries"
import { DescribeYaml, type View } from "@/components/describe-yaml"
import { ObjectOverview } from "@/components/object-overview"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { Unusable } from "@/components/refused"
import { Badge } from "@zeabur-oss/design-system/components/badge"
import { Button } from "@zeabur-oss/design-system/components/button"
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogTitle,
} from "@zeabur-oss/design-system/components/dialog"
import { YamlView } from "@/components/yaml-view"
import { useT } from "@/i18n"
import { kindName } from "@/i18n/kind-name"
import { controlledBy } from "@/model/owners"
import { serviceOfPod, type Service } from "@/model/service"

/** For a pod of a service, the controller that starts a new one after a delete. */
function useReplacedBy(project: string, address: ObjectAddress): string | undefined {
  const isPod = (address.resource === "pods" || address.resource === "Pod") && address.group === ""
  const services = useQuery({ ...projectQuery(project), enabled: isPod }).data?.services
  const controller = isPod && services ? serviceOfPod(services, address.name) : undefined
  return controller ? `${controller.kind} ${controller.name}` : undefined
}

/** The workloads the object controls, from the project document's owner references. */
function useControls(project: string, id: string | undefined): Service[] {
  // Owned Jobs included: they are what an owner such as a K8up `Backup` runs.
  const document = useQuery({ ...projectQuery(project), select: undefined }).data
  if (!document || !id) return []
  return controlledBy(document.services, document.owners ?? [], id)
}

export function ObjectSheet({
  project,
  address,
  view,
  onClose,
}: {
  project: string
  address: ObjectAddress
  /** What is shown at first. */
  view?: View
  onClose: () => void
}) {
  const t = useT()
  const object = useQuery(objectQuery(project, address, { poll: true }))
  const kind = object.data?.origin.kind
  const replacedBy = useReplacedBy(project, address)
  const controls = useControls(project, object.data?.id)
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : onClose())}>
      <DialogContent variant="panel">
        <div className="flex items-center gap-2 border-b px-6 py-3">
          <DialogTitle className="flex min-w-0 flex-1 items-baseline">
            <span className="truncate font-mono" translate="no">
              {address.name}
            </span>
            <span
              className="ml-2 shrink-0 type-meta font-normal text-muted-foreground"
              translate="no"
            >
              {kind && kindName(t, kind) !== kind ? `${kindName(t, kind)}${t("common.sep")}` : ""}
              {kind ?? address.resource}
              {address.group ? ` ${address.group}` : ""}
            </span>
          </DialogTitle>
          {object.data?.provenance.tool ? (
            <Badge variant="outline">
              <GitBranchIcon aria-hidden="true" />
              {t("common.managedBy", object.data.provenance.tool)}
            </Badge>
          ) : null}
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
        {object.isPending ? (
          <div className="px-6 py-5">
            <LoadingRows label={t("common.loading")} rows={8} />
          </div>
        ) : isUnread(object) ? (
          <div className="px-6 py-5">
            <Problem error={object.error} />
          </div>
        ) : (
          <div className="min-h-0 flex-1 overflow-y-auto px-6 py-5">
            <Unusable errors={object.data.errors} />
            <DescribeYaml
              first={view}
              describe={
                <ObjectOverview
                  project={project}
                  address={address}
                  kind={object.data.origin.kind}
                  status={object.data.status}
                  failed={object.data.failedCondition}
                  controls={controls}
                />
              }
              yaml={
                <YamlView
                  project={project}
                  address={address}
                  yaml={object.data.yaml}
                  managedBy={object.data.provenance.tool}
                  can={{ edit: object.data.canEdit, delete: object.data.canDelete }}
                  kind={kind}
                  note={replacedBy ? t("yaml.podReplaced", replacedBy) : undefined}
                  onDeleted={onClose}
                />
              }
              className="flex flex-col gap-4"
            />
          </div>
        )}
      </DialogContent>
    </Dialog>
  )
}
