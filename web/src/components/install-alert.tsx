import type { ReactNode } from "react"

import type { Schemas } from "@/api/client"
import { useOpenComponent } from "@/components/component-installs"
import { useT } from "@/i18n"
import { Alert, AlertDescription, AlertTitle } from "@zeabur-oss/design-system/components/alert"
import { Button } from "@zeabur-oss/design-system/components/button"

/** What the cluster lacks for something, with a button that opens each component's install. */
export function InstallAlert({
  variant,
  icon,
  title,
  text,
  components,
}: {
  variant: "info" | "warn"
  icon?: ReactNode
  title?: string
  text: string
  components: Schemas.ComponentRef[]
}) {
  const t = useT()
  const open = useOpenComponent()
  return (
    <Alert variant={variant}>
      {icon}
      {title ? <AlertTitle>{title}</AlertTitle> : null}
      <AlertDescription>
        <p>{text}</p>
        <div className="flex flex-wrap gap-2">
          {components.map((c) => (
            <Button key={c.id} variant="outline" size="xs" onClick={() => open(c.id)}>
              {t("installer.installTitle", c.name)}
            </Button>
          ))}
        </div>
      </AlertDescription>
    </Alert>
  )
}
