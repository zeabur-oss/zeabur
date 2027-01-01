// Objects written as YAML, created through a plan: the editor with templates, what the server
// refuses pointed at its line, the order of creation beside it, and after a refusal part way, what
// was created with a plan to delete exactly that.
import { useQuery } from "@tanstack/react-query"
import { getRouteApi, Link, useNavigate } from "@tanstack/react-router"
import { lazy, Suspense, useEffect, useMemo, useRef, useState } from "react"
import CaretDownIcon from "~icons/ph/caret-down"
import CaretRightIcon from "~icons/ph/caret-right"
import PlusIcon from "~icons/ph/plus"

import { isUnread, shownData, type Schemas } from "@/api/client"
import { creatableQuery } from "@/api/queries/objects"
import { Hint } from "@/components/bits"
import { usePlanner } from "@/components/plan/planner"
import { StatusDot } from "@/components/status"
import type { LineMark, YamlEditorHandle } from "@/components/yaml-editor"
import { useT } from "@/i18n"
import { cn } from "@/lib/utils"
import { check, creates, documentsOf, lineOf, type Found, type YamlDocument } from "@/model/create"
import { dropHandoff, handedOff } from "@/lib/adding"
import { appended, offered, templateOf } from "@/model/templates"
import { Button, buttonVariants } from "@zeabur-oss/design-system/components/button"
import {
  Menu,
  MenuContent,
  MenuItem,
  MenuLabel,
  MenuSeparator,
  MenuTrigger,
} from "@zeabur-oss/design-system/components/menu"
import { PageColumn } from "@zeabur-oss/design-system/components/page-column"
import { PageHeader } from "@zeabur-oss/design-system/components/page-header"

const YamlEditor = lazy(() =>
  import("@/components/yaml-editor").then((m) => ({ default: m.YamlEditor })),
)

const route = getRouteApi("/projects/$project/create/yaml")

const deployment: Schemas.CreatableKind = {
  group: "apps",
  version: "v1",
  resource: "deployments",
  kind: "Deployment",
  custom: false,
  access: { allowed: false },
}

function whereOf(t: ReturnType<typeof useT>, at: Schemas.ProblemAt, line: number | undefined) {
  if (line === undefined) return ""
  return at.field
    ? t("create.docLineField", at.change + 1, line, at.field)
    : t("create.docLine", at.change + 1, line)
}

function marksOf(
  t: ReturnType<typeof useT>,
  project: string,
  found: Found[],
  refusedLine: number | undefined,
  refusal: string | undefined,
): LineMark[] {
  const marks: LineMark[] = found.map((f) => ({
    line: f.line,
    tone: "warn",
    message: t("create.found.rights", f.kind, project),
  }))
  if (refusedLine !== undefined && refusal)
    marks.push({ line: refusedLine, tone: "fail", message: refusal })
  return marks
}

export function CreatePage() {
  const { project } = route.useParams()
  const t = useT()
  const navigate = useNavigate()
  const creatable = useQuery(creatableQuery(project))
  // Dropped once shown: a reload after that starts from the template.
  useEffect(() => dropHandoff(project), [project])
  const [text, setText] = useState(() => handedOff(project) ?? templateOf(deployment))
  const docs = useMemo(() => documentsOf(text), [text])
  const kinds = shownData(creatable)
  const found = check(docs, kinds)

  const editor = useRef<YamlEditorHandle | undefined>(undefined)
  const jump = (line: number) => editor.current?.jump(line)
  const [reviewed, setReviewed] = useState<string | undefined>(undefined)
  const toObjects = () => void navigate({ to: "/projects/$project/objects", params: { project } })
  const lineAt = (at: Schemas.ProblemAt) => {
    const doc = docs[at.change]
    if (!doc) return undefined
    return at.line ? doc.line + at.line - 1 : lineOf(doc, at.field ?? undefined)
  }
  const planner = usePlanner(project, toObjects, true, {
    where: (at) => whereOf(t, at, lineAt(at)),
  })
  const refusedAt = reviewed === text ? planner.refusal?.at : undefined
  const refusedLine = refusedAt ? lineAt(refusedAt) : undefined
  useEffect(() => {
    if (refusedLine !== undefined) editor.current?.jump(refusedLine)
  }, [refusedLine])

  const marks = marksOf(t, project, found, refusedLine, planner.refusal?.title)

  const review = () => {
    const [only] = docs
    setReviewed(text)
    planner.plan({
      title:
        docs.length === 1 && only
          ? t("create.planOne", only.kind ?? "", only.name ?? "")
          : t("create.planMany", docs.length, project),
      changes: creates(docs),
    })
  }

  return (
    <div className="flex flex-col">
      <header className="shrink-0 pt-6 pb-4 md:pt-8">
        <PageColumn>
          <PageHeader title={t("create.title", project)} />
        </PageColumn>
      </header>
      <PageColumn gap="sm" className="mb-20">
        <DocumentToolbar
          kinds={kinds}
          unread={isUnread(creatable)}
          count={docs.length}
          onAdd={(kind) => {
            const next = appended(text, templateOf(kind))
            editor.current?.replace(next)
            setText(next)
            window.setTimeout(() => jump(next.split("\n").length - 1), 0)
          }}
        />
        <div className="flex gap-4">
          <div className="flex min-w-0 flex-1 flex-col gap-3">
            <div className="flex min-h-96 flex-col">
              <Suspense fallback={null}>
                <YamlEditor
                  initial={text}
                  label={t("create.editor")}
                  onChange={setText}
                  marks={marks}
                  onReady={(handle) => {
                    editor.current = handle
                  }}
                />
              </Suspense>
            </div>
            {docs.length === 0 ? (
              <p className="type-meta text-muted-foreground">{t("create.empty")}</p>
            ) : null}
            {found.length > 0 ? <FoundList project={project} found={found} jump={jump} /> : null}
          </div>
          <Order ordered={docs} found={found} jump={jump} />
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <span className="type-meta text-muted-foreground">
            {found.length > 0 ? t("create.notes", found.length) : null}
          </span>
          <span className="ml-auto flex flex-wrap items-center justify-end gap-2">
            <Link
              to="/projects/$project/objects"
              params={{ project }}
              className={cn(buttonVariants({ variant: "ghost", size: "sm" }))}
            >
              {t("plan.cancel")}
            </Link>
            <Button size="sm" disabled={docs.length === 0} onClick={review}>
              {t("create.review")}
              <CaretRightIcon aria-hidden="true" data-icon="inline-end" />
            </Button>
          </span>
        </div>
      </PageColumn>
      {planner.dialog}
    </div>
  )
}

function Templates({
  creatable,
  onAdd,
}: {
  creatable: Schemas.CreatableList | undefined
  onAdd: (kind: Schemas.CreatableKind) => void
}) {
  const t = useT()
  const groups = offered(creatable)
  const sections = [
    { label: t("create.common"), kinds: groups.common },
    { label: t("create.custom"), kinds: groups.custom },
    { label: t("create.more"), kinds: groups.more },
  ].filter((s) => s.kinds.length > 0)
  return (
    <Menu>
      <MenuTrigger disabled={sections.length === 0} render={<Button variant="outline" size="sm" />}>
        <PlusIcon aria-hidden="true" data-icon="inline-start" />
        {t("create.templateAdd")}
        <CaretDownIcon aria-hidden="true" data-icon="inline-end" />
      </MenuTrigger>
      <MenuContent align="start" className="max-h-96 overflow-y-auto">
        {sections.map((section, i) => (
          <div key={section.label}>
            {i > 0 ? <MenuSeparator /> : null}
            <MenuLabel>{section.label}</MenuLabel>
            {section.kinds.map((kind) => (
              <MenuItem key={`${kind.group}/${kind.kind}`} onClick={() => onAdd(kind)}>
                <span translate="no">{kind.kind}</span>
                {kind.group ? (
                  <span className="ml-auto type-meta text-muted-foreground" translate="no">
                    {kind.group}
                  </span>
                ) : null}
              </MenuItem>
            ))}
          </div>
        ))}
      </MenuContent>
    </Menu>
  )
}

function FoundList({
  project,
  found,
  jump,
}: {
  project: string
  found: Found[]
  jump: (line: number) => void
}) {
  const t = useT()
  return (
    <ul
      className="flex shrink-0 flex-col rounded-xl border bg-card"
      aria-label={t("create.notes", found.length)}
    >
      {found.map((f) => (
        <li
          key={f.line}
          className="flex flex-wrap items-start gap-x-3 gap-y-1 border-b px-4 py-2.5 text-sm last:border-b-0"
        >
          <StatusDot health="warn" className="mt-1.5" />
          <span className="min-w-0 flex-1">{t("create.found.rights", f.kind, project)}</span>
          <Button variant="ghost" size="xs" onClick={() => jump(f.line)}>
            {t("create.docLine", f.document + 1, f.line)}
          </Button>
        </li>
      ))}
    </ul>
  )
}

function Order({
  ordered,
  found,
  jump,
}: {
  ordered: YamlDocument[]
  found: Found[]
  jump: (line: number) => void
}) {
  const t = useT()
  const toneOf = (d: YamlDocument) =>
    found.some((f) => f.document === d.index) ? "warn" : undefined
  return (
    <aside className="hidden w-64 shrink-0 flex-col self-start rounded-xl border bg-card lg:flex">
      <header className="flex h-10 items-center gap-1.5 border-b px-4">
        <h2 className="text-sm font-medium">{t("create.inOrder")}</h2>
        <Hint label={t("create.inOrder")}>{t("create.inOrderHint")}</Hint>
      </header>
      <ol className="flex flex-col py-1">
        {ordered.map((d, i) => {
          const tone = toneOf(d)
          return (
            <li key={d.index}>
              <button
                type="button"
                onClick={() => jump(d.line)}
                className="flex w-full items-center gap-2 px-4 py-1.5 text-left outline-none hover:bg-v2-surface-hover focus-visible:bg-v2-surface-hover"
              >
                <span className="w-4 shrink-0 type-meta text-muted-foreground tabular-nums">
                  {i + 1}
                </span>
                <span className="flex min-w-0 flex-1 flex-col">
                  <span className="type-meta text-muted-foreground" translate="no">
                    {d.kind ?? "?"}
                  </span>
                  <span className="truncate font-mono text-xs" translate="no">
                    {d.name ?? "?"}
                  </span>
                </span>
                {tone ? <StatusDot health={tone} /> : null}
              </button>
            </li>
          )
        })}
      </ol>
    </aside>
  )
}

function DocumentToolbar({
  kinds,
  unread,
  count,
  onAdd,
}: {
  kinds: Schemas.CreatableList | undefined
  unread: boolean
  count: number
  onAdd: (kind: Schemas.CreatableKind) => void
}) {
  const t = useT()
  return (
    <div className="flex flex-wrap items-center gap-2">
      <Templates creatable={kinds} onAdd={onAdd} />
      {unread ? (
        <span className="type-meta text-secondary">{t("create.examplesUnread")}</span>
      ) : null}
      <span className="ml-auto type-meta text-muted-foreground tabular-nums">
        {t("create.documents", count)}
      </span>
    </div>
  )
}
