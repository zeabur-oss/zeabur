# Zeabur OSS interface design

Rules for the web interface. Components, tokens and fonts come from
[@zeabur-oss/design-system](https://github.com/zeabur-oss/design-system) (its README lists the tokens;
preview them in its Storybook). Build from its components and their variants rather than
look-alikes; `src/styles/app.css` imports it and adds only this interface's layout tokens.

- **Tokens**: zGray surfaces and text (`text-main`, `text-secondary`, `text-tertiary`,
  `bg-surface-page`, `border-main`, `*-v2-*`), Zeabur OSS violet for actions and the current place,
  orange-red for danger, and shadcn/ui's theme variables mapped onto them, light and dark.
- **Status**: `ok`, `progress`, `warn`, `fail`, `idle`, each with `-soft` (pill fill) and
  `-strong` (pill text). A pill (Badge, dot and one word) where there is room, a bare dot in
  dense places with its word in a tooltip.
- **Type**: Geist and Geist Mono, self-hosted; the `type-*` roles (`type-title`, `type-heading`,
  `type-body`, `type-meta`, `type-label`, `type-micro`, `type-nano`, `type-figure`); `type-mono`
  for machine values only. Han text falls back to the system's CJK face; `text-autospace` spaces
  it from Latin and digits. Figures are tabular.
- **Motion**: the design system's motion utilities and components (its README, "Motion");
  nothing of this interface's own. See "Motion and focus".
- **Replicas** are said in words first, "2/3" (ready out of desired).
- **Bars** are `Meter` (a value on a track, a request as a mark) or `MeterStack` (parts of a
  whole); no bar of its own.
- **Tabs** are the segmented `Tabs`, the only tab style; a service's tabs fill its column,
  each with its icon (none on a phone, where the tabs also tighten so short labels fit; a row
  that still overflows scrolls with its far edge faded), no counts. Vertical tabs are sidebar rows; a long page's parts are a
  `SectionNav` beside it.
- **Sections** (`components/section.tsx`) are how a page is divided: a `Section` is a title on
  the page, with its count and one action at the right, over one white `Sheet`. A sheet never
  holds another. Its rows are `Facts` (label, value, action) or `Entry` (a state's dot, a title,
  what to do). A long list folds with `FoldedRows`. Where the title belongs in a grey header, with
  the link to the full list at its right, use `Group`.
- **Rows with an outcome** (a backup, a restore, a cause) are `ListRow` in a
  `Container variant="list"`: a dot, a title, one line, its buttons at the end.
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
  becomes rows with the same facts. A name, a namespace or an object
  truncates rather than wrapping, with the whole of it in `title`.
- **An empty page**, tab or list is an `EmptyPage` (`components/empty-page.tsx`): an icon in a small
  bordered square, what is missing as the title without a full stop, one sentence only when it adds
  something, and the button that fills it. A search or a filter without a result is a `NothingFound`
  with the button that clears it, a page the person may not read a `RefusedPage`. In a frame with a
  toolbar they are `framed`, without a card of their own.
- **An empty section** of a page that shows something else is an `EmptyLine`: one short line, no icon.
- **Choices** are `Select`, never a native `<select>`.
- **Focus**: every control shows a visible `focus-visible` cue (border, background or underline); no
  glow rings. A link or button takes the design system's outline (`--focus-ring`, from `:focus-visible`);
  its unlayered rule beats a utility, so `outline-none` on a link or button hides nothing and stays
  off. `focus-inset` draws that outline inside a row that fills a clipped card. A control that draws its own cue (a field's edge, `focus-within:border-ring`; a list or menu's
  highlighted row) may set `outline-none`. Tab order, Esc and arrow keys work.
- **Not used** (`bun run lint` fails on them, rules `ui/no-banned-class` and `ui/no-middle-dot`): `uppercase` and wide tracking,
  `bg-gradient-*`, backdrop blur, Phosphor `duotone`,
  glow rings (`focus-visible:ring-*`, `focus-visible:outline-*`), middle-dot strings, bordered
  pills for facts; also no hover lifts, no icon tiles outside an empty page, no `→` after link text (see Copy).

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
  (`gap-0.75`, not `gap-[3px]`), or a named token (`hairline-ring` from the design system; `grid-cols-settings`,
  `max-h-palette` in `app.css`). Add the token when the scale has nothing: to the design system if
  another app could use it, to `app.css` if it is a layout of this interface.
- **Dynamic values are custom properties** (`no-inline-styles`): `style` sets only `--*`
  properties, read by classes (`left-(--x)`, `translate-y-(--slide-y)`, `h-(--bar)`).
- **Design system components only** (`no-restricted-imports`): no `@base-ui/react`, Radix,
  Headless UI or Motion imports in app code; a missing component is added to the design system.
- **Guarded motion** (`zeabur/no-unguarded-motion`, from `@zeabur-oss/design-system/lint`):
  `transition-transform`, `transition-all`, `animate-spin` and the like are written `motion-safe:`,
  or the motion is a design-system utility.
- **Static classes** (`require-static-classes`): a component's `className` is literal strings or
  `cn` of literals; pick a variant rather than indexing a lookup table.

## Depth

Zeabur OSS has depth. A person new to it does most of what they came for (is it running, read its
logs, change a variable, scale it, give it a domain) on a few plain pages; what takes knowing
Kubernetes is one deliberate step further. Decide a feature's layer before its place:

| Layer         | For                        | Global         | Project                       | Service                                                                                     |
| ------------- | -------------------------- | -------------- | ----------------------------- | ------------------------------------------------------------------------------------------- |
| **Everyday**  | everyone                   | Home, Projects | Overview (map or list), Data  | Overview, Logs, Deployments, Usage, Networking, Variables, Files, Settings (Compute, Disks) |
| **Adjusting** | digging in, tuning         |                | Activity, Changes, Settings   | Settings' Health checks, Deployments' compare and roll back                                 |
| **Expert**    | people who know Kubernetes | Cluster        | Objects, the kubectl terminal | the terminal, Settings' YAML                                                                |

- **Subtract before adding.** Use Coolify and Dokploy as benchmarks for a first deployment.
  Someone installing an app should see what happened and be able to act without learning
  Kubernetes or opening a terminal. Show readiness or a diagnosis directly. Offer routine
  actions through the existing controls and review plans, with the same permissions and
  warnings. Link advanced troubleshooting to the relevant section of the docs. Remove
  details that do not affect the decision instead of hiding them behind a disclosure.
  Commands belong where someone explicitly asks for a terminal. Exports for other tools are in
  the docs, behind one link.
- **Everyday comes first and alone.** The sidebar leads with Home and Projects; Cluster,
  Members and Settings are in a Manage group after them. A project's sidebar lists Overview, Data, Changes and
  Settings, then its services, with Objects under Advanced. A service's tabs use the names Zeabur uses:
  Overview (is it working, and if not why), Logs, Deployments (what changed), Usage, Networking,
  Variables, Files and Settings. A tab is never also a header button. A view only people who know
  Kubernetes open is a second segment in the tab it belongs to (`?mode=`), Settings' YAML; people look for them under the names they know, and an expert view does not
  earn a tab. A terminal is not a view of a page: it opens in the dock (see Shell), from the row of
  the replica it runs in; the replica count in the header lists those rows on every tab. The
  header's one "More" menu (⋯) holds actions only (Copy diagnosis, Delete), never a view and
  never an action already a header button (Restart); what does not apply is left out.
  In a form, an adjusting part is a folding section (Collapsible `section`). There is no
  beginner or expert switch: explanations attach to problems and first encounters, and nothing
  folds more than twice.
- **Fold, never hide.** Every deeper page stays one press away: a folded group remembers being
  opened (`remembered` in `lib/stores.ts`), a group that holds the page shown opens itself, and
  a link straight to a deeper page (`?tab=settings&mode=yaml`, a toast's View)
  shows it in place.
- **One current row.** The deepest place the page is has the selected fill; the rows it is under are
  ancestors (label in the text colour). Navigation links match their path exactly.

## Information architecture

Find the problem first, then let the person choose to dig into a service or to understand how the
project fits together. Workflow, comparison and relationships each have their own entry.

| URL                                 | Page                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| ----------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `/`                                 | **Home** answers three questions. What is wrong: one line with how many problems affect services and how many other things need attention, then the list, those that affect services first (4 shown), one button each. Besides the problems it has only what a person must act on: failed backups, members locked out, expired API tokens, a security release, Kubernetes out of support. What changed: the three projects that changed last, as cards. Is there room: each server with its state, memory and disk (5 shown, those with an issue first). Nothing shows before the first read is complete, so the page does not shift, and a failed read is said, never shown as all well.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `/cluster`                          | **Cluster**, tab Overview: how the cluster is, nothing that is set once. Version with an upgrade pill, needs attention with one row for each server that names everything wrong with it, missing setup, the Kubernetes API when a check fails. Servers as cards or, to compare many, as a list; the choice is kept in the browser. Each shows its state in words, address, system, CPU, memory and disk (what replicas reserve, marked as reserved, when use was not measured; a dash when unread), a terminal and a menu, and opens its page; above 7 there is a sort, a filter and a bound. **Add server** opens a drawer with what to prepare and either the commands of Zeatend or a prompt for an agent, filled in with the person's two SSH addresses; it waits for the new server and then says what comes next. Project usage: every row is a share of the whole cluster, down to what is not in use. Node alerts. Projects are Home's. Each section loads alone; a section the person may not read names the missing rule and copies a ClusterRole.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `/cluster/servers/$server`          | One **server**: what is wrong with it, its CPU, memory, disk and replicas, the services on it (those outside projects closed), its settings, then its system: memory by part, what is reserved, versions and address. **Who can use it** asks for services, never for a taint; its review says which services stop, leave or keep their place, and the YAML and the advanced settings have the taint. **Labels** offers those of the other servers. **Maintain** asks whether the replicas stay or move; a move names the services it stops or cannot move and shows its command. During maintenance the main action is **End maintenance**. A removal that stops the cluster or takes a service's only volume needs a checkbox, and the command for the machine comes after it.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `/cluster/events`                   | **Cluster**, tab Events: the events of the whole cluster, a row for each cause of a service or an object, said in words with the message below, which opens it. Warnings by default; the project and the search are in the URL, and only Refresh reads again.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `/cluster/disks`                    | **Cluster**, tab Disks: the servers' disk warnings, one row per server (used, total, left), then every disk with its project, searched and filtered (all, unused, one server; `?q`, `?server`, `?unused`). Rows, drawers and dialogs are the project's (`routes/project/disk-list.tsx`); a component's disk has no action.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `/cluster/backups`                  | **Cluster**, tab Backups: one cause first, with since when, whom it affects, whether anyone is told and one button. Then every project, deleted ones marked, with its newest time, what no backup holds and Restore; what a restore left to do; the settings as one list edited in drawers; and one history by time, the newest four first. A feature that is off is one form that turns it on.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `/cluster/components`               | **Cluster**, tab Components: each component under its name and summary in Zeabur Catalog; the installed ones with their state, the ones that need someone first, then the ones to install by name. A row opens one drawer with its settings, what uses it and one next step (Install, Update, Save); Remove asks first. Rare settings, the YAML and the steps are one level down. Reading it takes an administrator's rights; anyone else sees the missing rules and a ClusterRole to copy.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `/cluster/settings`                 | **Cluster**, tab Settings: what an administrator decides once for everyone, as groups of rows in the order a person sets a cluster up: name, Addresses and HTTPS (new services, certificates, public address), Deploy from GitHub, notifications, Sign-in, Advanced (address for `kubectl`, source of the usage history). A row says what is true now and its button opens a drawer; a setting that could not be read says so and has no button. A person without the rights sees the same rows without buttons. `/cluster/notifications` and `/cluster/github-app` open their group.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `/projects`                         | Projects as cards, or as a table with the same facts (remembered): the icon or first letter, name and main domain, then the state in words, the last change, and CPU and memory with a bar of its share of the cluster. The bar has no label: its amount and share show on hover and on keyboard focus. One choice orders both views (`?sort`: those that need a look first, last change, memory, CPU, name); a search above them (`?q`, `/` focuses it) by name or domain. Without metrics-server the CPU and memory rows are left out, and one line says how to get them. Then the other services in the cluster: each namespace that is not a project and that the person may read, with its CPU and memory; a switch adds the system ones.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `/projects/:p`                      | **Overview**: name, Map or List (`?view`, remembered), Create service and the page menu (restart all services, domains, runtime alerts, activity; the last three are drawers). Needs attention, then the services, with no side column and no health pill. Needs attention holds the server's problems, failing backups and then suggestions. Map: layered canvas, declared (solid) and inferred (dashed) edges, PVCs under cards, a problem on its card; a card opens a quick look (`?service=Kind/name`). List: the services table (name, state, first domain and how many more; no domain column on a phone). An empty project leads with what to do next. A project being deleted shows only its deletion: since when, what still cleans up, and Force delete once it stalls.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `/projects/:p/data`                 | **Data**: two tabs, Disks and Backups (`?tab=backups`). Disks: one line over the table (the full disks, or the room left on the one server they share), then one action per row. Backups: causes that stop several backups first, each with one action; then what each database and disk can be restored to, its schedule and one action; then the whole project, with what it leaves out and who restores it.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `/projects/:p/changes`              | **Changes**: what changed in the project.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `/projects/:p/create`               | **Create service**: every way to deploy on one page. One search over them all; a pasted repository address or image name shows its form alone, filled in (Enter opens it), and stays out of the URL because an address can hold a token. Then your own code, databases and storage, the ready-made apps by name, and Create from YAML last. A choice that needs a component the cluster lacks names it on its card and opens its install; what the person's role closes is disabled with the reason once above it.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `/projects/:p/create/$what`         | One form to create something, as a page (see Forms that create).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `/projects/:p/create/yaml`          | **Create from YAML**: the editor for objects of any kind, with what is wrong at its line.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `/projects/:p/objects`              | **Objects**: kinds first. Every served kind (custom resources too) is read on open, the usual and pinned ones first; kinds without access are marked; answers kept 45 s, Refresh re-reads, never polled; generated (`?generated`) and empty (`?empty`) kinds folded; `?q`; a name opens its YAML (`?object=group/version/resource/name`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `/projects/:p/services/:kind/:name` | **Service**: header (icon, name with a pencil, created, the replica count, Restart, and the ⋯ menu with Copy diagnosis, Copy name for kubectl and Delete; the state's pill on every tab but Overview; no `Kind/name` line), then the tabs (`?tab`). The replica count, a dot per replica (five at most) and the number, opens the list of replicas: unhealthy first, each with its server, start, usage, last restart and why, Logs (`?pod`, `&previous` for the run before the restart), Terminal and Files, and Restart, Copy full name and View YAML in its ⋯. **Overview**: see Overviews. **Logs** (`?pod`): a replica that is gone gives way to the current one, which the page names; its Terminal button opens a terminal in the replica shown, in the dock. A service others can connect to switches between Application, Requests and Events; a service without one, a database and an object store have no Requests. Requests (`&source=requests`, with `&status`, `&search`, `&slowerThan` and `&range` or `&from`, `&to`) lists what came through its domains, newest first. A request opens to its details and to the logs around it (`&request`), and a point of a Usage chart opens the requests behind it. Events (`&source=events`, `&pod` for one replica) has a row for each cause, in words, with the message, the replica and how often, in the frame of the cluster's events. A person who may not read logs finds the tab as Events, with the events alone. **Deployments**: **Now** holds the running release and what is on its way, a build or a newer release; **Build**, for a service built from source, holds the source, the newest image with Deploy newest, the builder and whether a new build deploys; **Earlier** holds the older releases, each with Compare and Roll back, and the builds no release runs. A build shows in the first release that runs its image, with its steps and agent plan behind Show details. **Files** shows a replica's files (see Files); a CronJob has the tab only when opened from a run's row. **Usage** without Metrics Server has one message with one next step, and what each replica reserves and its maximum. **Related services** on Networking gives each relation with its evidence. **Replicas** in Settings is one field, also when the number changes by time of day; the hours are the row under it. **Networking**, **Variables** and **Settings** (Compute, Health checks and Disks beside a section nav, `#part`): every edit is added to one pending plan ("2 changes pending · Review") whose dialog says what restarts, whether it fits and what is lost, and a tab holding one carries a dot. A menu view (`?tab=usage\ | yaml`, `?range`, `?split`) shows in place of the tabs. |
| `/projects/:p/settings`             | **Project settings**: one page of rows. A row says what is true now and its button opens a drawer. Name, description and icon; who can use it, with a link to the members; notifications; Advanced (connections from other projects, build resources, the namespace); then Stop using the project (pause all services, remove from Zeabur, delete). `#builds` opens the build limits. Without the right to change them, the same rows show without buttons and one line says how to get access. A namespace that is not a project has only its name and the row that makes it one.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `/projects/:p/settings/members`     | **Members** of one project, opened from its settings: each person with their role here and last sign-in, administrators included, then the API tokens that can use the project. Add member picks a member and a role, or starts an invitation with this project chosen. A row opens the same drawer as on Members.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `/members`                          | **Members**, one line each: name, access (administrator, or the role in which projects), last sign-in; administrators first, a filter from 11. A person who cannot sign in yet says so in their row with the state of their link; those with no link that works are also in a notice at the top with Create link. A member opens in one drawer: access, how they sign in, a new link, a reset after a lost device (removes every way to sign in and the sessions first), and Remove. A change of access and an invitation are reviewed in that same drawer; reset and Remove confirm with the cost first. A new link is shown once, and closing before it is copied asks first. Every write is the person's own Kubernetes request; without Zeabur Identity, one line says so.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `/members/tokens`                   | **API tokens**, the second tab of Members: the first to expire first, each with its access and end; an expired one has Renew on its row. A token opens in one drawer: when it ends and its renewal, where its rights differ from its roles as the cluster answers it (only when they do, in the warning colour), its access, and Delete, each with what happens to the programs that use it. A new token needs a project. Once issued it is shown once, as a kubeconfig to copy or download or as the parts of a request; the page asks for the API address when no administrator has set it, and closing before a copy asks first. The tab opens without Zeabur Identity and for a person who may not read the members.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `/account`                          | **Account**, from the context chip's menu: who you are (name, user name, role, Kubernetes user), your passkeys (rename; remove, never the last; Add a passkey opens your own one-time setup link in a new tab), a nudge for a backup when there is one passkey, and linked accounts. Signed in from a kubeconfig, one line says there is nothing to manage.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `/settings`                         | The person's own page: their account (name, how they sign in, the Kubernetes user name and groups one click away), the projects they can use with the role and what it can do (one line for an administrator, a filter from 11), how to connect from a terminal, and last language, theme and time zone. The account menu also names the Zeabur version and Zeabur Catalog commit.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |

Everything a person picks (tab, filter, sort, selected service, pod) is in the URL: links are
shareable and Back works. The map's viewport is kept per project for the visit, so coming back
from a service page finds the canvas as it was.

### Overviews

A service, job, database and object storage overview starts with `OverviewCard`: a large state
word with its dot (the project page's word), one line with since when or why, at most two buttons,
then the facts. The state is said once, so the header has no badge there. A problem is written
once: its cause in one line on the card, with why, evidence, raw error, Terminal and Copy diagnosis
in `DiagnosisDrawer`. A domain's problem stays with the domain, its fix on Networking. A template's
account and initial password are `SignInFacts`; the password is read only when asked for.
**Connects to** and **Used by** name the services it works with, four at most, and give the state of
one it needs that has a problem. Usage that cannot be read is one fact that says why. Recent
history (`routes/service/recent-history.tsx`) puts lanes on one time axis, with one pointer line
through them and the time before the history begins left blank under a sentence. Colour is never
the only sign: out of memory is a triangle, another restart a dot.

### Backups and disks

A page about whether something is safe answers that first: how far back the data can come, and
whether new data is still backed up. The server concludes (`standing`); the page only words it.
Never offer Restore without a finished backup. `RestoreForm` is the only restore form: when, then
where, then what happens as numbered steps. It restores to a new place by default; restoring over
data needs a tick, and its destructive button says what it clears. What a restore left to do stays
where it started until the person hides it, and a switch has its way back in the same place. A
backup form asks when, how long, then where. Times near now read as people say them
(`formatDayTime`). These pages do not name operators or backup tools.

A disk row (`routes/service/storage.tsx`) is labelled by its path, with room and place as the hint;
a missing copy or a full disk is a line of its own. Disk words, facts and deletion are shared from
`components/disks/`, with `diskOf` from `model/disk.ts`. Storage class, access mode, volume and
claim names are under Advanced only.

### Files

Services, databases and object storage show files with `FileManager`; a `FileSource` says what is
shown and what may be done with an entry. Add a source, not a flag, for another kind of storage.
It keeps desktop habits: click chooses, double-click or Enter opens, right click or long press
shows the menu, drag moves; a finger's tap opens. An action that does nothing for an entry is left
out, never disabled. The card has a fixed height and scrolls inside; narrow, the sidebar becomes
menus in the toolbar. Folder and place icons take the accent colour, file icons stay neutral. A
line under the files, not a badge, says what becomes of a change.

### Forms that create

A form that makes something new is a page under `/projects/:p/create/`: the way back to Create
service, then `CreateForm` or, for a template, `DeployLayout`, both with the fields on the left in
a `FieldCard` and, on the right, `WillBeCreated`, the one button and View YAML or the links. Narrow,
the right side goes under the form.

- The card holds what the service cannot be made without and what most people change: source,
  name, whether it is on the internet and its domain. The rest, including what Zeabur OSS found
  and filled in, is in More settings (`FoldedFields`), which opens while one of its fields is
  refused. A value it could not find moves up to the card.
- A missing field is named under it, and the first one takes the focus. The button is off only for
  what the form cannot fix, such as a missing component.
- A yes/no that decides more fields is a row with the switch at the right (`PublicFields`). Related
  fields share a row: two thirds and one third for a source and its version, halves for equals. A
  short choice of services is a row of checkboxes (`UsedBy`).
- `WillBeCreated` names services, databases and the domain with a sentence each, several helpers
  as one row, then what they ask of the cluster, then what to know before creating.
- What to read (guide, notes, YAML) and one part's settings open in a `FormDrawer`, not the form.
- The button says Deploy for what runs code or an app, Create for a database or a bucket.

## Shell

The frame is the design system's (`AppFrame`, `FrameSidebar`, `Sidebar`): the navigation drawer
beside the page, which scrolls on its own. There is no top bar and no breadcrumb.

- **Sidebar**: the logo; the search row (`SidebarSearch`, ⌘K); Home and Projects, then Cluster,
  Members and Settings under Manage; at the foot, the context chip (`ContextChip`): the cluster, who is
  signed in, and "Admin until 14:05" while admin rights are in use. Its menu links your Account and the cluster
  and holds Use or Drop admin rights, the language, the theme, and Sign out where people sign in.
- **Project sidebar**, which replaces the global one on every project page: back to Projects, the
  project's name (with its icon and a switcher) and description, the search row, Overview, Data,
  Changes and Settings, then the services under a Services label, with Create service as the first row (a violet plus, no box), grouped by `part-of` or by role (Web, Internal, Workers, Jobs, Data) as folding
  rows (`SidebarMenu`) with each service on the tree rail and a status dot; one group is listed
  flat. Objects and the objects that belong to no service are under Advanced, folded. The
  namespace is not repeated there: it is in project settings (Kubernetes namespace, copyable) and
  ⋯ Copy name for kubectl. On the settings pages the
  sidebar is their navigation instead: Back, the title, General.
- **Terminal dock** (`Dock`): the terminals live under the page, beside the sidebar, and outlive
  every page and service change: a terminal keeps its connection and what it printed until its
  tab closes. It has one header row: the tabs, then the shown terminal's replica, Reconnect and
  Hide. Below it is only the screen, a centered message when no terminal can open, or, once a
  shell is over, one bar under what it printed with why and Reopen. A Terminal row at the sidebar's foot (Ctrl+\` anywhere, also from inside a
  terminal; a backtick alone still types) shows or hides it; ⌘K has Show terminal too. Its tabs
  are a tab list: a service's shell (named by the service, and the container when the replica has
  several), its debug container when the image has no shell, and the project's kubectl terminal
  ("kubectl shop"); Delete or × closes one, and closing the last kubectl terminal leaves its pod
  to the server's grace period. A service's terminal opens from its replica's row in the header's list, its
  Logs tab, a diagnosis or ⌘K; the kubectl one from ⌘K or the empty dock, through its plan the
  first time and on the running pod after. A cluster administrator's root terminal on a server
  ("Server vps-1") opens at one press, from the server's card, its page or **Servers** in the
  dock's list, which is chosen already where no project is open. A line above the prompt says
  whose rights it has, its time limit and that an event records it; only a change to the
  namespace it runs in is reviewed first. The empty dock lists the person's running kubectl
  terminals in the project, to open again after a reload or stop. A terminal closed by its
  credential's expiry (4000) or idleness (4001) keeps its tab, says why and offers Reopen on the
  same screen; nothing folds the dock but the person. Its height is dragged at its top edge or
  moved with the arrow keys there, and kept per viewer. Folded, with terminals open, it is a bar:
  how many, and when the first credential among them expires. Escape inside a terminal is the
  program's; elsewhere in the dock it folds it. On a phone the dock is a sheet over the whole
  screen. Its code (xterm.js) loads the first time it opens.
- **Phones** (below `md`): a header (menu, logo, search) above the page; the menu opens
  the sidebar (global or the project's) in a sheet from the left.
- **⌘K palette**: projects, services, pods (their logs), domains, verbs for each service (open
  its logs or its terminal in the dock, edit its variables, see its changes; matched in English
  too), a few actions (the kubectl terminal, show or hide the dock), recent items.
  Enter while an IME is composing does nothing.

## Copy

Terse. Status is a dot plus one plain word ("● Ready 3/3", "● Keeps crashing"); the pod's own
reason (`CrashLoopBackOff`) and its restarts are in the pill's tooltip and in the details. Above
the fold a Pod is a replica, a probe a check (traffic, restart, startup); the Kubernetes words
stay in a plan's YAML tab and on the Objects page, never in a section of their own and never as
kind tags beside titles, rows or values. A fact the reader acts on, such as whether a volume's
data stays after it is deleted, is a plain sentence or row (docs/internal/wording.md, "Section
titles and terms").
Counts are short ("8/9 ready", "14 restarts") and shown once: not in a heading, a pill and the
list below it all at the same time. No sentences explaining a chart or restating a title; an
explanation a first-time user needs goes in a tooltip or an (i).
A search or filter box has no placeholder: its magnifying glass (or funnel) and its accessible name
say what it is. A placeholder stays only where it shows the format of a value (`250m`, `/healthz`)
or names one of two fields side by side (Name, Value).
A list that can grow long (variables past 15, domains past 10, a group of services, older
releases) gets a filter (`components/filter-field.tsx`) once it is long, a bounded frame
(`max-h-90`, scrolling inside, its header sticky) where it would push the rest of the tab far
down, and a sentence above it that sums it up; a short list stays as it is.
A write's confirmation is the one place for whole sentences: what will happen, in words a
first-time user follows (see Operations); its toast is a word or two and the thing it names.
Kubernetes terms stay as Kubernetes spells them in every language.

Zeabur OSS is for people who know Kubernetes, so the technical detail stays one step away, never in
the way ([progressive disclosure](https://www.nngroup.com/articles/progressive-disclosure/)):

- **Headings are plain words**: "Public", "Private", "Storage", not "Public · Ingress". The
  Kubernetes kind shows where an operator reads the object: a column (Networking's Via:
  `Ingress/shop`), a tooltip on the name (a claim is a PersistentVolumeClaim, a DNS name a
  Service), the details row under a page title (`Deployment busybox:1.37`), the YAML tab.
  `Panel` and `Section` take no kind.
- **No middle-dot strings** ("A · B · C"). Values that need a label get one ("Cluster k3s
  Namespace shop"); facts in a sentence-like line are joined with the locale's separator
  (`t("common.sep")`: ", " or "，"); otherwise separate elements set apart by space.
- **Pills are for status** (`StatusPill`, Badge's status tones): a state that can change. A kind,
  a licence, a fact ("HTTPS configured" is the lock's tooltip), a category (Recommended) or
  "Declared" is plain text, or nothing when it is the default; "Inferred" is said, "Declared" is
  not.
- **Monospace for what you could paste**: names, images, hosts, keys and values, commands. A
  kind, a label or a column of kinds is in the text face.
- **No subtitle that repeats or explains the heading**, no eyebrow above it, no `→` after link
  text (arrows only for direction in data: domain → service, port → target).

`bun run lint` fails on a `kube=` prop on `Panel` or `Section` (`ui/no-kube-heading`) and on a
middle dot in copy (`ui/no-middle-dot`). Status is a `StatusPill`, anything else plain text. Translations: English; Traditional
Chinese with Taiwan usage (專案, 服務, 設定, 日誌, 變數, 網域, 元件); Simplified Chinese (项目,
服务, 设置, 日志, 变量, 域名, 组件).

## Data honesty

Only real data. **Not read is not empty**: an empty list says there is none; one that could not be
read says so, with a warning dot, and is never worded as "none" or "no backup". A read that fails after it
once worked keeps what the page shows (`isUnread`), and one line above the page says that it could not be refreshed (`StaleNotice`). Where the API has nothing (usage without metrics-server, volume and node disk use
when the metrics store has none, certificate validity) the interface shows what it has
(requests and limits, requested size, "HTTPS configured"), and says in one line why the rest
is missing when it knows.

Fill leads with what is used, not what is reserved: a node's memory and disk, and a volume, show
used against allocatable or capacity, amber from 85% and red from 95% (a node's disk from 90%, where
the kubelet starts evicting); what pods reserve is the secondary figure and the bar's tick. Green
means checked: "nothing needs attention" only when every read behind it answered; otherwise the
line says what could not be checked. When the cluster does not answer, one banner on top names it,
when it last answered and the next try, the sections under it stay quiet, and Home shows the
projects as this browser last saw them, greyed. The same outcome on many nodes is one
line with one fix, the names behind a disclosure. The map's lines come from Kubernetes objects and variable
values, not from traffic: no animation, a legend, and the reason for each edge on hover. Where the
project's NetworkPolicy objects block an edge it is drawn dotted in the failure colour (warning
colour when only partly allowed); the Networking tab says the same per service and
always adds that enforcement depends on the cluster's network plugin. Backups show each claim's and database's schedule and latest run as the provider reports them,
and say plainly when no backup component is installed or its objects may not be read.

## Operations

Next to an operation (Restart), the target and the environment are spelled out:
`Cluster k3s Namespace shop Deployment/worker`, each value after its label (the version is the
cluster page's, not repeated here).

**New things deploy without a review** unless a decision is needed. With `useDeploy` the server
plans and exactly that plan's writes are applied; `needsDecision` (`model/deploy.ts`) opens the
review for a high risk, a conflict or a warning the person should weigh. A change to something that
runs keeps its review. A rename is reviewed on its own (`usePlanner` with `direct`), not held in
the pending changes, since it restarts nothing: the pencil (`PageName`) puts the field in place of
the title, and is absent for an object a tool manages or the person may not change. A database or
object store is titled with `storeTitle`; its Kubernetes name stays in links and plans.

Every other write is planned first: a page describes the change (`usePlanner`), Zeabur OSS answers with what
it will write, and a confirmation shows it in three layers
([progressive disclosure](https://www.nngroup.com/articles/progressive-disclosure/)):

1. **What will happen**, in plain sentences built from the change, the plan and the project
   (`components/plan/describe.ts`). The title already names the action, so the sentences say its
   effect, with the values that decide it, and never repeat the title: "A pod gets no traffic
   until connecting to port 8080 succeeds (checked every 10 s).", "api's 3 pods are replaced one
   at a time, so the service stays up.", what a variable or value change needs to take effect,
   and who else it touches ("Also affects web and worker (they read shop-config).").
2. **A button that names the action** ("Restart", "Save variables", "Roll back to revision 5",
   "Scale to 4"), never a bare "Apply" unless the changes are mixed beyond one draft ("Save"). The token's countdown shows
   only in its last two minutes; once it runs out, the button reviews the change again.
3. **Technical details**, folded: the YAML diff, the one place for the fields that change, and
   the fields other tools own. An object is named above its diff only when the plan changes
   more than one.

The weight follows the plan's `risk`, which the server decides when it plans: a low-risk
change (a restart with at least two ready pods, scaling) gets the smaller dialog; a high-risk one
(a restart with fewer, scaling to zero, deleting a ConfigMap or Secret key, a rollback, any storage
change, a YAML edit, removing a domain, a policy that isolates) the wide one with the consequence
first, in a warning callout, and a destructive button. Everything else is the wide dialog without
the callout.

Sentences hold up to five changes (`components/plan/groups.ts`, `FEW`). Past that the dialog
leads with a fixed summary, conclusion first: what blocks it (in a failure callout, the button
disabled with the reason beside it), one aggregated risk callout, one line of counts ("1 removed,
6 changed, 32 added, stays up, fits") and one line of cost. Below, folding groups with their
counts: a draft by object, then part, each a Field, Before, After table (removed first, "—" for
none, a Secret's value hidden); a bulk action by outcome, each a Service, Replicas, Effect table,
with the exceptions open. A table scrolls inside a bounded height under a sticky header and turns
two-line on a phone; from twelve rows a filter box sits above. A sentence never lists more than
three names: the rest are "and N more" with Show all. A plan can ask for a tick in
place of typing the name (`PlanAsk.tick`) and offer one thing to do first (`PlanAsk.first`).
Undo's toast is titled by its count ("Scale
45 services back up").

Confirming closes the dialog at once; the outcome is a toast (Sonner, one toaster in the shell,
loaded after the first page; `components/plan/outcome.ts`). Success says "Applied" with what
changed and a View action to where it shows (Deployments after a restart or rollback,
Variables, the object), or Undo where the change can be taken back as a change of its own
(scaling: Undo plans and applies the scale back). Failure says why in plain words: `409` "Changed
in the meantime" with Review again (the same change planned afresh, the dialog reopened), `403`
the permission the person's role lacks, `422` for an object Helm, Argo CD or Flux manages where to
change it, `429` to try again shortly; anything else passes the server's detail on.
An apply that wrote something before it stopped, or whose last answer was lost, opens a dialog instead
(`components/plan/stopped.tsx`) that lists what was done, refused, uncertain and not started; Review
what is left sends the same changes with the objects that are done, so that the server plans the
rest, and says what became of the uncertain write.

Edits are made where the value lives: a literal variable in the Variables tab, a ConfigMap or Secret value
in that object's editor (a panel on the right, the key a variable reads highlighted), a domain in
Networking. Variables are edited in the list itself (`model/env-edit.ts`), without a mode: Add
variable opens a row at the top, the pencil opens a row's name and value, and a removed row stays
struck through with Undo until the change is applied. Each ConfigMap or Secret the service reads
is a group of its own under its name, and what Kubernetes fills in comes last. Pasting
`NAME=value` lines into a name splits them into rows, and the .env view is a text field (one
container only) that reads quotes, `export`, comments and blank lines, with the variables from
elsewhere below it to read. Repeated, invalid or already-set names are flagged where they are
typed and hold the review. The edits wait in the service's pending changes, one env change per
container; the bar names the variables and says what applying does to the running service, in the
server's judgement. Discard reverts; leaving the page with edits asks first. The pencil of a
variable that reads a key opens the object's editor at that key; a Secret's value is masked until
shown, and the
review never shows it. A workload or object managed by Helm, Argo CD or Flux keeps its edit
controls disabled with the reason in a tooltip; restart stays allowed.

A container with no shell offers a debug terminal: Open debug terminal plans an ephemeral
container with a shell beside the app (the review says it stays until the replica is replaced),
waits for it, and attaches, in the same dock tab; a running one is reopened without a review. A
project whose cluster lets Zeabur OSS hand over the person's credentials has a kubectl terminal in
the dock (an old `/projects/:p/terminal` link opens the project with it): a pod with kubectl and
helm acting as the signed-in person, planned first (the review says whose rights it has, how
long the credential lasts and that others with exec rights in the namespace can use it), listed
with Open and Stop, and ended when the credential expires. Running locally, none is offered.

Settings holds the forms (TanStack Form, loaded with the tab): compute (replicas; requests and
limits per container, with the largest node's allocatable beside them) and health checks (readiness,
liveness and startup, each with its effect in an (i) and a preset on the Service's port; they stay in
Settings because they also gate a rollout; the three share one card, a row each, with their fields
in fixed columns). These forms have no buttons of their own: what is typed waits in the page's draft
and is saved once from its bar. The images section has a field per container, its tag selected on
focus, and Private registry: a switch and one row per login (`components/registry-login.tsx`, the
same fields as a new Docker image service), which are the pod's `imagePullSecrets`. Zeabur OSS reads
an edited image from its registry by itself and says the result under the field. Disks are rows that
open a drawer: facts first, then only what can change (with nothing to change, View and Close). A
choice of places is a radio card with one line of consequence, and one place asks nothing. What a
form does to the running service is a short list above Advanced. A removed disk keeps its claim and
data, and edits join the same draft. Modules add their own sections after Settings' forms
through `modules/service-settings.ts`, an explicit list; their changes are their provider's change
types and still go through the confirmation. Releases lists the workload's templates newest first;
any one compares with the running one as a YAML diff, and Roll back plans a return to it (the
confirmation says ConfigMap and Secret contents are not rolled back). YAML is editable where it is shown
(a service's YAML tab, the Objects panel): Edit opens CodeMirror (its own chunk, loaded on first
use), and Review plans the edited object. Kinds Kubernetes makes itself (pods, events, ReplicaSets,
ControllerRevisions) stay read-only.

## Content Security Policy

The server sends `script-src 'self'` with Trusted Types and no inline script
(`crates/zeabur-ui`, `CSP`). Styles are `style-src 'self' 'unsafe-inline'`: Sonner inserts its
style sheet in a `<style>` element when the toaster loads and offers no nonce
([sonner#449](https://github.com/emilkowalski/sonner/issues/449)), and CodeMirror inserts its
theme the same way. `style-src` decides whether such elements apply
([MDN, style-src](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Content-Security-Policy/style-src)),
so both load as their authors ship them, without build-time patches. shadcn/ui's Chart writes a
`<style>` through `dangerouslySetInnerHTML` only for colours given in its config; charts take
the theme's `--chart-*` in their marks instead, so it writes none (Trusted Types would refuse it). Inline styles can change how
the page looks, not run code. Our own markup still keeps styles in classes: `index.html` has no
`<style>` or `style=""` (`scripts/postbuild.ts`), and `style` props carry only custom properties.
Sonner inserts its sheet after `app.css`, so Zeabur OSS's overrides of it (`app.css`, end) carry one
more selector.

## States

- **Loading**: skeletons shaped like the content (`LoadingRows`), announced politely.
- **Error**: `Problem` for every API error (RFC 9457), and a service's diagnoses, in five
  layers: what happened (naming the object), why (the rule, with this occurrence's numbers), "What
  to do" with one action, then the evidence (values and where they were read) and the raw answer
  ("Raw error", with a link to the problem type's page), both folded. Every
  layer is a keyed sentence in the reader's language. A toast says the first three only.
- **Missing permission** is a normal state, not an error (`components/refused.tsx`): a muted
  line where the data would be ("Seeing Secrets needs admin rights."), one action ("View as
  admin", "Retry as admin" where it re-runs a request, or "Use admin rights" where a permission
  hint said no before anything was asked) when admin rights are offered, else
  "Ask a cluster administrator.", and everything else (the refused request, kube-apiserver's
  answer, a role to hand over) behind one closed "Details". A refused kind shows in the section
  it feeds, never as a banner on top; a page has at most one such line for kinds with no section
  of their own. A whole area the person may not see is left out.

## Secrets

Lists and service pages never carry a value. On a service's Variables tab, "Reveal db-credentials"
fetches one Secret on request (`POST …/reveal`, `no-store`); values live in the tab's component
state only and disappear on leaving the tab or the service (the service route remounts its page
for each service). The YAML of one Secret (the Objects panel, a service's YAML tab) is the object
as the cluster gives it to the person, `data` in base64; a plan's diff shows `(hidden)` and the
`last-applied-configuration` copy stays hidden. The key editor reads the same YAML: one row per
key, the value masked until its eye is pressed (no second request), a copy button for the decoded
value, and a binary value as its size with a download, never in a text box. It sends only the keys
changed; typing then clearing a masked value is no change. Those keys go as one merge patch that
reads nothing, so `patch` on the Secret is enough and the last write to a key wins. The plan
compares a YAML edit with the Secret as read, as for any other object, so it needs `get`.

## Navigation and state

Each route's loader waits for the queries its page reads, so a page opens with its data; TanStack
Query keeps the cache and a loader never fails on the cluster's answer (the page shows a forbidden
or missing object in place). State that belongs to one project or service (a revealed Secret, the
log toolbar, the canvas viewport) resets when the project or service changes (`remountDeps`).
What a person picks to share or come back to (tab, pod, filters, sort, the quick look) is in the
URL; a search box writes what is typed with `replace` and starts again from the URL after Back,
Forward or a link.

## Motion and focus

Motion follows the design system's README, "Motion": which pattern moves how, its timings, what
never animates, and what is left under `prefers-reduced-motion` (opacity and colour only). Use
its utilities and components, not `transition-*` classes of your own. Here that means:

- Popups, dialogs, sheets, tooltips, toasts and collapsibles move as the design system's
  components do. A disclosure is `CollapsibleTrigger variant="disclosure"`, not a chevron of its
  own.
- An element Base UI does not mount takes `usePresence`, so its exit plays: the quick look
  (`sheet-motion-end`) and the draft bar (`overlay-motion`). The palette keeps its body mounted
  through the close, is anchored to the top so typing never moves it, and its fallback has its
  height.
- `SwapText` for one service's own status word and counts (the service header, the quick look,
  a rollout's progress); never for rows in a list or table.
- A row this tab just created (a variable, a domain, a volume) enters once (`lib/created.ts`);
  rows that load or poll in, logs, charts and the map do not move.
- A move to another page (another service, opening a project) fades the main panel in with the
  router's `page` view transition (`pageViewTransition`, or `usePageTransition` where the browser
  has no typed view transitions); the sidebar stays. A change of search only (a tab, a filter)
  is no page move: a tab panel fades in (`TabsContent`), nothing slides.
- Hovering a link to a service or project preloads it, so the transition shows a loaded page.
- Pages do not shift as they load: a route's loader reads what sits at the top of its page, a
  skeleton has the size of what replaces it, and a part that arrives later goes below the rest or
  holds its place.

Focus shows as the design system's outline or a border, background or underline, never a glow
ring; scrollable regions (the log) still take focus.
