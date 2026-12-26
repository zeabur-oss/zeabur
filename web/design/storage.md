# Storage

## `/cluster/disks`

**Cluster**, tab Disks: the servers' disk warnings, one row per server (used, total, left), then
every disk with its project, searched and filtered (all, unused, one server; `?q`, `?server`,
`?unused`). Rows, drawers and dialogs are the project's (`routes/project/disk-list.tsx`); a
component's disk has no action.

## `/cluster/backups`

**Cluster**, tab Backups: one cause first, with since when, whom it affects, whether anyone is
told and one button. Then every project, deleted ones marked, with its newest time, what no backup
holds and Restore; what a restore left to do; the settings as one list edited in drawers; and one
history by time, the newest four first. A feature that is off is one form that turns it on.

## `/projects/:p/data`

**Data**: two tabs, Disks and Backups (`?tab=backups`). Disks: one line over the table (the full
disks, or the room left on the one server they share), then one action per row. Backups: causes
that stop several backups first, each with one action; then what each database and disk can be
restored to, its schedule and one action; then the whole project, with what it leaves out and who
restores it.

## Backups and disks

A page about whether something is safe answers that first: how far back the data can come, and
whether new data is still backed up. The server concludes (`standing`); the page only words it.
Never offer Restore without a finished backup. `RestoreForm` is the only restore form: when, then
where, then what happens as numbered steps. It restores to a new place by default; restoring over
data needs a tick, and its destructive button says what it clears. What a restore left to do stays
where it started until the person hides it, and a switch has its way back in the same place. A
backup form asks when, how long, then where. Times near now read as people say them
(`formatDayTime`). These pages do not name operators or backup tools.

A disk row (`routes/service/storage.tsx`) is labelled by its path, with room and place as the
hint; a missing copy or a full disk is a line of its own. Disk words, facts and deletion are
shared from `components/disks/`, with `diskOf` from `model/disk.ts`. Storage class, access mode,
volume and claim names are under Advanced only.

## Files

Services, databases and object storage show files with `FileManager`; a `FileSource` says what is
shown and what may be done with an entry. Add a source, not a flag, for another kind of storage.
It keeps desktop habits: click chooses, double-click or Enter opens, right click or long press
shows the menu, drag moves; a finger's tap opens. An action that does nothing for an entry is left
out, never disabled. The card has a fixed height and scrolls inside; narrow, the sidebar becomes
menus in the toolbar. Folder and place icons take the accent colour, file icons stay neutral. A
line under the files, not a badge, says what becomes of a change.

## Backup status

Backups show each claim's and database's schedule and latest run as the provider reports them, and
say plainly when no backup component is installed or its objects may not be read.

## Databases and object storage

A database or object store is titled with `storeTitle`; its Kubernetes name stays in links and
plans.

## Disk settings

Disks are rows that open a drawer: facts first, then only what can change (with nothing to change,
View and Close). A choice of places is a radio card with one line of consequence, and one place
asks nothing. What a form does to the running service is a short list above Advanced. A removed
disk keeps its claim and data, and edits join the same draft.
