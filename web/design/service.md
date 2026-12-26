# Service page

- **Replicas** are said in words first, "2/3" (ready out of desired).

- **Tabs** are the segmented `Tabs`, the only tab style; a service's tabs fill its column, each
  with its icon (none on a phone, where the tabs also tighten so short labels fit; a row that
  still overflows scrolls with its far edge faded), no counts.

A service's tabs use the names Zeabur uses: Overview (is it working, and if not why), Logs,
Deployments (what changed), Usage, Networking, Variables, Files and Settings. A tab is never also
a header button. A view only people who know Kubernetes open does not earn a tab. The YAML of a
service is that of its objects, so Settings and the ⋯ menu lead to their map. A terminal is not a
view of a page: it opens in the dock (see [Shell](shell.md)), from the row of the replica it runs
in; the replica count in the header lists those rows on every tab. The header's one "More" menu
(⋯) holds actions only (Copy diagnosis, Delete), never a view and never an action already a header
button (Restart); what does not apply is left out.

## `/projects/:p/services/:kind/:name`

**Service**: header (icon, name with a pencil, created, the replica count, Restart, and the ⋯ menu
with Copy diagnosis, Copy name for kubectl and Delete; the state's pill on every tab but Overview;
no `Kind/name` line), then the tabs (`?tab`). The replica count, a dot per replica (five at most)
and the number, opens the list of replicas: unhealthy first, each with its server, start, usage,
last restart and why, Logs (`?pod`, `&previous` for the run before the restart), Terminal and
Files, and Restart, Copy full name and View YAML in its ⋯. **Overview**: see
[Overviews](service.md#overviews). **Security** (`?mode=findings`) opens from its Security line,
there only when something was found: the first thing to do, then suspicious actions, secrets in
the image and vulnerabilities, those with a fix first; it says apart that nothing was found, not
scanned yet, not readable and not installed.

## Logs

**Logs** (`?pod`): a replica that is gone gives way to the current one, which the page names; its
Terminal button opens a terminal in the replica shown, in the dock. A service others can connect
to switches between Application, Requests and Events; a service without one, a database and an
object store have no Requests. Requests (`&source=requests`, with `&status`, `&search`,
`&slowerThan` and `&range` or `&from`, `&to`) lists what came through its domains, newest first. A
request opens to its details and to the logs around it (`&request`), and a point of a Usage chart
opens the requests behind it. Events (`&source=events`, `&pod` for one replica) has a row for each
cause, in words, with the message, the replica and how often, in the frame of the cluster's
events. A person who may not read logs finds the tab as Events, with the events alone.

## Deployments

**Deployments**: **Now** holds the running release and what is on its way, a build or a newer
release; **Build**, for a service built from source, holds the source, the newest image with
Deploy newest, the builder and whether a new build deploys; **Earlier** holds the older releases,
each with Compare and Roll back, and the builds no release runs. A build shows in the first
release that runs its image, with its steps and agent plan behind Show details.

## Files tab

**Files** shows a replica's files (see [Files](storage.md#files)); a CronJob has the tab only when
opened from a run's row.

## Usage, networking and settings

**Usage** without Metrics Server has one message with one next step, and what each replica
reserves and its maximum. **Related services** on Networking gives each relation with its
evidence. **Replicas** in Settings is one field, also when the number changes by time of day; the
hours are the row under it. **Networking**, **Variables** and **Settings** (Compute, Health checks
and Disks beside a section nav, `#part`): every edit is added to one pending plan ("2 changes
pending · Review") whose dialog says what restarts, whether it fits and what is lost, and a tab
holding one carries a dot. A menu view (`?tab=usage`, `?range`, `?split`) shows in place of the
tabs.

## Overviews

A service, job, database and object storage overview starts with `OverviewCard`: a large state
word with its dot (the project page's word), one line with since when or why, at most two buttons,
then the facts. The state is said once, so the header has no badge there. A problem is written
once: its cause in one line on the card, with why, evidence, raw error, Terminal and Copy
diagnosis in `DiagnosisDrawer`. A domain's problem stays with the domain, its fix on Networking. A
template's account and initial password are `SignInFacts`; the password is read only when asked
for. **Connects to** and **Used by** name the services it works with, four at most, and give the
state of one it needs that has a problem. Usage that cannot be read is one fact that says why.
Recent history (`routes/service/recent-history.tsx`) puts lanes on one time axis, with one pointer
line through them and the time before the history begins left blank under a sentence. Colour is
never the only sign: out of memory is a triangle, another restart a dot.

## Variables and object values

Edits are made where the value lives: a literal variable in the Variables tab, a ConfigMap or
Secret value in that object's editor (a panel on the right, the key a variable reads highlighted),
a domain in Networking. Variables are edited in the list itself (`model/env-edit.ts`), without a
mode: Add variable opens a row at the top, the pencil opens a row's name and value, and a removed
row stays struck through with Undo until the change is applied. Each ConfigMap or Secret the
service reads is a group of its own under its name, and what Kubernetes fills in comes last.
Pasting `NAME=value` lines into a name splits them into rows, and the .env view is a text field
(one container only) that reads quotes, `export`, comments and blank lines, with the variables
from elsewhere below it to read. Repeated, invalid or already-set names are flagged where they are
typed and hold the review. The edits wait in the service's pending changes, one env change per
container; the bar names the variables and says what applying does to the running service, in the
server's judgement. Discard reverts; leaving the page with edits asks first. The pencil of a
variable that reads a key opens the object's editor at that key; a Secret's value is masked until
shown, and the review never shows it. A workload or object managed by Helm, Argo CD or Flux keeps
its edit controls disabled with the reason in a tooltip; restart stays allowed.

## Settings

Settings holds the forms (TanStack Form, loaded with the tab): compute (replicas; requests and
limits per container, with the largest node's allocatable beside them) and health checks
(readiness, liveness and startup, each with its effect in an (i) and a preset on the Service's
port; they stay in Settings because they also gate a rollout; the three share one card, a row
each, with their fields in fixed columns). These forms have no buttons of their own: what is typed
waits in the page's draft and is saved once from its bar. The images section has a field per
container, its tag selected on focus, and Private registry: a switch and one row per login
(`components/registry-login.tsx`, the same fields as a new Docker image service), which are the
pod's `imagePullSecrets`. Zeabur OSS reads an edited image from its registry by itself and says
the result under the field.

Modules add their own sections after Settings' forms through `modules/service-settings.ts`, an
explicit list; their changes are their provider's change types and still go through the
confirmation.

## Releases

Releases lists the workload's templates newest first; any one compares with the running one as a
YAML diff, and Roll back plans a return to it (the confirmation says ConfigMap and Secret contents
are not rolled back).
