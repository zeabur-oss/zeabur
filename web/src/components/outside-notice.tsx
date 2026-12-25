import CubeIcon from "~icons/ph/cube"

import { AdoptButton } from "@/components/adopt"
import { EmptyPage } from "@/components/empty-page"
import { useT } from "@/i18n"
import type { OutsideNamespace } from "@/lib/project-name"
import { Alert, AlertDescription, AlertTitle } from "@zeabur-oss/design-system/components/alert"

/** At the top of a namespace that is not a project: what it is, and the way to add it. */
export function OutsideNotice({ namespace }: { namespace: OutsideNamespace }) {
  const t = useT()
  return (
    <Alert>
      <div className="flex flex-wrap items-center gap-x-6 gap-y-3">
        <div className="min-w-60 flex-1">
          <AlertTitle>{t(namespace.system ? "outside.system" : "outside.title")}</AlertTitle>
          <AlertDescription>
            {t(namespace.system ? "outside.systemBody" : "outside.body")}
          </AlertDescription>
        </div>
        {namespace.system ? null : <Add namespace={namespace.name} />}
      </div>
    </Alert>
  )
}

/** In place of the notice and the services when the namespace has none. */
export function OutsideEmpty({ namespace }: { namespace: OutsideNamespace }) {
  const t = useT()
  return (
    <EmptyPage
      icon={CubeIcon}
      title={t("outside.empty")}
      text={t(namespace.system ? "outside.systemBody" : "outside.emptyBody")}
    >
      {namespace.system ? null : <Add namespace={namespace.name} />}
    </EmptyPage>
  )
}

const Add = ({ namespace }: { namespace: string }) => (
  <AdoptButton namespace={namespace} adopted={false} variant="default" />
)
