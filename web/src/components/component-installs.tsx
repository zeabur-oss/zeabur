// The catalog component installs of this tab: the drawer of one component, the floating progress
// of the others, and a question before the tab closes while one runs.
import { useNavigate, useSearch } from "@tanstack/react-router"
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

import { InstallIndicator } from "@/components/install-indicator"
import { installs, isRunning } from "@/model/installs"

const ComponentDrawer = lazy(() =>
  import("@/components/component-drawer").then((m) => ({ default: m.ComponentDrawer })),
)

const OpenComponent = createContext<((id: string) => void) | null>(null)

/** Opens the drawer of a catalog component, on the page the person is on. */
export function useOpenComponent() {
  const open = useContext(OpenComponent)
  if (!open) throw new Error("useOpenComponent is used outside ComponentInstalls")
  return open
}

/** A plain button that opens a component's drawer. */
export function OpenComponentButton({
  id,
  ...props
}: { id: string } & Omit<ComponentProps<"button">, "type" | "onClick">) {
  const open = useOpenComponent()
  return <button type="button" onClick={() => open(id)} {...props} />
}

/** Mounted once in the shell. Closing or reloading the tab asks first while an install runs,
 * since the install stops with the tab. */
export function ComponentInstalls({ children }: { children: ReactNode }) {
  const [local, setOpened] = useState<string>()
  const search = useSearch({ from: "/cluster/components", shouldThrow: false })
  const navigate = useNavigate()
  const opened = search?.component ?? local
  const open = (id?: string) => {
    setOpened(id)
    if (search?.component)
      void navigate({ to: "/cluster/components", search: { q: search.q }, replace: true })
  }
  const running = installs.useValue().some(isRunning)
  useEffect(() => {
    if (!running) return
    const ask = (event: BeforeUnloadEvent) => event.preventDefault()
    window.addEventListener("beforeunload", ask)
    return () => window.removeEventListener("beforeunload", ask)
  }, [running])
  return (
    <OpenComponent value={setOpened}>
      {children}
      <InstallIndicator opened={opened} onOpen={open} />
      {opened ? (
        <Suspense fallback={null}>
          <ComponentDrawer key={opened} id={opened} onClose={() => open(undefined)} />
        </Suspense>
      ) : null}
    </OpenComponent>
  )
}
