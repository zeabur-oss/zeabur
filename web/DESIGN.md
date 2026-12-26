# Zeabur OSS interface design

Rules for the web interface. Components, tokens and fonts come from
[@zeabur-oss/design-system](https://github.com/zeabur-oss/design-system) (its README lists the
tokens; preview them in its Storybook). Build from its components and their variants rather than
look-alikes; `src/styles/app.css` imports it and adds only this interface's layout tokens.

## Tokens and components

- **Tokens**: zGray surfaces and text (`text-main`, `text-secondary`, `text-tertiary`,
  `bg-surface-page`, `border-main`, `*-v2-*`), Zeabur OSS violet for actions and the current
  place, orange-red for danger, and shadcn/ui's theme variables mapped onto them, light and dark.
- **Status**: `ok`, `progress`, `warn`, `fail`, `idle`, each with `-soft` (pill fill) and
  `-strong` (pill text). A pill (Badge, dot and one word) where there is room, a bare dot in dense
  places with its word in a tooltip.
- **Type**: Geist and Geist Mono, self-hosted; the `type-*` roles (`type-title`, `type-heading`,
  `type-body`, `type-meta`, `type-label`, `type-micro`, `type-nano`, `type-figure`); `type-mono`
  for machine values only. Han text falls back to the system's CJK face; `text-autospace` spaces
  it from Latin and digits. Figures are tabular.
- **Motion**: the design system's motion utilities and components (its README, "Motion"); nothing
  of this interface's own. See "Motion and focus".
- **Bars** are `Meter` (a value on a track, a request as a mark), `MeterStack` (parts of a whole)
  or `SegmentedBar` (how full a server is); no bar of its own.
- Vertical tabs are sidebar rows; a long page's parts are a `SectionNav` beside it.
- **Sections** (`components/section.tsx`) are how a page is divided: a `Section` is a title on the
  page, with its count and one action at the right, over one white `Sheet`. A sheet never holds
  another. Its rows are `Facts` (label, value, action) or `Entry` (a state's dot, a title, what to
  do). A long list folds with `FoldedRows`. Where the title belongs in a grey header, with the
  link to the full list at its right, use `Group`.
- **Rows with an outcome** (a backup, a restore, a cause) are `ListRow` in a `Container
  variant="list"`: a dot, a title, one line, its buttons at the end.
- **Facts on an overview** are one line each, label beside value (above it on a phone in English).
  A value that leads somewhere is a `LineButton`, any other a `FactValue`.
- **Needs attention** is the only section that says something is wrong. It comes first, worst
  first, one row for each cause, with what it reaches and one button. Suggestions come last, with
  a quiet button. The rest of the page shows a state, not advice.
- **Explain**: a word a first-time reader may not know has a dotted underline and opens one
  sentence. Use it for the term's first place on a page.
- **Columns**: a service's page in `max-w-content`; Home, Projects and the project's lists in
  `max-w-6xl`; project settings in `max-w-4xl`; the project's map takes the whole pane.
- **Pages** start with `PageHeader`. An overview puts its key figures under it in a `StatGroup`;
  lists are tables in a bordered card with Table `ruled`; where one does not fit a phone, it
  becomes rows with the same facts. A name, a namespace or an object truncates rather than
  wrapping, with the whole of it in `title`.

## Empty states

- **An empty page**, tab or list is an `EmptyPage` (`components/empty-page.tsx`): an icon in a
  small bordered square, what is missing as the title without a full stop, one sentence only when
  it adds something, and the button that fills it. A search or a filter without a result is a
  `NothingFound` with the button that clears it, a page the person may not read a `RefusedPage`.
  In a frame with a toolbar they are `framed`, without a card of their own.
- **An empty section** of a page that shows something else is an `EmptyLine`: one short line, no
  icon.

## Controls

- **Choices** are `Select`, never a native `<select>`.
- **Focus**: every control shows a visible `focus-visible` cue (border, background or underline);
  no glow rings. A link or button takes the design system's outline (`--focus-ring`, from
  `:focus-visible`); its unlayered rule beats a utility, so `outline-none` on a link or button
  hides nothing and stays off. `focus-inset` draws that outline inside a row that fills a clipped
  card. A control that draws its own cue (a field's edge, `focus-within:border-ring`; a list or
  menu's highlighted row) may set `outline-none`. Tab order, Esc and arrow keys work.

## Banned styles

- **Not used** (`bun run lint` fails on them, rules `ui/no-banned-class` and `ui/no-middle-dot`):
  `uppercase` and wide tracking, `bg-gradient-*`, backdrop blur, Phosphor `duotone`, glow rings
  (`focus-visible:ring-*`, `focus-visible:outline-*`), middle-dot strings, bordered pills for
  facts; also no hover lifts, no icon tiles outside an empty page, no `→` after link text (see
  Copy).

## Icons

Icons: Phosphor only (`import XIcon from "~icons/ph/x"`, `src/lib/icon.ts`), regular weight,
`aria-hidden` when decorative, 14px in rows and buttons.

## Lint

`bun run lint` runs [shadcn/lint](https://github.com/shadcn-ui/lint) on app code; it recognises
the design system's components by their import (`componentImports` in `.oxlintrc.json`):

- **Variant over restyle** (`no-restyle`, layout allowed): a page may place and size a component
  (`flex`, `w-24`, `mt-2`, `relative`) but not change its colour, type, spacing or shape. A
  treatment used more than once becomes a variant or size in the design system in shadcn/ui's
  style (cva): Badge's status tones, Table `ruled`, Card `list`, Tabs `page`, ToggleGroup
  `segmented`, PopoverTrigger `ghost`/`plain`, Skeleton `card`. A one-off goes on a wrapper
  element.
- **Tokens, not arbitrary values** (`no-arbitrary-values`, `no-raw-colors`, `no-unknown-classes`):
  the `type-*` roles (plus `type-nano` 10/14 for counts, axes and key hints), the spacing scale
  (`gap-0.75`, not `gap-[3px]`), or a named token (`hairline-ring` from the design system;
  `grid-cols-settings`, `max-h-palette` in `app.css`). Add the token when the scale has nothing:
  to the design system if another app could use it, to `app.css` if it is a layout of this
  interface.
- **Dynamic values are custom properties** (`no-inline-styles`): `style` sets only `--*`
  properties, read by classes (`left-(--x)`, `translate-y-(--slide-y)`, `h-(--bar)`).
- **Design system components only** (`no-restricted-imports`): no `@base-ui/react`, Radix,
  Headless UI or Motion imports in app code; a missing component is added to the design system.
- **Guarded motion** (`zeabur/no-unguarded-motion`, from `@zeabur-oss/design-system/lint`):
  `transition-transform`, `transition-all`, `animate-spin` and the like are written
  `motion-safe:`, or the motion is a design-system utility.
- **Static classes** (`require-static-classes`): a component's `className` is literal strings or
  `cn` of literals; pick a variant rather than indexing a lookup table.

## Depth

Zeabur OSS has depth. A person new to it does most of what they came for (is it running, read its
logs, change a variable, scale it, give it a domain) on a few plain pages; what takes knowing
Kubernetes is one deliberate step further. Decide a feature's layer before its place:

| Layer         | For                        | Global         | Project                                  | Service                                                                                     |
| ------------- | -------------------------- | -------------- | ---------------------------------------- | ------------------------------------------------------------------------------------------- |
| **Everyday**  | everyone                   | Home, Projects | Overview (map or list), Data             | Overview, Logs, Deployments, Usage, Networking, Variables, Files, Settings (Compute, Disks) |
| **Adjusting** | digging in, tuning         |                | Activity, Changes, Settings              | Settings' Health checks, Deployments' compare and roll back                                 |
| **Expert**    | people who know Kubernetes | Cluster        | Kubernetes objects, the kubectl terminal | the terminal, the YAML of its objects                                                       |

- **Subtract before adding.** Use Coolify and Dokploy as benchmarks for a first deployment.
  Someone installing an app should see what happened and be able to act without learning
  Kubernetes or opening a terminal. Show readiness or a diagnosis directly. Offer routine actions
  through the existing controls and review plans, with the same permissions and warnings. Link
  advanced troubleshooting to the relevant section of the docs. Remove details that do not affect
  the decision instead of hiding them behind a disclosure. Commands belong where someone
  explicitly asks for a terminal. Exports for other tools are in the docs, behind one link.

In a form, an adjusting part is a folding section (Collapsible `section`). There is no beginner or
expert switch: explanations attach to problems and first encounters, and nothing folds more than
twice.

- **Fold, never hide.** Every deeper page stays one press away: a folded group remembers being
  opened (`remembered` in `lib/stores.ts`), a group that holds the page shown opens itself, and a
  link straight to a deeper page (`?tab=logs&source=events`, a toast's View) shows it in place.
- **One current row.** The deepest place the page is has the selected fill; the rows it is under
  are ancestors (label in the text colour). Navigation links match their path exactly.

## Information architecture

Find the problem first, then let the person choose to dig into a service or to understand how the
project fits together. Workflow, comparison and relationships each have their own entry.

Everything a person picks (tab, filter, sort, selected service, pod) is in the URL: links are
shareable and Back works.

### Area guides

- [shell.md](design/shell.md) — Sidebar, search, mobile navigation and terminals.
- [projects.md](design/projects.md) — Home, project lists, maps, suggestions and settings.
- [service.md](design/service.md) — Tabs, logs, networking, variables, settings and releases.
- [storage.md](design/storage.md) — Databases, object storage, backups, disks and files.
- [cluster.md](design/cluster.md) — Servers, events, security, components and settings.
- [members.md](design/members.md) — Project access, API tokens and personal settings.
- [create-and-objects.md](design/create-and-objects.md) — Creation forms, object maps and YAML.
- [operations.md](design/operations.md) — Plans, confirmations, risk, outcomes and recovery.

## Copy

Terse. Status is a dot plus one plain word ("● Ready 3/3", "● Keeps crashing"); the pod's own
reason (`CrashLoopBackOff`) and its restarts are in the pill's tooltip and in the details. Above
the fold a Pod is a replica, a probe a check (traffic, restart, startup); the Kubernetes words
stay in a plan's YAML and on the Kubernetes objects pages, never in a section of their own and
never as kind tags beside titles, rows or values. A fact the reader acts on, such as whether a
volume's data stays after it is deleted, is a plain sentence or row (docs/internal/wording.md,
"Section titles and terms"). Counts are short ("8/9 ready", "14 restarts") and shown once: not in
a heading, a pill and the list below it all at the same time. No sentences explaining a chart or
restating a title; an explanation a first-time user needs goes in a tooltip or an (i). A search or
filter box has no placeholder: its magnifying glass (or funnel) and its accessible name say what
it is. A placeholder stays only where it shows the format of a value (`250m`, `/healthz`) or names
one of two fields side by side (Name, Value). A list that can grow long (variables past 15,
domains past 10, a group of services, older releases) gets a filter
(`components/filter-field.tsx`) once it is long, a bounded frame (`max-h-90`, scrolling inside,
its header sticky) where it would push the rest of the tab far down, and a sentence above it that
sums it up; a short list stays as it is. A write's confirmation is the one place for whole
sentences: what will happen, in words a first-time user follows (see
[Operations](design/operations.md)); its toast is a word or two and the thing it names.
Kubernetes terms stay as Kubernetes spells them in every language.

Zeabur OSS is for people who know Kubernetes, so the technical detail stays one step away, never
in the way ([progressive disclosure](https://www.nngroup.com/articles/progressive-disclosure/)):

- **Headings are plain words**: "Public", "Private", "Storage", not "Public · Ingress". The
  Kubernetes kind shows where an operator reads the object: a column (Networking's Via:
  `Ingress/shop`), a tooltip on the name (a claim is a PersistentVolumeClaim, a DNS name a
  Service), the details row under a page title (`Deployment busybox:1.37`), the YAML tab. `Panel`
  and `Section` take no kind.
- **No middle-dot strings** ("A · B · C"). Values that need a label get one ("Cluster k3s
  Namespace shop"); facts in a sentence-like line are joined with the locale's separator
  (`t("common.sep")`: ", " or "，"); otherwise separate elements set apart by space.
- **Pills are for status** (`StatusPill`, Badge's status tones): a state that can change. A kind,
  a licence, a fact ("HTTPS configured" is the lock's tooltip), a category (Recommended) or
  "Declared" is plain text, or nothing when it is the default; "Inferred" is said, "Declared" is
  not.
- **Monospace for what you could paste**: names, images, hosts, keys and values, commands. A kind,
  a label or a column of kinds is in the text face.
- **No subtitle that repeats or explains the heading**, no eyebrow above it, no `→` after link
  text (arrows only for direction in data: domain → service, port → target).

`bun run lint` fails on a `kube=` prop on `Panel` or `Section` (`ui/no-kube-heading`) and on a
middle dot in copy (`ui/no-middle-dot`). Status is a `StatusPill`, anything else plain text.
Translations: English; Traditional Chinese with Taiwan usage (專案, 服務, 設定, 日誌, 變數, 網域, 元件);
Simplified Chinese (项目, 服务, 设置, 日志, 变量, 域名, 组件).

## Data honesty

Only real data. **Not read is not empty**: an empty list says there is none; one that could not be
read says so, with a warning dot, and is never worded as "none" or "no backup". A read that fails
after it once worked keeps what the page shows (`isUnread`), and one line above the page says that
it could not be refreshed (`StaleNotice`). Where the API has nothing (usage without
metrics-server, volume and node disk use when the metrics store has none, certificate validity)
the interface shows what it has (requests and limits, requested size, "HTTPS configured"), and
says in one line why the rest is missing when it knows.

Fill leads with what is used, not what is reserved: a node's memory and disk, and a volume, show
used against allocatable or capacity, amber from 85% and red from 95% (a node's disk from 90%,
where the kubelet starts evicting); what pods reserve is the secondary figure and the bar's tick.
Green means checked: "nothing needs attention" only when every read behind it answered; otherwise
the line says what could not be checked. When the cluster does not answer, one banner on top names
it, when it last answered and the next try, the sections under it stay quiet, and Home shows the
projects as this browser last saw them, greyed. The same outcome on many nodes is one line with
one fix, the names behind a disclosure.

## Content Security Policy

The server sends `script-src 'self'` with Trusted Types and no inline script (`crates/zeabur-ui`,
`CSP`). Styles are `style-src 'self' 'unsafe-inline'`: Sonner inserts its style sheet in a
`<style>` element when the toaster loads and offers no nonce
([sonner#449](https://github.com/emilkowalski/sonner/issues/449)), and CodeMirror inserts its
theme the same way. `style-src` decides whether such elements apply ([MDN,
style-src](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Content-Security-Policy/style-src)),
so both load as their authors ship them, without build-time patches. shadcn/ui's Chart writes a
`<style>` through `dangerouslySetInnerHTML` only for colours given in its config; charts take the
theme's `--chart-*` in their marks instead, so it writes none (Trusted Types would refuse it).
Inline styles can change how the page looks, not run code. Our own markup still keeps styles in
classes: `index.html` has no `<style>` or `style=""` (`scripts/postbuild.ts`), and `style` props
carry only custom properties. Sonner inserts its sheet after `app.css`, so Zeabur OSS's overrides
of it (`app.css`, end) carry one more selector.

## States

- **Loading**: skeletons shaped like the content (`LoadingRows`), announced politely.
- **Error**: `Problem` for every API error (RFC 9457), and a service's diagnoses, in five layers:
  what happened (naming the object), why (the rule, with this occurrence's numbers), "What to do"
  with one action, then the evidence (values and where they were read) and the raw answer ("Raw
  error", with a link to the problem type's page), both folded. Every layer is a keyed sentence in
  the reader's language. A toast says the first three only.
- **Missing permission** is a normal state, not an error (`components/refused.tsx`): a muted line
  where the data would be ("Seeing Secrets needs admin rights."), one action ("View as admin",
  "Retry as admin" where it re-runs a request, or "Use admin rights" where a permission hint said
  no before anything was asked) when admin rights are offered, else "Ask a cluster
  administrator.", and everything else (the refused request, kube-apiserver's answer, a role to
  hand over) behind one closed "Details". A refused kind shows in the section it feeds, never as a
  banner on top; a page has at most one such line for kinds with no section of their own. A whole
  area the person may not see is left out.

## Secrets

Lists and service pages never carry a value. On a service's Variables tab, "Reveal db-credentials"
fetches one Secret on request (`POST …/reveal`, `no-store`); values live in the tab's component
state only and disappear on leaving the tab or the service (the service route remounts its page
for each service). The YAML of one Secret (Kubernetes objects) is the object as the cluster gives
it to the person, `data` in base64; a plan's diff shows `(hidden)` and the
`last-applied-configuration` copy stays hidden. The key editor reads the same YAML: one row per
key, the value masked until its eye is pressed (no second request), a copy button for the decoded
value, and a binary value as its size with a download, never in a text box. It sends only the keys
changed; typing then clearing a masked value is no change. Those keys go as one merge patch that
reads nothing, so `patch` on the Secret is enough and the last write to a key wins. The plan
compares a YAML edit with the Secret as read, as for any other object, so it needs `get`.

## Navigation and state

Each route's loader waits for what sits at the top of its page and starts the other reads, so a page
opens with its data; TanStack Query keeps the cache and a loader never fails on the cluster's answer
(the page shows a forbidden or missing object in place). State that belongs to one project or
service (a revealed Secret, the log toolbar, the canvas viewport) resets when the project or service
changes (`remountDeps`). What a person picks to share or come back to (tab, pod, filters, sort, the
quick look) is in the URL; a search box writes what is typed with `replace` and starts again from
the URL after Back, Forward or a link.

## Motion and focus

Motion follows the design system's README, "Motion": which pattern moves how, its timings, what
never animates, and what is left under `prefers-reduced-motion` (opacity and colour only). Use its
utilities and components, not `transition-*` classes of your own. Here that means:

- Popups, dialogs, sheets, tooltips, toasts and collapsibles move as the design system's
  components do. A disclosure is `CollapsibleTrigger variant="disclosure"`, not a chevron of its
  own.
- An element Base UI does not mount takes `usePresence`, so its exit plays: the quick look
  (`sheet-motion-end`) and the draft bar (`overlay-motion`). The palette keeps its body mounted
  through the close, is anchored to the top so typing never moves it, and its fallback has its
  height.
- `SwapText` for one service's own status word and counts (the service header, the quick look, a
  rollout's progress); never for rows in a list or table.
- A row this tab just created (a variable, a domain, a volume) enters once (`lib/created.ts`);
  rows that load or poll in, logs, charts and the map do not move.
- A move to another page (another service, opening a project) fades the main panel in with the
  router's `page` view transition (`pageViewTransition`, or `usePageTransition` where the browser
  has no typed view transitions); the sidebar stays. A change of search only (a tab, a filter) is
  no page move: a tab panel fades in (`TabsContent`), nothing slides.
- Hovering a link to a service or project preloads it, so the transition shows a loaded page.
- Pages do not shift as they load: a route's loader reads what sits at the top of its page, a
  skeleton has the size of what replaces it, and a part that arrives later goes below the rest or
  holds its place.

Focus shows as the design system's outline or a border, background or underline, never a glow
ring; scrollable regions (the log) still take focus.
