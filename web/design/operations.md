# Operations

Next to an operation (Restart), the target and the environment are spelled out: `Cluster k3s
Namespace shop Deployment/worker`, each value after its label (the version is the cluster page's,
not repeated here).

A rename is reviewed on its own (`usePlanner` with `direct`), not held in the pending changes,
since it restarts nothing: the pencil (`PageName`) puts the field in place of the title, and is
absent for an object a tool manages or the person may not change.

## Confirmation

Every other write is planned first: a page describes the change (`usePlanner`), Zeabur OSS answers
with what it will write, and a confirmation shows it in three layers ([progressive
disclosure](https://www.nngroup.com/articles/progressive-disclosure/)):

1. **What will happen**, in plain sentences built from the change, the plan and the project
   (`components/plan/describe.ts`). The title already names the action, so the sentences say its
   effect, with the values that decide it, and never repeat the title: "A pod gets no traffic
   until connecting to port 8080 succeeds (checked every 10 s).", "api's 3 pods are replaced one
   at a time, so the service stays up.", what a variable or value change needs to take effect, and
   who else it touches ("Also affects web and worker (they read shop-config).").
2. **A button that names the action** ("Restart", "Save variables", "Roll back to revision 5",
   "Scale to 4"), never a bare "Apply" unless the changes are mixed beyond one draft ("Save"). The
   token's countdown shows only in its last two minutes; once it runs out, the button reviews the
   change again.
3. **Technical details**, folded: the YAML diff, the one place for the fields that change, and the
   fields other tools own. An object is named above its diff only when the plan changes more than
   one.

## Risk and change counts

The weight follows the plan's `risk`, which the server decides when it plans: a low-risk change (a
restart with at least two ready pods, scaling) gets the smaller dialog; a high-risk one (a restart
with fewer, scaling to zero, deleting a ConfigMap or Secret key, a rollback, any storage change, a
YAML edit, removing a domain, a policy that isolates) the wide one with the consequence first, in
a warning callout, and a destructive button. Everything else is the wide dialog without the
callout.

Sentences hold up to five changes (`components/plan/groups.ts`, `FEW`). Past that the dialog leads
with a fixed summary, conclusion first: what blocks it (in a failure callout, the button disabled
with the reason beside it), one aggregated risk callout, one line of counts ("1 removed, 6
changed, 32 added, stays up, fits") and one line of cost. Below, folding groups with their counts:
a draft by object, then part, each a Field, Before, After table (removed first, "—" for none, a
Secret's value hidden); a bulk action by outcome, each a Service, Replicas, Effect table, with the
exceptions open. A table scrolls inside a bounded height under a sticky header and turns two-line
on a phone; from twelve rows a filter box sits above. A sentence never lists more than three
names: the rest are "and N more" with Show all. A plan can ask for a tick in place of typing the
name (`PlanAsk.tick`) and offer one thing to do first (`PlanAsk.first`). Undo's toast is titled by
its count ("Scale 45 services back up").

## Outcomes

Confirming closes the dialog at once; the outcome is a toast (Sonner, one toaster in the shell,
loaded after the first page; `components/plan/outcome.ts`). Success says "Applied" with what
changed and a View action to where it shows (Deployments after a restart or rollback, Variables,
the object), or Undo where the change can be taken back as a change of its own (scaling: Undo
plans and applies the scale back). Failure says why in plain words: `409` "Changed in the
meantime" with Review again (the same change planned afresh, the dialog reopened), `403` the
permission the person's role lacks, `422` for an object Helm, Argo CD or Flux manages where to
change it, `429` to try again shortly; anything else passes the server's detail on. An apply that
wrote something before it stopped, or whose last answer was lost, opens a dialog instead
(`components/plan/stopped.tsx`) that lists what was done, refused, uncertain and not started;
Review what is left sends the same changes with the objects that are done, so that the server
plans the rest, and says what became of the uncertain write.
