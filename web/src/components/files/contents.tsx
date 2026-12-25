import type { UseQueryResult } from "@tanstack/react-query"
import type { ReactNode } from "react"
import FileIcon from "~icons/ph/file"

import type { FileBody } from "@/api/file-pages"
import { EmptyPage } from "@/components/empty-page"
import { useSize } from "@/components/files/uploads"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"

/** A file's image, its text as `children` draw it, or why there is neither. */
export function Contents({
  name,
  body: { data, isPending, error },
  action,
  children,
}: {
  name: string
  body: Pick<UseQueryResult<FileBody>, "data" | "isPending" | "error">
  /** Offered when it cannot be shown. */
  action?: ReactNode
  children: (text: string) => ReactNode
}) {
  const t = useT()
  const size = useSize()
  if (isPending)
    return (
      <div className="p-4">
        <LoadingRows label={t("files.loading")} />
      </div>
    )
  if (!data)
    return (
      <div className="p-4">
        <Problem error={error} />
      </div>
    )
  if (data.image)
    return (
      <div className="flex min-h-full items-center justify-center p-4">
        <img src={data.image} alt={name} className="max-w-full rounded-md" />
      </div>
    )
  if (data.text !== undefined) return children(data.text)
  return (
    <EmptyPage
      framed
      icon={FileIcon}
      title={data.tooLarge ? t("files.tooLarge", size(data.size)) : t("files.noPreview")}
    >
      {action}
    </EmptyPage>
  )
}
