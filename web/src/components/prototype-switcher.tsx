// PROTOTYPE: the floating bar that flips between ?variant= values. Never shown in production.
import { useNavigate } from "@tanstack/react-router"
import { useEffect } from "react"

export function PrototypeSwitcher({
  variants,
  current,
  children,
}: {
  variants: { key: string; name: string }[]
  current: string
  children?: React.ReactNode
}) {
  const navigate = useNavigate()
  const index = Math.max(
    0,
    variants.findIndex((v) => v.key === current),
  )
  const go = (step: number) => {
    const next = variants[(index + step + variants.length) % variants.length]!
    void navigate({ to: ".", search: (s: object) => ({ ...s, variant: next.key }), replace: true })
  }
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement
      if (el.closest("input, textarea, select, [contenteditable]")) return
      if (e.key === "ArrowLeft") go(-1)
      if (e.key === "ArrowRight") go(1)
    }
    window.addEventListener("keydown", onKey)
    return () => window.removeEventListener("keydown", onKey)
  })
  if (!import.meta.env.DEV) return null
  const v = variants[index]!
  return (
    <div className="fixed bottom-20 left-1/2 z-50 flex -translate-x-1/2 items-center gap-3 rounded-full bg-neutral-900 px-4 py-2 text-sm whitespace-nowrap text-white shadow-lg">
      <button type="button" aria-label="上一個" onClick={() => go(-1)}>
        ←
      </button>
      <span>
        {v.key}（{v.name}）
      </span>
      <button type="button" aria-label="下一個" onClick={() => go(1)}>
        →
      </button>
      {children}
    </div>
  )
}
