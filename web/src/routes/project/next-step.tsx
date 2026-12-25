import { useQuery } from "@tanstack/react-query"
import StackIcon from "~icons/ph/stack"

import { objectStorageQuery } from "@/api/queries"
import { CreateServiceButton, useAddChoices } from "@/components/add/menu"
import { EmptyPage } from "@/components/empty-page"
import { useT } from "@/i18n"
import { ObjectStorageSection } from "@/routes/project/side"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"

/** A project without services: the way to its first one, for a person who may add one. */
export function NextStep({ project }: { project: string }) {
  const t = useT()
  const viewer = useAddChoices(project)?.none === true
  const stores = useQuery(objectStorageQuery(project)).data?.items.length ?? 0
  return (
    <PageColumn gap="md" className="mb-12">
      <EmptyPage
        icon={StackIcon}
        title={t("project.noServices")}
        text={viewer ? t("add.viewer.ask") : t("project.noServicesBody")}
      >
        {viewer ? null : <CreateServiceButton project={project} />}
      </EmptyPage>
      {stores ? <ObjectStorageSection project={project} /> : null}
    </PageColumn>
  )
}
