// The catalog component installs: the dialog of one component, the floating progress of the
// others, and a question before the tab closes while a removal it drives runs.
import { useQuery } from "@tanstack/react-query"
import {
  createContext,
  lazy,
  Suspense,
  useContext,
  useEffect,
  useState,
  type ComponentProps,
  type ReactNode,
} from "react"

import type { Schemas } from "@/api/client"
import { capabilitiesQuery, componentJobsQuery } from "@/api/queries"
import { usePages } from "@/components/gate"
import { InstallIndicator } from "@/components/install-indicator"
import { closedJobs, installs, openedAt } from "@/lib/installs"
import { buttonOf } from "@/model/component-button"
import { shownJobs } from "@/model/component-jobs"

const ComponentPlan = lazy(() =>
  import("@/components/component-plan").then((m) => ({ default: m.ComponentPlan })),
)
const PlanUnreadable = lazy(() =>
  import("@/components/component-plan").then((m) => ({ default: m.PlanUnreadable })),
)

const OpenComponent = createContext<((id: string) => void) | null>(null)

/** Opens the install or manage dialog of a catalog component, on the page the person is on. */
export function useOpenComponent() {
  const open = useContext(OpenComponent)
  if (!open) throw new Error("useOpenComponent is used outside ComponentInstalls")
  return open
}

/** A plain button that opens a component's dialog. */
export function OpenComponentButton({
  id,
  ...props
}: { id: string } & Omit<ComponentProps<"button">, "type" | "onClick">) {
  const open = useOpenComponent()
  return <button type="button" onClick={() => open(id)} {...props} />
}

/** The component Jobs that run, and those that ended while this tab was open and that the person
 * has not closed. Read only by those who may open the Components page. */
export function useComponentJobs(): Schemas.ComponentJob[] {
  const allowed = usePages(["components"]).open
  const jobs = useQuery({ ...componentJobsQuery, enabled: allowed })
  const closed = closedJobs.useValue()
  return shownJobs(jobs.data?.items ?? [], openedAt, closed)
}

/** Mounted once in the shell. Closing or reloading the tab asks first while a removal runs,
 * since a removal stops with the tab; an install's Job goes on. */
export function ComponentInstalls({ children }: { children: ReactNode }) {
  const [opened, setOpened] = useState<string>()
  const jobs = useComponentJobs()
  const running = installs.useValue().some((i) => i.running)
  useEffect(() => {
    if (!running) return
    const ask = (event: BeforeUnloadEvent) => event.preventDefault()
    window.addEventListener("beforeunload", ask)
    return () => window.removeEventListener("beforeunload", ask)
  }, [running])
  return (
    <OpenComponent value={setOpened}>
      {children}
      <InstallIndicator jobs={jobs} opened={opened} onOpen={setOpened} />
      {opened ? <OpenedPlan key={opened} id={opened} onClose={() => setOpened(undefined)} /> : null}
    </OpenComponent>
  )
}

/** The dialog of the opened component, or why the cluster's components could not be read. */
export function OpenedPlan({ id, onClose }: { id: string; onClose: () => void }) {
  const capabilities = useQuery(capabilitiesQuery)
  const list = capabilities.data?.items
  if (!list)
    return capabilities.isError ? (
      <Suspense fallback={null}>
        <PlanUnreadable id={id} error={capabilities.error} onClose={onClose} />
      </Suspense>
    ) : null
  const component = list.flatMap((c) => c.components).find((x) => x.id === id)
  const installation = list.flatMap((c) => c.installations).find((i) => i.component === id)
  return (
    <Suspense fallback={null}>
      <ComponentPlan
        id={id}
        name={component?.displayName ?? id}
        installed={buttonOf(installation) === "manage"}
        onClose={onClose}
      />
    </Suspense>
  )
}
