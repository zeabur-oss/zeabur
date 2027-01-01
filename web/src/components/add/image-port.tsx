import { useQuery } from "@tanstack/react-query"
import { useEffect, useState } from "react"

import type { Schemas } from "@/api/client"
import { imageInspectionQuery } from "@/api/queries/create"
import { useT } from "@/i18n"
import { nextRowId } from "@/lib/row-id"
import { imageProblem } from "@/model/image-service"
import type { PortNote } from "@/model/image-ports"
import { Button } from "@zeabur-oss/design-system/components/button"

const SETTLE_MS = 600

/** The key once it stops changing, with a number of its own. */
function useSettledTurn(key: string): { key: string; turn: number } {
  const [settled, setSettled] = useState(() => ({ key, turn: nextRowId() }))
  useEffect(() => {
    const timer = setTimeout(
      () => setSettled((was) => (was.key === key ? was : { key, turn: nextRowId() })),
      SETTLE_MS,
    )
    return () => clearTimeout(timer)
  }, [key])
  return settled
}

/** The key once it stops changing, so typing does not ask a registry at every key press. */
export const useSettled = (key: string): string => useSettledTurn(key).key

/** The image's configuration, once the image (and its registry login) stops changing. */
export function useImageInspection(project: string, request: Schemas.InspectRequest) {
  const key = JSON.stringify(request)
  const { key: settled, turn } = useSettledTurn(key)
  const body = JSON.parse(settled) as Schemas.InspectRequest
  const askable = imageProblem(request.image) === undefined
  const query = useQuery({
    ...imageInspectionQuery(project, body, turn),
    enabled: askable && settled === key,
  })
  return {
    data: askable && settled === key ? query.data : undefined,
    reading: askable && (settled !== key || query.isPending),
  }
}

/** The port field's hint when the image says something about its port. */
export function PortNoteHint({
  note,
  port,
  onPick,
}: {
  note: PortNote
  port: string
  onPick: (port: string) => void
}) {
  const t = useT()
  if (note.kind === "read") return t("add.portRead", String(note.port))
  if (note.kind === "unreadable")
    return note.reason === "no-platform" && note.detail
      ? t("add.portNoPlatform", note.detail)
      : t(
          `add.portUnreadable.${note.reason === "not-found" || note.reason === "unauthorized" || note.reason === "private-address" ? note.reason : "other"}`,
        )
  return (
    <span className="flex flex-wrap items-center gap-x-1 gap-y-1">
      <span>
        {note.kind === "choose"
          ? t("add.portChoose", note.ports.join(", "), port.trim())
          : t("add.portDeclared", note.ports.join(", "))}
      </span>
      {note.ports
        .filter((p) => String(p) !== port.trim())
        .map((p) => (
          <Button key={p} type="button" variant="ghost" size="xs" onClick={() => onPick(String(p))}>
            {t("add.portUse", String(p))}
          </Button>
        ))}
    </span>
  )
}
