# Home and projects

A project's sidebar lists Overview, Data, Changes and Settings, then its services, with Kubernetes
objects under Advanced.

## `/`

**Home** answers three questions. What is wrong: one line with how many problems affect services
and how many other things need attention, then the list, those that affect services first (4
shown), one button each. Besides the problems it has only what a person must act on: failed
backups, members locked out, expired API tokens, a security release, Kubernetes out of support.
What changed: the projects that changed last, as one row of cards (three, or four in two columns).
Is there room: each server with its state, memory and disk (5 shown, those with an issue first).
Nothing shows before the first read is complete, so the page does not shift, and a failed read is
said, never shown as all well.

## `/projects`

Projects as cards, or as a table with the same facts (remembered): the icon or first letter, name
and main domain, then the state in words, the last change, and CPU and memory with a bar of its
share of the cluster. The bar has no label: its amount and share show on hover and on keyboard
focus. One choice orders both views (`?sort`: those that need a look first, last change, memory,
CPU, name); a search above them (`?q`, `/` focuses it) by name or domain. Without metrics-server
the CPU and memory rows are left out, and one line says how to get them. Then the other services
in the cluster: each namespace that is not a project and that the person may read, with its CPU
and memory; a switch adds the system ones.

## `/projects/:p`

**Overview**: name, Map or List (`?view`, remembered), Create service and the page menu (restart
all services, domains, activity; the last two are drawers). Needs attention, then the services,
with no side column and no health pill. Needs attention holds each service that did something
serious in the last 7 days, the server's problems, failing backups and then how many suggestions
there are, which leads to them.

Map: layered canvas, declared (solid) and inferred (dashed) edges, PVCs under cards, a problem on
its card; a card opens a quick look (`?service=Kind/name`).

List: the services table (name, state, first domain and how many more), problems first, every
header sorts (`?sort`, `?desc`). With more than 10 rows it has a search (`/`; name, image, domain
or kind, `?q`), a filter by state (`?status=attention\|healthy`) and by type
(`?type=domain\|internal\|data\|jobs`), and restarts (from 1280px), CPU and memory (from 1024px;
narrower, a menu sorts by one and it shows under the state). CPU and memory are read when shown,
left out without metrics-server, and a dash, never 0, when not measured. It lists 20 rows, or as
far as the last one that needs attention, then one button for the rest.

A sidebar group of more than 10 services starts closed, with its count and problems. An empty
project leads with what to do next. A project being deleted shows only its deletion: since when,
what still cleans up, and Force delete once it stalls.

## `/projects/:p/suggestions`

**Suggestions**: settings the services lack that broke nothing yet, grouped by what they avoid
(losing data, an outage, security), under Overview with a way back to it. One row per setting,
whatever the number of services: what is missing and for whom, why it matters, one button. The
button sets it for all of them in one confirmation (a checkbox and a value each), opens the form
that asks for more, or says what to change by hand. A row's menu skips it for the project; Skipped
lists those, each with Restore. A map card's mark opens it for one service (`?service=Kind/name`).

## `/projects/:p/changes`

**Changes**: what changed in the project.

## `/projects/:p/settings`

**Project settings**: one page of rows. A row says what is true now and its button opens a drawer.
Name, description and icon; who can use it, with a link to the members; notifications; Advanced
(connections from other projects, build resources, the namespace); then Stop using the project
(pause all services, remove from Zeabur, delete). `#builds` opens the build limits. Without the
right to change them, the same rows show without buttons and one line says how to get access. A
namespace that is not a project has only its name and the row that makes it one.

## Map viewport

The map's viewport is kept per project for the visit, so coming back from a service page finds the
canvas as it was.

## Project sidebar

- **Project sidebar**, which replaces the global one on every project page: back to Projects, the
  project's name (with its icon and a switcher) and description, the search row, Overview, Data,
  Changes and Settings, then the services under a Services label, with Create service as the first
  row (a violet plus, no box), grouped by `part-of` or by role (Web, Internal, Workers, Jobs,
  Data) as folding rows (`SidebarMenu`) with each service on the tree rail and a status dot; one
  group is listed flat. Kubernetes objects and the objects that belong to no service are under
  Advanced, folded. The namespace is not repeated there: it is in project settings (Kubernetes
  namespace, copyable) and ⋯ Copy name for kubectl. On the settings pages the sidebar is their
  navigation instead: Back, the title, General.

## Connections and networking

The map's lines come from Kubernetes objects and variable values, not from traffic: no animation,
a legend, and the reason for each edge on hover. Where the project's NetworkPolicy objects block
an edge it is drawn dotted in the failure colour (warning colour when only partly allowed); the
Networking tab says the same per service and always adds that enforcement depends on the cluster's
network plugin.
