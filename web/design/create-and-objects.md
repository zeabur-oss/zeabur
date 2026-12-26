# Creation and Kubernetes objects

## `/projects/:p/create`

**Create service**: every way to deploy on one page. One search over them all; a pasted repository
address or image name shows its form alone, filled in (Enter opens it), and stays out of the URL
because an address can hold a token. Then your own code, databases and storage, the ready-made
apps by name, and Create from YAML last. A choice that needs a component the cluster lacks names
it on its card and opens its install; what the person's role closes is disabled with the reason
once above it.

## `/projects/:p/create/$what`

One form to create something, as a page (see
[Forms that create](create-and-objects.md#forms-that-create)).

## `/projects/:p/create/yaml`

**Create from YAML**: the editor for objects of any kind, with what is wrong at its line.

## `/projects/:p/objects`

**Kubernetes objects**: the services, databases and object stores, each with the kinds it is made
of, then the objects that belong to none with the reason. One of them (`?of=group/Kind/name`) is a
map: a request's path from the domain to the replicas on top, what they use under it, a line for
each field that names another object, a dashed border for what a controller makes and an amber one
for what does not exist; two lists where there is no room. An object
(`?object=group/version/resource/name`) is its YAML beside the others of the same service. What
belongs together comes from the server's placement (`GET …/placement`); the page relates nothing
itself. **All objects** (`?view=kinds`): kinds first. Every served kind (custom resources too) is
read on open, the usual and pinned ones first; kinds without access are marked; answers kept 45 s,
Refresh re-reads, never polled; generated (`?generated`) and empty (`?empty`) kinds folded; `?q`.

## Forms that create

A form that makes something new is a page under `/projects/:p/create/`: the way back to Create
service, then `CreateForm` or, for a template, `DeployLayout`, both with the fields on the left in
a `FieldCard` and, on the right, `WillBeCreated`, the one button and View YAML or the links.
Narrow, the right side goes under the form.

- The card holds what the service cannot be made without and what most people change: source,
  name, whether it is on the internet and its domain. The rest, including what Zeabur OSS found
  and filled in, is in More settings (`FoldedFields`), which opens while one of its fields is
  refused. A value it could not find moves up to the card.
- A missing field is named under it, and the first one takes the focus. The button is off only for
  what the form cannot fix, such as a missing component.
- A yes/no that decides more fields is a row with the switch at the right (`PublicFields`).
  Related fields share a row: two thirds and one third for a source and its version, halves for
  equals. A short choice of services is a row of checkboxes (`UsedBy`).
- `WillBeCreated` names services, databases and the domain with a sentence each, several helpers
  as one row, then what they ask of the cluster, then what to know before creating.
- What to read (guide, notes, YAML) and one part's settings open in a `FormDrawer`, not the form.
- The button says Deploy for what runs code or an app, Create for a database or a bucket.

## Deployment review

**New things deploy without a review** unless a decision is needed. With `useDeploy` the server
plans and exactly that plan's writes are applied; `needsDecision` (`model/deploy.ts`) opens the
review for a high risk, a conflict or a warning the person should weigh. A change to something
that runs keeps its review.

## YAML editing

YAML is editable where it is shown (Kubernetes objects): CodeMirror is its own chunk, loaded with
the page. Once typing stops, the text is checked against the kind's JSON Schema (`GET /schemas/…`)
and the names in the project; an error is on its line and in the bar with the field it was meant
to be, and a missing object is only a warning. Edits stay while the person goes from one object to
the next, and one review plans them all; the diff is open in it, because a person who wrote YAML
reads the lines. A refusal goes back to its object and line. Kinds Kubernetes makes itself (pods,
events, ReplicaSets, ControllerRevisions) and what a controller owns stay read-only, with a link
to what makes them.
