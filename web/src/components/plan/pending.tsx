// What a review shows while its code loads (plan-dialog.tsx is a chunk of its own), so Save
// answers at once, and the code's preload for when the page is idle.
import { createPortal } from "react-dom"
import { Card, CardBody } from "@zeabur-oss/design-system/components/card"
import { Spinner } from "@zeabur-oss/design-system/components/spinner"
import { useEffect } from "react"

import { Frame } from "@/components/members/frame"
import { LoadingRows } from "@/components/page"
import { useT } from "@/i18n"
import { Button } from "@zeabur-oss/design-system/components/button"

/** The same frame as PlanDialog, with its action disabled, so nothing moves under the pointer. */
export function PlanDialogPending({ title, onClose }: { title: string; onClose: () => void }) {
  const t = useT()
  return (
    <Frame
      title={title}
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("plan.cancel")}
          </Button>
          <Button disabled>{t("plan.apply")}</Button>
        </>
      }
    >
      <LoadingRows label={t("plan.planning")} rows={1} />
    </Frame>
  )
}

export function RestartPending({ point }: { point?: { x: number; y: number } }) {
  const t = useT()
  return createPortal(
    <div
      role="status"
      className="fixed z-popup -translate-x-1/2 -translate-y-1/2 left-(--x) top-(--y)"
      style={{
        "--x":
          Math.max(100, Math.min(window.innerWidth - 100, point?.x ?? window.innerWidth / 2)) +
          "px",
        "--y":
          Math.max(24, Math.min(window.innerHeight - 24, point?.y ?? window.innerHeight / 2)) +
          "px",
      }}
    >
      <Card>
        <CardBody>
          <span className="flex items-center gap-2 type-meta">
            <Spinner />
            {t("plan.planning")}
          </span>
        </CardBody>
      </Card>
    </div>,
    document.body,
  )
}

export function PlanStepPending() {
  const t = useT()
  return <LoadingRows label={t("plan.planning")} rows={3} />
}

/** Fetches the review's code once the browser has nothing else to do. */
export function usePreloadPlan() {
  useEffect(() => {
    const load = () => void import("@/components/plan/plan-dialog")
    if ("requestIdleCallback" in window) {
      const id = window.requestIdleCallback(load)
      return () => window.cancelIdleCallback(id)
    }
    const id = setTimeout(load, 1000)
    return () => clearTimeout(id)
  }, [])
}
