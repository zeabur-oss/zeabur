// How a server is doing, on its card, in its row and where a terminal opens on it.
import type { Schemas } from "@/api/client"
import { StatusDot } from "@/components/status"
import { useT, type Translate } from "@/i18n"
import { cn } from "@/lib/utils"
import type { Health } from "@/model/service"

type NodeView = Schemas.NodeView

export const nodeReady = (node: NodeView) => !node.issues.some(({ kind }) => kind === "notReady")

/** The server's state in a few words: what is wrong with it, worst first. */
export function serverState(
  t: Translate,
  node: Pick<NodeView, "issues" | "conditions" | "movablePods">,
): { health: Health; words: string } {
  const [worst] = node.issues
  if (!worst) return { health: "ok", words: t("node.word.ok") }
  const words = node.issues.map((issue) => {
    switch (issue.kind) {
      case "notReady":
        return node.conditions.some((c) => c.type === "Ready" && c.status === "Unknown")
          ? t("status.unknown")
          : t("node.word.notReady")
      case "draining":
        return t("node.drainingLeft", node.movablePods ?? 0)
      case "reservedMemory":
      case "reservedCpu":
        return t(
          "node.word.noRoom",
          t(issue.kind === "reservedCpu" ? "cluster.cpu" : "cluster.memory"),
          issue.share == null ? undefined : Math.round(issue.share * 100),
        )
      default:
        return t(`node.word.${issue.kind}`)
    }
  })
  return { health: worst.health, words: t("node.words", [...new Set(words)]) }
}

export function ServerState({ node, className }: { node: NodeView; className?: string }) {
  const { health, words } = serverState(useT(), node)
  return (
    <span className={cn("flex min-w-0 items-start gap-2 type-meta text-secondary", className)}>
      <span className="flex h-lh items-center">
        <StatusDot health={health} />
      </span>
      <span className="min-w-0">{words}</span>
    </span>
  )
}
