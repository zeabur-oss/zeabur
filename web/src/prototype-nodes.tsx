// PROTOTYPE, wipe me: three layouts for the cluster page's node list, fixture data only.
// Open /prototype-nodes.html?variant=A|B|C|D&n=1; ← → switch, T switches light and dark.
import { useEffect, useState } from "react"
import { createRoot } from "react-dom/client"
import { Meter, MeterStack, meterPartTone } from "@zeabur-oss/design-system/components/meter"
import { StatusPill } from "@/components/status"
import { cn } from "@/lib/utils"
import "@/styles/app.css"

type Node = {
  name: string
  roles: string
  version: string
  arch: string
  state: "ok" | "warn"
  stateText: string
  cpu: { used: number; reserved: number; cores: number }
  mem: { used: number; reserved: number; total: number; parts: [number, number, number, number] }
  disk?: { used: number; total: number }
  pods: [number, number]
}

const plainNodes: Node[] = [
  {
    name: "chris-txg-1",
    roles: "worker",
    version: "v1.37.2+k3s1",
    arch: "amd64",
    state: "ok",
    stateText: "就緒",
    cpu: { used: 0.08, reserved: 0.19, cores: 4 },
    mem: { used: 0.5, reserved: 0.38, total: 7.7, parts: [2.4, 0.9, 0.58, 3.8] },
    pods: [21, 110],
  },
  {
    name: "ncse-tpe-2",
    roles: "control-plane, etcd",
    version: "v1.37.2+k3s1",
    arch: "amd64",
    state: "ok",
    stateText: "就緒",
    cpu: { used: 0.09, reserved: 0.31, cores: 4 },
    mem: { used: 0.62, reserved: 0.34, total: 7.7, parts: [2.7, 1.1, 0.96, 5] },
    pods: [11, 110],
  },
  {
    name: "lazco-txg-1",
    roles: "worker",
    version: "v1.37.2+k3s1",
    arch: "amd64",
    state: "ok",
    stateText: "就緒",
    cpu: { used: 0.24, reserved: 0.39, cores: 4 },
    mem: { used: 0.36, reserved: 0.26, total: 13.6, parts: [1.9, 1.6, 1.4, 10.7] },
    pods: [68, 110],
  },
  {
    name: "ncse-tpe-1",
    roles: "control-plane, etcd",
    version: "v1.37.2+k3s1",
    arch: "amd64",
    state: "ok",
    stateText: "就緒",
    cpu: { used: 0.11, reserved: 0.33, cores: 4 },
    mem: { used: 0.71, reserved: 0.41, total: 7.7, parts: [3.1, 1.2, 1.2, 2.2] },
    pods: [14, 110],
  },
  {
    name: "lazco-txg-2",
    roles: "worker",
    version: "v1.37.1+k3s1",
    arch: "arm64",
    state: "warn",
    stateText: "暫停排程",
    cpu: { used: 0.04, reserved: 0.12, cores: 4 },
    mem: { used: 0.18, reserved: 0.09, total: 6.6, parts: [1.0, 0.2, 0, 5.4] },
    pods: [7, 110],
  },
]
const plainTotals: { title: string; value: number; mark?: number; caption: string }[] = [
  { title: "CPU", value: 0.12, mark: 0.28, caption: "已使用 2.4 核心/20 核心，已保留 28%" },
  { title: "記憶體", value: 0.39, mark: 0.27, caption: "已使用 17 GiB/43.3 GiB，已保留 27%" },
  { title: "副本", value: 0.22, caption: "121/550 個副本" },
]
const rk = (
  name: string,
  cpu: [number, number],
  mem: [number, number],
  parts: [number, number, number, number],
  disk: number,
  pods: number,
): Node => ({
  name,
  roles: "control-plane, etcd",
  version: "v1.37.2+rke2r1",
  arch: "amd64",
  state: "ok",
  stateText: "就緒",
  cpu: { used: cpu[0], reserved: cpu[1], cores: 6 },
  mem: { used: mem[0], reserved: mem[1], total: 6.7, parts },
  disk: { used: disk * 137, total: 137 },
  pods: [pods, 110],
})
const diskNodes: Node[] = [
  rk("racknerd-lax-1", [0.29, 0.45], [0.62, 0.43], [0.94, 2.9, 0.33, 3.6], 0.32, 34),
  rk("racknerd-lax-2", [0.23, 0.44], [0.56, 0.46], [0.73, 2.8, 0.27, 4], 0.33, 37),
  rk("racknerd-lax-3", [0.13, 0.59], [0.55, 0.79], [0.66, 2.3, 0.69, 4.1], 0.4, 28),
]
const diskTotals = [
  { title: "CPU", value: 0.22, mark: 0.49, caption: "已使用 3.9 核心/18 核心，已保留 49%" },
  { title: "記憶體", value: 0.58, mark: 0.56, caption: "已使用 11.6 GiB/20.2 GiB，已保留 56%" },
  { title: "磁碟", value: 0.35, caption: "已使用 143.5 GiB/411.2 GiB" },
  { title: "副本", value: 0.3, caption: "99/330 個副本" },
]
const withDisk = new URLSearchParams(location.search).get("data") === "disk"
const count = Number(new URLSearchParams(location.search).get("n")) || undefined
const nodes = (withDisk ? diskNodes : plainNodes).slice(0, count)
const totals = withDisk ? diskTotals : plainTotals
const PARTS = ["系統", "Zeabur 元件", "服務", "可用"]
const pct = (n: number) => `${Math.round(n * 100)}%`
const gib = (n: number) => `${n.toFixed(1)} GiB`
const memTitle = (n: Node) =>
  [...n.mem.parts.map((p, i) => `${PARTS[i]} ${gib(p)}`), `已保留 ${pct(n.mem.reserved)}`].join(
    "，",
  )
const tone = (v: number) =>
  (v >= 0.9 ? "over" : v >= 0.75 ? "warn" : "ok") as "ok" | "warn" | "over"

function Actions() {
  return (
    <div className="flex items-center gap-1 text-muted-foreground">
      <button className="grid size-7 place-items-center rounded-md hover:bg-plane" title="終端機">
        &gt;_
      </button>
      <button className="grid size-7 place-items-center rounded-md hover:bg-plane" title="更多">
        …
      </button>
    </div>
  )
}

function Totals({ bare }: { bare?: boolean }) {
  return (
    <div className={cn("flex flex-wrap gap-x-8 gap-y-5", !bare && "rounded-lg bg-plane p-4")}>
      {totals.map((x) => (
        <div key={x.title} className="flex min-w-0 flex-1 basis-44 flex-col gap-2">
          <div className="flex items-baseline justify-between">
            <span className="type-meta text-muted-foreground">{x.title}</span>
            <span className="type-figure">{pct(x.value)}</span>
          </div>
          <Meter value={x.value} mark={x.mark} />
          <span className="type-meta text-muted-foreground">{x.caption}</span>
        </div>
      ))}
    </div>
  )
}

function Name({ n }: { n: Node }) {
  return (
    <div className="flex min-w-0 flex-col gap-0.5">
      <div className="flex items-center gap-2">
        <span className="truncate font-semibold">{n.name}</span>
        <StatusPill health={n.state} size="sm">
          {n.stateText}
        </StatusPill>
      </div>
      <span className="truncate type-meta text-muted-foreground">
        {n.roles} · <span className="type-mono">{n.version}</span> · {n.arch}
      </span>
    </div>
  )
}

/** A: a table. One line per node, the columns line up, memory is one stacked bar. */
function VariantA() {
  const cols =
    "grid grid-cols-2 items-center gap-x-6 gap-y-2 md:grid-cols-[minmax(14rem,1.4fr)_1fr_1.4fr_1fr_5rem_4rem]"
  return (
    <div className="flex flex-col gap-5">
      <Totals />
      <div className="flex flex-wrap items-center gap-x-3 type-meta text-muted-foreground md:hidden">
        <span>記憶體</span>
        <Legend />
      </div>
      <div role="table" className="flex flex-col">
        <div className={cn(cols, "hidden pb-2 type-meta text-muted-foreground md:grid")}>
          <span>節點</span>
          <span>CPU</span>
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <span>記憶體</span>
            <Legend />
          </div>
          <span>磁碟</span>
          <span>副本</span>
          <span />
        </div>
        {nodes.map((n) => (
          <div key={n.name} className={cn(cols, "border-t border-rule py-2.5")}>
            <div className="col-span-2 flex items-center justify-between md:col-span-1">
              <Name n={n} />
              <div className="md:hidden">
                <Actions />
              </div>
            </div>
            <Cell label="CPU" value={n.cpu.used} mark={n.cpu.reserved} />
            <div className="flex flex-col gap-1" title={memTitle(n)}>
              <div className="flex justify-between type-meta">
                <span>
                  <span className="text-muted-foreground md:hidden">記憶體 </span>
                  {pct(n.mem.used)}
                </span>
                <span className="text-muted-foreground">已保留 {pct(n.mem.reserved)}</span>
              </div>
              <div className="relative">
                <MeterStack parts={n.mem.parts} size="sm" />
                <div
                  className="absolute -inset-y-px w-0.5 bg-foreground"
                  style={{ left: pct(n.mem.reserved) }}
                />
              </div>
            </div>
            {n.disk ? (
              <Cell label="磁碟" value={n.disk.used / n.disk.total} />
            ) : (
              <span className="hidden type-meta text-muted-foreground md:block">—</span>
            )}
            <span className="type-meta tabular-nums">
              <span className="text-muted-foreground md:hidden">副本 </span>
              {n.pods[0]}
              <span className="text-muted-foreground">/{n.pods[1]}</span>
            </span>
            <div className="hidden justify-self-end md:block">
              <Actions />
            </div>
          </div>
        ))}
      </div>
      {withDisk ? null : (
        <p className="type-meta text-muted-foreground">磁碟：沒有指標儲存服務，所以不顯示。</p>
      )}
    </div>
  )
}

function Legend() {
  return (
    <ul className="flex flex-wrap gap-x-2.5 gap-y-1">
      {PARTS.map((part, i) => (
        <li key={part} className="flex items-center gap-1">
          <span className={cn("size-2 rounded-full", meterPartTone(i))} />
          {part}
        </li>
      ))}
    </ul>
  )
}

function Cell({ label, value, mark }: { label: string; value: number; mark?: number }) {
  return (
    <div className="flex flex-col gap-1">
      <div className="flex justify-between type-meta">
        <span>
          <span className="text-muted-foreground md:hidden">{label} </span>
          {pct(value)}
        </span>
        {mark !== undefined ? (
          <span className="text-muted-foreground">已保留 {pct(mark)}</span>
        ) : null}
      </div>
      <Meter size="sm" value={value} mark={mark} tone={tone(value)} />
    </div>
  )
}

/** B: cards. A grid of small cards, each with the same three bars stacked. */
function VariantB() {
  return (
    <div className="flex flex-col gap-5">
      <Totals />
      <ul className="grid grid-cols-[repeat(auto-fill,minmax(20rem,1fr))] gap-3">
        {nodes.map((n) => (
          <li key={n.name} className="flex flex-col gap-3 rounded-lg border border-rule p-4">
            <div className="flex items-start justify-between gap-2">
              <Name n={n} />
              <Actions />
            </div>
            <div className="grid grid-cols-[4.5rem_1fr_3rem] items-center gap-x-3 gap-y-2 type-meta">
              <span className="text-muted-foreground">CPU</span>
              <Meter size="sm" value={n.cpu.used} mark={n.cpu.reserved} tone={tone(n.cpu.used)} />
              <span className="text-right tabular-nums">{pct(n.cpu.used)}</span>
              <span className="text-muted-foreground">記憶體</span>
              <div title={memTitle(n)}>
                <MeterStack parts={n.mem.parts} size="sm" />
              </div>
              <span className="text-right tabular-nums">{pct(n.mem.used)}</span>
              <span className="text-muted-foreground">副本</span>
              <Meter size="sm" value={n.pods[0] / n.pods[1]} />
              <span className="text-right tabular-nums">{n.pods[0]}</span>
            </div>
            <ul className="flex flex-wrap gap-x-3 gap-y-1 type-meta text-muted-foreground">
              {n.mem.parts.map((p, i) => (
                <li key={i} className="flex items-center gap-1.5">
                  <span className={cn("size-2 rounded-full", meterPartTone(i))} />
                  {PARTS[i]} {gib(p)}
                </li>
              ))}
            </ul>
          </li>
        ))}
      </ul>
    </div>
  )
}

/** C: by resource. One block per resource, one bar per node, so the busiest node stands out. */
function VariantC() {
  const blocks = [
    {
      title: "CPU",
      total: totals.find((x) => x.title === "CPU")!,
      row: (n: Node) => ({
        v: n.cpu.used,
        m: n.cpu.reserved,
        text: `${pct(n.cpu.used)} · 已保留 ${pct(n.cpu.reserved)}`,
      }),
    },
    {
      title: "記憶體",
      total: totals.find((x) => x.title === "記憶體")!,
      row: (n: Node) => ({
        v: n.mem.used,
        m: n.mem.reserved,
        text: `${pct(n.mem.used)} · 已保留 ${pct(n.mem.reserved)}`,
      }),
    },
    {
      title: "副本",
      total: totals.find((x) => x.title === "副本")!,
      row: (n: Node) => ({
        v: n.pods[0] / n.pods[1],
        m: undefined,
        text: `${n.pods[0]}/${n.pods[1]}`,
      }),
    },
  ]
  return (
    <div className="flex flex-col gap-6">
      <div className="grid gap-6 lg:grid-cols-3">
        {blocks.map((b) => (
          <section key={b.title} className="flex flex-col gap-3 rounded-lg bg-plane p-4">
            <div className="flex items-baseline justify-between">
              <h3 className="type-meta text-muted-foreground">{b.title}</h3>
              <span className="type-figure">{pct(b.total.value)}</span>
            </div>
            <span className="type-meta text-muted-foreground">{b.total.caption}</span>
            <ul className="flex flex-col gap-2 pt-1">
              {[...nodes]
                .sort((x, y) => b.row(y).v - b.row(x).v)
                .map((n) => {
                  const r = b.row(n)
                  return (
                    <li
                      key={n.name}
                      className="grid grid-cols-[7.5rem_1fr_7.5rem] items-center gap-3 type-meta"
                    >
                      <span className="truncate">{n.name}</span>
                      <Meter size="sm" value={r.v} mark={r.m} tone={tone(r.v)} />
                      <span className="text-right text-muted-foreground tabular-nums">
                        {r.text}
                      </span>
                    </li>
                  )
                })}
            </ul>
          </section>
        ))}
      </div>
      <ul className="flex flex-col">
        {nodes.map((n) => (
          <li
            key={n.name}
            className="grid grid-cols-[1fr_auto] items-center gap-4 border-t border-rule py-2.5 md:grid-cols-[minmax(14rem,1fr)_2fr_auto]"
          >
            <Name n={n} />
            <span className="hidden type-meta text-muted-foreground md:block" title={memTitle(n)}>
              記憶體：{n.mem.parts.map((p, i) => `${PARTS[i]} ${gib(p)}`).join("、")}
            </span>
            <Actions />
          </li>
        ))}
      </ul>
    </div>
  )
}


/** D: cards that fill the row. One node takes the full width and lays its bars side by side;
 * several nodes wrap into narrow cards. No legend line: the memory bar explains itself on hover. */
function VariantD() {
  const rows = (n: Node) => [
    { label: "CPU", v: n.cpu.used, m: n.cpu.reserved, bar: undefined },
    { label: "記憶體", v: n.mem.used, m: n.mem.reserved, bar: n.mem.parts },
    ...(n.disk ? [{ label: "磁碟", v: n.disk.used / n.disk.total, m: undefined, bar: undefined }] : []),
    { label: "副本", v: n.pods[0] / n.pods[1], m: undefined, bar: undefined, text: `${n.pods[0]}/${n.pods[1]}` },
  ]
  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-col gap-3 rounded-lg bg-plane p-4">
        <Totals bare />
        <p className="flex items-center gap-2 type-meta">
          <span className="size-2 rounded-full bg-warn" />1 個副本在等可用的節點
        </p>
      </div>
      <ul className="grid grid-cols-[repeat(auto-fit,minmax(20rem,1fr))] gap-3">
        {nodes.map((n) => (
          <li key={n.name} className="@container flex flex-col gap-3 rounded-lg border border-rule p-4">
            <div className="flex items-start justify-between gap-2">
              <Name n={n} />
              <Actions />
            </div>
            <div className="grid gap-x-8 gap-y-2.5 @2xl:grid-cols-4">
              {rows(n).map((r) => (
                <div key={r.label} className="flex flex-col gap-1">
                  <div className="flex justify-between type-meta">
                    <span className="text-muted-foreground">{r.label}</span>
                    <span className="tabular-nums">{"text" in r ? r.text : pct(r.v)}</span>
                  </div>
                  {r.bar ? (
                    <div className="relative" title={memTitle(n)}>
                      <MeterStack parts={r.bar} size="sm" />
                      <span
                        className="absolute -inset-y-px w-0.5 bg-foreground"
                        style={{ left: pct(r.m!) }}
                      />
                    </div>
                  ) : (
                    <Meter size="sm" value={r.v} mark={r.m} tone={tone(r.v)} />
                  )}
                </div>
              ))}
            </div>
          </li>
        ))}
      </ul>
    </div>
  )
}

const variants = { A: ["表格", VariantA], B: ["卡片", VariantB], C: ["依資源", VariantC], D: ["卡片，填滿", VariantD] } as const
type Key = keyof typeof variants
const keys = Object.keys(variants) as Key[]

function App() {
  const read = () => (new URLSearchParams(location.search).get("variant") as Key) || "A"
  const [v, setV] = useState<Key>(read)
  const go = (d: number) => {
    const next = keys[(keys.indexOf(v) + d + keys.length) % keys.length]!
    const url = new URL(location.href)
    url.searchParams.set("variant", next)
    history.replaceState(null, "", url)
    setV(next)
  }
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement).closest("input,textarea,[contenteditable]")) return
      if (e.key === "ArrowLeft") go(-1)
      if (e.key === "ArrowRight") go(1)
      if (e.key === "t") document.documentElement.classList.toggle("dark")
    }
    addEventListener("keydown", on)
    return () => removeEventListener("keydown", on)
  })
  const [label, View] = variants[v]
  return (
    <main className="mx-auto flex max-w-[110rem] flex-col gap-3 px-8 py-8 text-foreground">
      <div className="flex items-center gap-2.5">
        <h2 className="type-heading">節點</h2>
        <span className="type-meta text-muted-foreground">{nodes.length}</span>
      </div>
      <View />
      <div className="fixed bottom-4 left-1/2 flex -translate-x-1/2 items-center gap-3 rounded-full bg-black px-4 py-2 text-sm text-white shadow-lg">
        <button onClick={() => go(-1)}>←</button>
        <span>
          {v}（{label}）
        </span>
        <button onClick={() => go(1)}>→</button>
      </div>
    </main>
  )
}

if (new URLSearchParams(location.search).get("theme") !== "light")
  document.documentElement.classList.add("dark")
document.body.classList.add("bg-background")
createRoot(document.getElementById("root")!).render(<App />)
