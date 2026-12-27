import UploadSimpleIcon from "~icons/ph/upload-simple"

import { ApiError, localProblem, type Problem as ProblemBody } from "@/api/client"
import { REQUEST_HEADERS } from "@/auth/session"
import { Problem } from "@/components/problem"
import { useI18n, useT } from "@/i18n"
import { formatSize } from "@/lib/format"
import { cn } from "@/lib/utils"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Card } from "@zeabur-oss/design-system/components/card"

export function useSize() {
  const { locale } = useI18n()
  return (bytes: number) => formatSize(bytes, locale)
}

export interface Upload {
  name: string
  size: number
  /** The bytes sent. */
  done: number
  /** Absent until it is over. */
  state?: "done" | "failed"
  problem?: ProblemBody
}

export function UploadProgress({
  uploads,
  onDismiss,
}: {
  uploads: Upload[]
  onDismiss: () => void
}) {
  const t = useT()
  const size = useSize()
  const finished = uploads.every((u) => u.state === "done" || u.state === "failed")
  return (
    <Card variant="list" aria-live="polite">
      <div className="flex min-h-11 items-center gap-2 px-4">
        <UploadSimpleIcon aria-hidden="true" className="size-4 text-muted-foreground" />
        <h2 className="min-w-0 flex-1 truncate text-sm font-medium">
          {finished ? t("files.uploadsOver") : t("files.uploading", uploads.length)}
        </h2>
        {finished ? (
          <Button variant="ghost" size="xs" onClick={onDismiss}>
            {t("common.close")}
          </Button>
        ) : null}
      </div>
      <ul className="flex flex-col divide-y">
        {uploads.map((upload) => {
          const share =
            upload.size === 0 ? Number(upload.state === "done") : upload.done / upload.size
          return (
            <li key={upload.name} className="flex flex-col gap-1.5 px-4 py-2.5">
              <div className="flex items-center gap-3 text-sm">
                <span className="min-w-0 flex-1 truncate font-mono" translate="no">
                  {upload.name}
                </span>
                <span className="type-meta text-muted-foreground tabular-nums">
                  {upload.state === "done"
                    ? t("files.uploaded")
                    : upload.state === "failed"
                      ? t(
                          upload.problem?.summary?.key === "files.uploadUnknown"
                            ? "files.unknown"
                            : "files.failed",
                        )
                      : upload.done === 0
                        ? t("files.waiting")
                        : t("files.of", size(upload.done), size(upload.size))}
                </span>
              </div>
              {upload.problem ? (
                <Problem problem={upload.problem} />
              ) : (
                <div
                  className="h-1 overflow-hidden rounded-full bg-muted"
                  role="progressbar"
                  aria-label={upload.name}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={Math.round(share * 100)}
                >
                  <div
                    className={cn(
                      "h-full w-(--share) rounded-full",
                      upload.state === "done" ? "bg-ok" : "bg-progress",
                    )}
                    style={{ "--share": `${share * 100}%` }}
                  />
                </div>
              )}
            </li>
          )
        })}
      </ul>
    </Card>
  )
}

/** PUTs `body` as raw bytes with progress, and resolves to the answer's text; the browser sets
 * `Content-Length`. */
export function putBytes(url: string, body: Blob, onProgress?: (done: number) => void) {
  return new Promise<string>((resolve, reject) => {
    const request = new XMLHttpRequest()
    request.open("PUT", url)
    for (const [name, value] of Object.entries(REQUEST_HEADERS))
      request.setRequestHeader(name, value)
    request.upload.onprogress = (event) => onProgress?.(event.loaded)
    request.onload = () => {
      if (request.status >= 200 && request.status < 300) return resolve(request.responseText)
      let problem: ProblemBody
      try {
        problem = JSON.parse(request.responseText) as ProblemBody
      } catch {
        problem = localProblem(request.status, `The server answered ${request.status}.`)
      }
      reject(new ApiError(request.status, problem))
    }
    request.onerror = () => reject(new ApiError(0, localProblem(0, "The upload was cut off.")))
    request.send(body)
  })
}
