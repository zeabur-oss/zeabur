import { AdoptButton } from "@/components/adopt"
import { useT } from "@/i18n"
import type { OutsideNamespace } from "@/lib/project-name"
import { Alert, AlertDescription, AlertTitle } from "@zeabur-oss/design-system/components/alert"
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@zeabur-oss/design-system/components/empty"
import { Illustration } from "@zeabur-oss/design-system/components/illustration"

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
    <Empty variant="outline">
      <EmptyHeader>
        <EmptyMedia>
          <Illustration kind="empty" seed="services" />
        </EmptyMedia>
        <EmptyTitle>{t("outside.empty")}</EmptyTitle>
        <EmptyDescription>
          {t(namespace.system ? "outside.systemBody" : "outside.emptyBody")}
        </EmptyDescription>
      </EmptyHeader>
      {namespace.system ? null : (
        <EmptyContent>
          <Add namespace={namespace.name} />
        </EmptyContent>
      )}
    </Empty>
  )
}

const Add = ({ namespace }: { namespace: string }) => (
  <AdoptButton namespace={namespace} adopted={false} variant="default" />
)
