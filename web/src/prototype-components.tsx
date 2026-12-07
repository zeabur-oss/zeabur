// PROTOTYPE, wipe me: three layouts for the cluster's components page, fixture data only.
// Open /prototype-components.html?variant=A|B|C; ← → switch, T switches light and dark.
import { useEffect, useState } from "react"
import { createRoot } from "react-dom/client"
import ArrowSquareOutIcon from "~icons/ph/arrow-square-out"
import ArrowUpIcon from "~icons/ph/arrow-up"
import CertificateIcon from "~icons/ph/certificate"
import ChartLineIcon from "~icons/ph/chart-line"
import DatabaseIcon from "~icons/ph/database"
import DownloadSimpleIcon from "~icons/ph/download-simple"
import MagnifyingGlassIcon from "~icons/ph/magnifying-glass"
import PackageIcon from "~icons/ph/package"
import ShieldCheckIcon from "~icons/ph/shield-check"
import SignpostIcon from "~icons/ph/signpost"
import TextAlignLeftIcon from "~icons/ph/text-align-left"
import ClockCounterClockwiseIcon from "~icons/ph/clock-counter-clockwise"
import { Button } from "@zeabur-oss/design-system/components/button"
import { Segmented } from "@/components/bits"
import { StatusPill } from "@/components/status"
import { cn } from "@/lib/utils"
import "@/styles/app.css"

type State =
  | { kind: "none" }
  | { kind: "current"; version: string }
  | { kind: "behind"; version: string; to: string; major?: boolean }
  | { kind: "changed"; version: string }
  | { kind: "k3s"; version: string }
  | { kind: "down"; version: string }

type Item = {
  name: string
  cap: string
  cat: string
  icon: typeof PackageIcon
  text: string
  mem: string
  license: string
  osi?: false
  recommended?: boolean
  state: State
}

const items: Item[] = [
  { name: "cert-manager", cap: "憑證", cat: "流量", icon: CertificateIcon, text: "為你的網域簽發 TLS 憑證，並自動續期。", mem: "閒置時約用 53 MiB 記憶體。", license: "Apache-2.0", state: { kind: "behind", version: "v1.19.1", to: "v1.21.3" } },
  { name: "Traefik Proxy", cap: "Ingress", cat: "流量", icon: SignpostIcon, text: "把網域的流量導向你的服務。", mem: "閒置時約用 24 MiB 記憶體。", license: "MIT", state: { kind: "k3s", version: "41.6.101" } },
  { name: "VictoriaLogs", cap: "日誌儲存", cat: "可觀測性", icon: TextAlignLeftIcon, text: "保存並搜尋日誌。", mem: "有負載時約用 79 MiB 記憶體。", license: "Apache-2.0", recommended: true, state: { kind: "current", version: "v1.36.1" } },
  { name: "VictoriaMetrics (k8s stack)", cap: "指標", cat: "可觀測性", icon: ChartLineIcon, text: "保存指標歷史，並把警示送到各專案的通知管道。", mem: "有負載時約用 342 MiB 記憶體。", license: "Apache-2.0", recommended: true, state: { kind: "changed", version: "0.62.1" } },
  { name: "Kubernetes Metrics Server", cap: "指標", cat: "可觀測性", icon: ChartLineIcon, text: "顯示每個 Pod 目前用了多少 CPU 與記憶體。", mem: "閒置時約用 17 MiB 記憶體。", license: "Apache-2.0", state: { kind: "k3s", version: "v0.8.0" } },
  { name: "CrowdSec", cap: "入侵防護", cat: "安全", icon: ShieldCheckIcon, text: "在暴力破解和掃描碰到服務之前就擋下來。", mem: "閒置時約用 82 MiB 記憶體。", license: "MIT", state: { kind: "none" } },
  { name: "Trivy Operator", cap: "弱點掃描", cat: "安全", icon: MagnifyingGlassIcon, text: "掃描叢集中的映像檔與設定，找出已知弱點。", mem: "閒置時約用 123 MiB 記憶體。", license: "Apache-2.0", state: { kind: "none" } },
  { name: "CloudNativePG", cap: "資料庫", cat: "資料", icon: DatabaseIcon, text: "執行 PostgreSQL 資料庫，支援故障切換和備份到 S3。", mem: "閒置時約用 31 MiB 記憶體。", license: "Apache-2.0", recommended: true, state: { kind: "behind", version: "1.25.4", to: "1.27.1", major: false } },
  { name: "Dragonfly Operator", cap: "資料庫", cat: "資料", icon: DatabaseIcon, text: "執行與 Redis 相容的 Dragonfly，支援副本和快照。", mem: "閒置時約用 20 MiB 記憶體。", license: "Apache-2.0 AND BUSL-1.1", osi: false, state: { kind: "down", version: "v1.1.11" } },
  { name: "Percona Operator for MongoDB", cap: "資料庫", cat: "資料", icon: DatabaseIcon, text: "執行 MongoDB 資料庫並備份到 S3。", mem: "閒置時約用 18 MiB 記憶體。", license: "Apache-2.0 AND SSPL-1.0", osi: false, state: { kind: "none" } },
  { name: "MariaDB Operator", cap: "資料庫", cat: "資料", icon: DatabaseIcon, text: "執行與 MySQL 相容的 MariaDB 資料庫，並備份到 S3。", mem: "閒置時約用 38 MiB 記憶體。", license: "MIT", state: { kind: "behind", version: "0.38.1", to: "25.10.2", major: true } },
  { name: "Zeabur Builder", cap: "映像檔建置", cat: "維運", icon: PackageIcon, text: "從 Git 儲存庫建置映像檔並存放在叢集裡。", mem: "建置時約用 550 MiB 記憶體，閒置時約 50 MiB。", license: "Apache-2.0", recommended: true, state: { kind: "current", version: "0.3.2" } },
  { name: "K8up", cap: "磁碟區備份", cat: "維運", icon: ClockCounterClockwiseIcon, text: "備份各專案的磁碟區，存到相容 S3 的儲存空間。", mem: "閒置時約用 10 MiB 記憶體。", license: "Apache-2.0", state: { kind: "none" } },
]

const installed = (i: Item) => i.state.kind !== "none"
const needs = (i: Item) => ["behind", "changed", "down"].includes(i.state.kind)
const rank = (i: Item) => (i.state.kind === "down" ? 0 : needs(i) ? 1 : 2)
const cats = [...new Set(items.map((i) => i.cat))]

function Badge({ s }: { s: State }) {
  if (s.kind === "none") return null
  if (s.kind === "down") return <StatusPill health="fail" size="sm">異常</StatusPill>
  if (s.kind === "behind")
    return (
      <span className="flex gap-1">
        {s.major ? <StatusPill health="warn" size="sm">大版本</StatusPill> : null}
        <StatusPill health="warn" size="sm">可更新</StatusPill>
      </span>
    )
  if (s.kind === "changed") return <StatusPill health="warn" size="sm">有變更</StatusPill>
  if (s.kind === "k3s") return <span className="type-meta text-muted-foreground">由 k3s 管理</span>
  return <StatusPill health="ok" size="sm">已安裝</StatusPill>
}

function Action({ s, size = "sm" }: { s: State; size?: "sm" | "xs" }) {
  switch (s.kind) {
    case "none":
      return (
        <Button size={size} variant="outline">
          <DownloadSimpleIcon data-icon="inline-start" />
          安裝
        </Button>
      )
    case "behind":
      return (
        <Button size={size} variant="outline">
          <ArrowUpIcon data-icon="inline-start" />
          更新到 {s.to}
        </Button>
      )
    case "changed":
      return (
        <Button size={size} variant="outline">
          套用變更
        </Button>
      )
    case "down":
      return (
        <Button size={size} variant="outline">
          查看
        </Button>
      )
    case "current":
      return (
        <Button size={size} variant="ghost">
          管理
        </Button>
      )
    case "k3s":
      return null
  }
}

function Version({ s }: { s: State }) {
  if (s.kind === "none") return null
  return (
    <p className="type-meta">
      <span className="type-mono">{s.version}</span>
      {s.kind === "behind" ? (
        <>
          <span className="text-muted-foreground"> → </span>
          <span className="type-mono text-warn-strong">{s.to}</span>
        </>
      ) : null}
      {s.kind === "changed" ? (
        <span className="text-muted-foreground">　Zeabur 改了這個元件的預設設定</span>
      ) : null}
      {s.kind === "down" ? <span className="text-fail-strong">　2 個 Pod 沒有就緒</span> : null}
    </p>
  )
}

function Card({ i, version = true }: { i: Item; version?: boolean }) {
  const Icon = i.icon
  return (
    <li className="flex">
      <article className="flex w-full flex-col gap-3 rounded-xl border border-v2-border bg-card p-4">
        <div className="flex items-start gap-3">
          <Icon className="mt-0.5 size-5 shrink-0 text-muted-foreground" />
          <div className="flex min-w-0 flex-1 flex-col">
            <h3 className="truncate font-semibold">{i.name}</h3>
            <span className="text-xs text-muted-foreground">{i.cap}</span>
          </div>
          <Badge s={i.state} />
        </div>
        {version ? <Version s={i.state} /> : null}
        <p className="line-clamp-3 type-body text-muted-foreground">{i.text}</p>
        <p className="type-meta text-muted-foreground">{i.mem}</p>
        <div className="mt-auto flex min-h-8 flex-wrap items-center gap-x-2 gap-y-1 pt-1">
          <span className="type-meta text-muted-foreground">{i.license}</span>
          {i.osi === false ? <StatusPill health="idle" size="sm">非 OSI 授權</StatusPill> : null}
          <a className="inline-flex shrink-0 items-center gap-1 text-xs text-muted-foreground">
            首頁
            <ArrowSquareOutIcon className="size-3" />
          </a>
          <span className="ml-auto">
            <Action s={i.state} />
          </span>
        </div>
      </article>
    </li>
  )
}

function Grid({ list, version = true }: { list: Item[]; version?: boolean }) {
  return (
    <>
      {cats.map((c) => {
        const inCat = list.filter((i) => i.cat === c).sort((a, b) => rank(a) - rank(b))
        if (inCat.length === 0) return null
        return (
          <section key={c} className="mt-2 flex flex-col gap-3">
            <h3 className="type-meta font-medium text-muted-foreground">{c}</h3>
            <ul className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-3">
              {inCat.map((i) => (
                <Card key={i.name} i={i} version={version} />
              ))}
            </ul>
          </section>
        )
      })}
    </>
  )
}

function Search() {
  return (
    <label className="ml-auto flex h-8 w-full items-center gap-2 rounded-lg border bg-background px-2.5 sm:w-64">
      <MagnifyingGlassIcon className="size-4 text-muted-foreground" />
      <span className="text-sm text-muted-foreground">搜尋元件</span>
    </label>
  )
}

type F = "all" | "installed" | "updates" | "recommended"
const filters: [F, string, (i: Item) => boolean][] = [
  ["all", "全部", () => true],
  ["installed", "已安裝", installed],
  ["updates", "需處理", needs],
  ["recommended", "推薦", (i) => Boolean(i.recommended)],
]

function Filters({ f, setF, only }: { f: F; setF: (f: F) => void; only?: F[] }) {
  return (
    <Segmented
      label="篩選"
      value={f}
      onChange={setF}
      options={filters
        .filter(([v]) => !only || only.includes(v))
        .map(([value, label, keep]) => ({
          value,
          label: (
            <>
              {label}
              <span className="font-normal text-muted-foreground tabular-nums">
                {items.filter(keep).length}
              </span>
            </>
          ),
        }))}
    />
  )
}

const summary = () => {
  const count = (k: State["kind"]) => items.filter((i) => i.state.kind === k).length
  return [
    count("behind") && `${count("behind")} 個可更新`,
    count("changed") && `${count("changed")} 個有變更`,
    count("down") && `${count("down")} 個異常`,
  ]
    .filter(Boolean)
    .join("、")
}

/** A: one catalogue. A line on top counts what needs you; a filter shows just those. */
function VariantA() {
  const [f, setF] = useState<F>("all")
  const keep = filters.find(([v]) => v === f)![2]
  const n = items.filter(needs).length
  return (
    <div className="flex flex-col gap-4">
      {n > 0 && f !== "updates" ? (
        <div className="flex items-center gap-3 rounded-lg bg-plane px-4 py-3">
          <span className="size-2 rounded-full bg-warn" />
          <span className="type-body">{summary()}</span>
          <Button size="sm" variant="outline" className="ml-auto" onClick={() => setF("updates")}>
            查看
          </Button>
        </div>
      ) : null}
      <div className="flex flex-wrap items-center gap-2">
        <Filters f={f} setF={setF} />
        <Search />
      </div>
      <Grid list={items.filter(keep)} />
    </div>
  )
}

/** B: what needs you is a short list on top, with its button; the catalogue below is for
 * installing and has no installed list. */
function VariantB() {
  const [f, setF] = useState<F>("all")
  const keep = filters.find(([v]) => v === f)![2]
  const todo = items.filter(needs).sort((a, b) => rank(a) - rank(b))
  return (
    <div className="flex flex-col gap-6">
      {todo.length > 0 ? (
        <section className="flex flex-col gap-2">
          <h2 className="type-heading">
            需要處理 <span className="type-meta text-muted-foreground">{todo.length}</span>
          </h2>
          <ul className="flex flex-col">
            {todo.map((i) => {
              const Icon = i.icon
              return (
                <li
                  key={i.name}
                  className="flex flex-wrap items-center gap-x-4 gap-y-1 border-t border-rule py-2.5 first:border-t-0"
                >
                  <Icon className="size-5 shrink-0 text-muted-foreground" />
                  <span className="flex min-w-40 flex-1 flex-col">
                    <span className="font-medium">{i.name}</span>
                    <span className="type-meta text-muted-foreground">{i.cap}</span>
                  </span>
                  <span className="min-w-56">
                    <Version s={i.state} />
                  </span>
                  <Badge s={i.state} />
                  <span className="flex w-40 justify-end">
                    <Action s={i.state} />
                  </span>
                </li>
              )
            })}
          </ul>
        </section>
      ) : null}
      <section className="flex flex-col gap-4">
        <h2 className="type-heading">目錄</h2>
        <div className="flex flex-wrap items-center gap-2">
          <Filters f={f} setF={setF} only={["all", "installed", "recommended"]} />
          <Search />
        </div>
        <Grid list={items.filter(keep)} />
      </section>
    </div>
  )
}

/** C: keep today's installed list, give each row its version and button; the catalogue
 * loses its installed filter and only installs. */
function VariantC() {
  const [f, setF] = useState<F>("all")
  const keep = filters.find(([v]) => v === f)![2]
  const mine = items.filter(installed).sort((a, b) => rank(a) - rank(b))
  return (
    <div className="flex flex-col gap-6">
      <section className="flex flex-col gap-2">
        <h2 className="type-heading">
          已安裝 <span className="type-meta text-muted-foreground">{mine.length}</span>
        </h2>
        <ul className="flex flex-col">
          {mine.map((i) => (
            <li
              key={i.name}
              className="flex flex-wrap items-center gap-x-4 gap-y-1 border-t border-rule py-2.5 first:border-t-0"
            >
              <span className="flex min-w-40 flex-1 flex-col">
                <span className="font-medium">{i.name}</span>
                <span className="type-meta text-muted-foreground">{i.cap}</span>
              </span>
              <span className="w-56">
                <Version s={{ ...i.state, kind: i.state.kind === "behind" ? "behind" : "current" } as State} />
              </span>
              <span className="flex w-28 justify-end">
                <Badge s={i.state} />
              </span>
              <span className="flex w-36 justify-end">
                <Action s={i.state} size="xs" />
              </span>
            </li>
          ))}
        </ul>
      </section>
      <section className="flex flex-col gap-4">
        <h2 className="type-heading">目錄</h2>
        <div className="flex flex-wrap items-center gap-2">
          <Filters f={f} setF={setF} only={["all", "recommended"]} />
          <Search />
        </div>
        <Grid list={items.filter(keep).filter((i) => !installed(i))} version={false} />
      </section>
    </div>
  )
}

const variants = {
  A: ["一份目錄，上方提示", VariantA],
  B: ["需要處理置頂", VariantB],
  C: ["保留已安裝列表", VariantC],
} as const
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
      if (e.key === "ArrowLeft") go(-1)
      if (e.key === "ArrowRight") go(1)
      if (e.key === "t") document.documentElement.classList.toggle("dark")
    }
    addEventListener("keydown", on)
    return () => removeEventListener("keydown", on)
  })
  const [label, View] = variants[v]
  return (
    <main className="mx-auto flex max-w-[90rem] flex-col gap-4 px-4 py-8 text-foreground sm:px-8">
      <p className="type-meta text-muted-foreground">Zeabur Catalog 0.7.3，42 天前讀取</p>
      <View key={v} />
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

if (new URLSearchParams(location.search).get("theme") === "dark")
  document.documentElement.classList.add("dark")
document.body.classList.add("bg-background")
createRoot(document.getElementById("root")!).render(<App />)
