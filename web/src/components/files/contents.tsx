import type { UseQueryResult } from "@tanstack/react-query"
import type { ComponentType, ReactNode, SVGProps } from "react"
import FileIcon from "~icons/ph/file"

import type { FileBody } from "@/api/file-pages"
import { useSize } from "@/components/files/uploads"
import { LoadingRows } from "@/components/page"
import { Problem } from "@/components/problem"
import { useT } from "@/i18n"

/** What stands in the middle when there is nothing else to show. */
export function Nothing({
  icon: Shape,
  title,
  children,
  action,
}: {
  icon: ComponentType<SVGProps<SVGSVGElement>>
  title: string
  children?: ReactNode
  action?: ReactNode
}) {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-3 p-6 text-center text-sm text-secondary">
      <Shape aria-hidden="true" className="size-10 text-tertiary" />
      <p>{title}</p>
      {children}
      {action}
    </div>
  )
}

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
    <Nothing
      icon={FileIcon}
      title={data.tooLarge ? t("files.tooLarge", size(data.size)) : t("files.noPreview")}
      action={action}
    />
  )
}
