import { useNavigate } from "@tanstack/react-router"

import { useT } from "@/i18n"
import { objectLink } from "@/lib/place"
import type { Root } from "@/routes/objects/roots"
import { label } from "@/routes/objects/words"
import { Select } from "@zeabur-oss/design-system/components/select"

/** Which replica of a service is shown. */
export function PodSelect({ project, root, pod }: { project: string; root: Root; pod: string }) {
  const t = useT()
  const navigate = useNavigate()
  return (
    <Select
      size="sm"
      translate="no"
      aria-label={t("objects.replica")}
      value={pod}
      onValueChange={(name) => void navigate(objectLink(project, `core/v1/pods/${name}`, root.ref))}
      items={root.pods.map((name) => ({ value: name, label: label({ kind: "Pod", name }) }))}
    />
  )
}
