import { useQuery } from "@tanstack/react-query"
import StackIcon from "~icons/ph/stack"

import { reading } from "@/api/client"
import { objectStorageQuery } from "@/api/queries"
import { CreateServiceButton, useAddChoices } from "@/components/add/menu"
import { EmptyPage } from "@/components/empty-page"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"
import { ObjectStorageSection } from "@/routes/project/side"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

/** A project without services: the way to its first one, for a person who may add one. */
export function NextStep({ project }: { project: string }) {
  const t = useT()
  const viewer = useAddChoices(project)?.none === true
  const stores = reading(useQuery(objectStorageQuery(project)))
  return (
    <PageColumn className="mb-12">
      <div className="flex flex-col gap-4">
        <EmptyPage
          icon={StackIcon}
          title={t("project.noServices")}
          text={viewer ? t("add.viewer.ask") : t("project.noServicesBody")}
        >
          {viewer ? null : <CreateServiceButton project={project} />}
        </EmptyPage>
        {stores.state === "failed" ? <Problem error={stores.error} /> : null}
        {stores.state === "known" && stores.data.items.length > 0 ? (
          <ObjectStorageSection project={project} />
        ) : null}
      </div>
    </PageColumn>
  )
}
