// The drawer of one disk of the project: a service's is the one its settings open; the rest show
// what is known.
import { Link, useNavigate } from "@tanstack/react-router"
import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { useDiskDeletion } from "@/components/disks/deletion"
import { DiskFacts } from "@/components/disks/facts"
import { usePlanner } from "@/components/plan/planner"
import { FormDrawer } from "@/components/plan/plan-drawer"
import { useT } from "@/i18n"
import { databaseLink, serviceLink } from "@/lib/place"
import { smallerClaims } from "@/model/disk"
import { mountOf, withoutPod, type ListedDisk } from "@/model/project-disks"
import type { Service } from "@/model/service"
import type { ProjectStorage } from "@/model/storage"
import { changesOf, rowOf, rowState, type VolumeRow } from "@/model/volume-edit"
import { claimMounts, type MissingReason } from "@/model/volume-use"
import { DiskView, Kept } from "@/components/disks/drawer"
import { Advanced } from "@/components/disks/fields"
import { ChangeDisk, diskProblem, rightsOver } from "@/components/disks/change"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"

interface OpenedProps {
  project: string
  services: readonly Service[]
  storage: ProjectStorage | undefined
  missing?: MissingReason
  mayChange: boolean
  /** Stays mounted when closed: the dialog that deletes a disk opens in the drawer's place. */
  open: boolean
  onClose: () => void
}

export function OpenedDisk({ shown, ...props }: OpenedProps & { shown: ListedDisk }) {
  if (shown.kind === "service") {
    const mounted = mountOf(shown, props.services)
    return mounted ? <ServiceDisk {...props} {...mounted} shown={shown} /> : null
  }
  if (shown.kind === "other" && shown.removable && props.mayChange)
    return <RemovableDisk {...props} shown={shown} />
  return props.open ? <FactsDrawer {...props} shown={shown} /> : null
}

function RemovableDisk(props: FactsProps) {
  const t = useT()
  const deletion = useDiskDeletion(
    props.project,
    { name: props.shown.key, uid: props.shown.disk.uid },
    { type: "root" },
  )
  const remove = () => {
    props.onClose()
    deletion.start()
  }
  return (
    <>
      {props.open ? (
        <FactsDrawer {...props}>
          <Button variant="outline" size="sm" onClick={remove}>
            {t("disk.delete")}
          </Button>
        </FactsDrawer>
      ) : null}
      {deletion.dialog}
    </>
  )
}

function ServiceDisk({
  project,
  storage,
  missing,
  mayChange,
  open,
  onClose,
  shown,
  service,
  container,
  mount,
}: OpenedProps & {
  shown: ListedDisk & { kind: "service" }
  service: Service
  container: string
  mount: Schemas.Mount
}) {
  const t = useT()
  const navigate = useNavigate()
  const planner = usePlanner(project, undefined, true)
  const multi = service.containers.filter((c) => !c.init).length > 1
  const row = rowOf(container, mount, multi)
  const siblings = claimMounts(service).map((at) => rowOf(at.container, at.mount, multi))
  const { editable, addable } = rightsOver(service)
  const facts = {
    project,
    service,
    disk: shown.disk,
    row,
    missing,
    onBackups: () =>
      void navigate({
        ...serviceLink(project, service, { tab: "storage" }),
        hash: "storage-backups",
      }),
  }
  const save = (changed: VolumeRow) => {
    if (rowState(changed) === "same") return
    const workload = { kind: service.kind, name: service.name }
    planner.plan({
      title: t("data.change", service.name),
      service: workload,
      changes: changesOf([changed], workload, (_, size) =>
        smallerClaims(storage, shown.disk.claims, size),
      ),
    })
  }
  return (
    <>
      {mayChange && editable ? (
        <ChangeDisk
          {...facts}
          mount={mount}
          storage={storage}
          problemOf={(typed) => diskProblem(service, siblings, typed)}
          editable
          // One that other services use stays theirs.
          removable={addable && shown.users.length === 1}
          onSave={save}
          saveLabel={t("draft.review")}
          open={open}
          onClose={onClose}
        />
      ) : open ? (
        <DiskView {...facts} onClose={onClose} />
      ) : null}
      {planner.dialog}
    </>
  )
}

type FactsProps = OpenedProps & { shown: Exclude<ListedDisk, { kind: "service" }> }

/** `children` are the actions besides closing it. */
function FactsDrawer({
  project,
  missing,
  onClose,
  shown,
  children,
}: FactsProps & { children?: ReactNode }) {
  const t = useT()
  const database = shown.kind === "database" ? shown.database : undefined
  return (
    <FormDrawer
      title={database?.name ?? shown.key}
      onClose={onClose}
      footer={
        <div className="flex justify-end gap-2">
          <Button variant="ghost" size="sm" onClick={onClose}>
            {t("common.close")}
          </Button>
          {database ? (
            <Link
              {...databaseLink(project, database)}
              className={buttonVariants({ variant: "outline", size: "sm" })}
            >
              {t("data.openDatabase")}
            </Link>
          ) : null}
          {children}
        </div>
      }
    >
      <div className="flex flex-col gap-4">
        <DiskFacts
          disk={shown.disk}
          missing={missing}
          usedBy={database?.name ?? (withoutPod(shown) ? t("disk.withoutPod") : "—")}
        />
        {database ? <p className="type-body text-secondary">{t("data.databaseSize")}</p> : null}
        <Advanced>
          <Kept disk={shown.disk} />
        </Advanced>
      </div>
    </FormDrawer>
  )
}
