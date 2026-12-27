// Which servers a service may use, held with its other edits.
import { useState } from "react"

import type { Schemas } from "@/api/client"
import type { PlacedResource } from "@/api/service-servers"
import { useHold } from "@/components/plan/draft"
import { serversChange, ServersRow } from "@/components/server-choice"
import { useReadOnly } from "@/components/setting-rows"
import { useT } from "@/i18n"
import { isPlacedKind, placedKinds, type Choice } from "@/model/service-servers"
import type { Service } from "@/model/service"

export function ServiceServersRow({ project, service }: { project: string; service: Service }) {
  const { kind, name } = service
  if (!isPlacedKind(kind)) return null
  return <Held project={project} workload={{ kind, name }} resource={placedKinds[kind]} />
}

function Held({
  project,
  workload,
  resource,
}: {
  project: string
  workload: Schemas.WorkloadRef
  resource: PlacedResource
}) {
  const t = useT()
  const readOnly = useReadOnly()
  const [held, setHeld] = useState<{ change: Schemas.Change; choice: Choice }>()
  useHold(
    "servers",
    held && !readOnly
      ? {
          changes: [held.change],
          part: "compute",
          said: [{ name: t("runsOn.title") }],
          scope: { ops: ["servers"], workload },
          applied: () => setHeld((now) => (now === held ? undefined : now)),
        }
      : undefined,
  )
  return (
    <ServersRow
      placed={{ project, resource, name: workload.name }}
      chosen={held?.choice}
      onChoose={(servers, choice) =>
        setHeld(choice && { change: serversChange(servers, workload.name, choice), choice })
      }
    />
  )
}
