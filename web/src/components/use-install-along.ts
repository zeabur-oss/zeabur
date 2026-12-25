import { planComponent } from "@/api/zeabur"
import { useOpenComponent } from "@/components/component-installs"
import { installOf, installs, startInstall } from "@/lib/installs"
import { needsDecision } from "@/model/component-plan"

/** Installs a component that a setting needs, while the person goes on. Its drawer opens when the
 * install asks for something or cannot start. */
export function useInstallAlong(id: string, name: string) {
  const open = useOpenComponent()
  return () => {
    if (installOf(installs.get(), id)?.running) return
    const request = { action: "install" as const, values: {}, takeOver: [] }
    void planComponent(id, request).then(
      (plan) =>
        needsDecision(plan, undefined)
          ? open(id)
          : startInstall({ id, name, ...request }, plan.catalogVersion),
      () => open(id),
    )
  }
}
