# Changelog

All notable changes to Zeabur. Versions follow [Semantic Versioning](https://semver.org/); before 1.0.0, a minor or patch release may break the API. Each section comes from the change files in `.changeset/` (CONTRIBUTING.md, "Releases").

## 0.3.16 (2026-12-24)

### Features

#### See and filter the events of the whole cluster

**Cluster** has a new **Events** tab with the Kubernetes events of every namespace, so you can find out why something outside your projects is stuck, such as a system replica that waits for a node. It shows warnings by default and filters by namespace, kind, reason and text. An event about a service links to that service. Kubernetes keeps events for one hour by default, so older ones aren't listed.

`GET /api/v1/cluster/events` takes the new filters `kind`, `reason` and `text`, and names the service an event is about. The `scope` parameter is gone, and events from before a replica became ready are no longer left out.

#### Components and templates share one form that starts with the choices most people make

Installing a component now starts with its settings, with names and descriptions in your language and the values they start with. Click **Next** to keep the defaults, or change a setting and go back with **Use the default**. A key that a component needs, such as the OAuth client of Tailscale, has a name and a description in your language too. The YAML of a chart and the export for Flux and Argo CD are under **Advanced**.

The form of an app template looks the same. What you must fill in comes first, and resources and the deployment history are under **Advanced**.

#### Every way to deploy is on one page

**Create service** replaces the **New** menu. The page lists your own code, databases, object storage and the ready-made apps, and one search finds any of them. Paste a Git URL or an image name into the search and its form opens filled in. A choice that needs a component the cluster doesn't have says which one before you open it. After you create a database, object storage or an app, Zeabur takes you to where it runs. **Create from YAML** is at the end of the page.

#### Home shows what needs you first, and the cluster's settings are on one page

**Home** starts with every problem across your projects, worst first, each with its cause and the next step. The projects you opened last and the cluster's usage follow. **Projects** shows a project's state as a label instead of a line that looked like its description, and **Members** lists admins before the members of projects.

**Cluster** has the tabs **Overview**, **Events**, **Backups**, **Components** and **Settings**. Domains, public addresses, certificates, the GitHub App and notifications moved to **Settings**, one page with its contents at the left. The old addresses of **Notifications** and **GitHub** open the right section.

**Warnings in the last hour** is gone from **Home** and **Cluster**. A warning that takes a service down is listed as a problem with its cause.

### Fixes

- Build history and service diagnoses follow Builder’s run order when timestamps tie
- The chart rejects a conflicting issuer.url before it breaks sign-in with bundled Zeabur Identity
- Show incomplete build reads without replacing workload diagnoses or reporting empty history

#### Recovery views show the state and the action, and the commands are in the docs

A project being deleted has a page of its own: how the deletion is going, what still cleans up and, when it is slow, **Force delete** with what it can leave behind. It no longer shows suggestions, **Add** or settings that can't apply. An empty project shows only the ways to add a service. Messages about nodes, certificates, permissions and leftover database objects name the next step in Zeabur OSS or who can help. The matching `kubectl` steps are in the docs.

The template form no longer downloads a Kustomize project. It links to the docs, where `zeaburctl templates export` prints the template's YAML.

#### The API no longer answers fields nothing used

`GET /api/v1/projects/{project}/services/{kind}/{name}` and the fields that neither the web interface, `zeaburctl` nor the server read are gone. The pages look the same.

#### A project that could not be read is never shown as healthy

The home page and the projects list say when a project's services, builds or databases could not be read, and no longer count that project as fine. Settings that could not be read say so, and a change to them is refused until they can be read again. In the API, a project in the list has `workloads`, with its health and services or the error, in place of `health`, `services` and `read`.

#### Each read in the API answers with its content or its error

Usage, volumes, history, logs and Gateways in the API used to pair a list with a `state`, a `message` and `errors`. Each now has one value: `{"items": […]}` or `{"error": {…}}`, where `error.code` is `404` when the component is not installed and `403` when access is refused.

#### Backups no longer offers to set up what it couldn't read

When you weren't allowed to read Velero's storage locations or schedules, **Cluster > Backups** showed an empty setup form, as if none existed. The page now says that the location or schedule couldn't be read, and your backups stay above the settings. The same applies to a location or schedule whose definition isn't valid.

#### Builds are in Deployments, and a replica's terminal and files are on its row

**Deployments** shows what runs now, what is being built, where the source comes from and what came before, so a build and the version it became are one entry. **Terminal** and **Files** moved from the top of the page to each replica in **Overview**. **Auto-deploy new builds** is under **Settings**, **Build**.

The terminal panel has one header row: the open terminals on the left, the replica and its controls on the right. When a container has no shell, or a shell ends, the panel says so and offers the next step. A screen reader now reads terminal output, and names repeated buttons such as **Copy** and **Show details** by what they act on.

#### Cluster keeps its tabs when you may not open Backups or Components

Someone without the rights for **Backups** or **Components** saw the whole **Cluster** page replaced by a note for administrators. The tabs now stay, and the page lists the missing rights with a ClusterRole to copy for an administrator.

The ClusterRole for **Backups** now also lists Deployments, which Zeabur needs to find Velero. Without it, the page stayed closed even after an administrator applied the role. **Backups** also names a single right that is missing, and S3 destinations you may not list no longer look like an empty list.

#### The ClusterRole for Components opens the page

**Cluster** → **Components** stayed closed even after an administrator applied the ClusterRole the page offers. The role could only list objects, but Zeabur also reads some of them by name. The role now has both rights, and covers the objects of the components you install from the catalog. The missing rights on the page match it.

If you applied the old role, copy it again from the page and apply it. Do the same if the page closes after someone installs another component.

#### Delete a project with one deletion of its namespace

Deleting a project now deletes its namespace and nothing else first. Kubernetes deletes what is in it. Zeabur no longer deletes the databases first and waits up to a minute for them, so the page answers at once, and a deletion cannot stop halfway. The review says that everything in the project goes, also what is added after you opened it.

An empty project with a MySQL or MongoDB database can stay listed as **Deleting…** for a few minutes longer than before. You no longer need the right to delete its database objects, only the namespace.

**Force delete** now appears only when an object still waits for its finalizer five minutes after the deletion started. Until then the operator is usually still cleaning up.

#### Failed component installs explain what went wrong in the Helm Job

A failed chart step shows the cause when the installer Pod still has evidence, with a link to troubleshooting steps. The Helm release and its workloads stay visible even when the installer log cannot be read.

#### A list that could not be read says so

A list Zeabur may not read, or could not read, now says so in its place instead of looking empty: cluster backups, S3 destinations, storage classes, build history, API tokens and pending setup links. The message names the exact right that is missing, and the role Zeabur offers to an administrator now covers every list on the cluster and backups pages.

#### The log store's network policy lets Request metrics read it

**Request metrics** from Zeabur Catalog counts requests from the log store. The `zeabur-log-store` NetworkPolicy that Zeabur OSS offers under **Missing setup** used to block it, so it recorded no requests. If you already applied that policy, delete it with `kubectl delete networkpolicy zeabur-log-store -n observability`, then press **Fix** again on the cluster page. Between the two steps, any replica can connect to the log store.

#### A change that stops partway says exactly what was written

Every change you apply, in a project, the cluster, or members, now goes through one path. When it stops, the answer names what Kubernetes confirmed, the step it stopped at, and a write whose answer was lost.

A template upgrade that stops partway no longer blocks the next one. It stays in the deployment history as a version, so upgrade again or restore an earlier version.

#### Fix pages that said the wrong thing or led nowhere

- Before you isolate a project, the review says that other projects can no longer reach its services, and the button reads **Isolate** instead of **Allow**.
- An address of a project or a service that doesn't exist says so and links back. It no longer looks like an empty project. `GET /api/v1/projects/{project}` answers 404 for a project without a namespace.
- A database or object storage page shows its state once, next to the name.
- The domains of a project no longer carry a green mark that was about the service, not the domain.
- A database without a place for backups no longer says "No backups yet" above a list of backups.
- A StatefulSet that keeps data on no volume gets instructions to export the data and create the service again, instead of a **Fix** that Kubernetes refuses.
- When the browser refuses to copy, the text opens selected, so you can copy it yourself.

#### Reviews say what a change does in plain words

The review of an image change names the image it replaces and the new one, such as `nginx` to `kk`, or the two tags when only the tag changes. A Pod Security warning from Kubernetes is now one sentence that says whether it was there before the change and whether it stops new replicas from starting. Kubernetes's own words are one click below it, and any other warning keeps them in view.

Reviews also stop repeating themselves. The general rule about restarts, the YAML paths of values the review already names and the second copy of each warning are gone. A service with one ready replica of two is no longer called a service with one replica, and a service that stops all its replicas first no longer says that it stays up.

#### Updating a new service no longer drops requests

A replica of a service created with a port waits 5 seconds before it stops, so requests move to the new one first. The review now says the same about interruptions for any number of changes: the replicas are replaced one at a time, or the service may be down briefly.

#### A service's Overview shows its address first and every problem in one place

The address is the largest thing on the page, with **Open website** beside it. Failed builds, stuck rollouts, crashes and domains that don't work are all listed under **Needs attention**, each with what to do. Replicas are listed on the page instead of in a popover, and words such as replica and private address explain themselves when you click them.

#### Each problem of a service is listed once

**Needs attention** on a service lists each problem once, with its cause and what to do. A failed build, an app that listens on another port and a domain without a DNS record now read the same way as every other problem, and also show on **Home** and the project page when they stop the service. An address that only waits for the service to start is no longer listed as a problem of its own.

In the API, `diagnoses` covers failed builds, wrong ports and domains, and each entry has a `severity`. `refusedPort` and `consequence` are gone; `portFix` holds the port to change to.

#### Agents check that data can come back before they delete it

With the `zeabur-oss` skill, an agent that is asked to delete a project, volume, database or object storage first reads each volume's reclaim policy and the last finished backup, and tells you. If the data can't come back, it doesn't delete: it offers a backup, or you delete it in Zeabur OSS.

#### Backups warns when the Velero component manages the default location

Change the destination in the component settings or clear its list of backup storage locations and wait for Helm to finish before editing the destination in Backups. This prevents Helm from writing an old bucket back over the selected destination.

## 0.3.15 (2026-12-23)

### Fixes

#### Apply checks same-named objects in different Kubernetes API groups

When two objects share a resource name, namespace and plural in different API groups, Zeabur now dry-runs both before writing either. If admission rules change after preview, a refusal of the second object stops the batch before the first write.

#### Failed component changes report the objects already written

When a component step fails, the API returns the confirmed writes in the problem’s applied field. It identifies dry runs in the error detail and reports writes with an uncertain outcome separately.

#### The zeabur-oss skill sends build and sign-in tasks to the Zeabur Builder and Zeabur Identity skills

For builds and for users, passkeys and sign-in clients, the `zeabur-oss` skill now points the agent to the Zeabur Builder and Zeabur Identity skills on GitHub, which hold the rules for those tasks. The agent reads them like a docs page, so you add only `zeabur-oss/zeabur`. Inviting members and giving them projects stays with the Members page of Zeabur OSS.

#### Zeabur Identity finishes its requests before it restarts

Zeabur now installs Zeabur Identity v0.3.16. Requests and background tasks get 20 seconds to finish when Identity shuts down. If a worker that sign-in needs stops, Identity exits so that Kubernetes restarts it. Run `helm upgrade` to move Zeabur Identity to it.

#### Component installs wait for admission webhooks to start

When a chart registers a webhook before its service has an endpoint, Zeabur retries the affected apply up to 30 times. This lets Longhorn finish creating its local storage class without a second click on Install.

#### Other resources shows incomplete reads

If Kubernetes discovery or a resource query fails, the project page keeps available rows and offers a retry even when there are no rows to show.

#### The container file browser's mount rules live in the Kubernetes library

What a container's mounts show and refuse (Secret volumes, the kernel's paths, read-only mounts, mount points) and the file listing and preview now sit in `zeabur-kube`, beside the commands that read the files. The routes keep reading the request, the access check, and writing the response. Nothing changes for people using the file browser.

#### Change a service's image version and registry login in Settings

Choose Update version in Overview, or open Settings, and type the new version over the tag. Turn on Private registry to pick a login the project already has or to add one. Zeabur checks that it can read the image as you type. A new Docker image service can also use a saved login.

## 0.3.14 (2026-12-21)

### Features

#### See what would hold replicas back before you move them off a node

The **Move replicas off** dialog now lists the replicas that a PodDisruptionBudget does not let go right now, and the replicas that can be moved but that no other node can run, because their volume is only on this node or no other node has the labels they require. When you cannot read some of this, the dialog says what is missing.

#### Services use the workload's `app.kubernetes.io/name` label as their default display name

Set a different name in the service's Settings, or clear it to use the label again. Without either, Zeabur shows the workload name. Changing the display name keeps the workload, its pods and its addresses in place.

### Fixes

#### An agent signs in as you with a device code and checks its rights first

The chart's `kubectl` client now also accepts the device code grant, so a coding agent can sign in to the cluster with your own account: kubelogin prints an address, you open it and approve, and you never give the agent your passkey or a token. "Let an agent sign in as you" in "Connect from your computer or CI" shows the kubeconfig and a prompt.

The `zeabur-oss` skill now tells the agent to run `kubectl auth whoami` and `kubectl auth can-i --list` before the first change and report who it is, the cluster, the project and its rights. It stops when you named no context and the kubeconfig has more than one, and when its rights do not cover the task.

#### A StatefulSet owns the claims of its templates only when they carry its owner reference

Kubernetes keeps the PersistentVolumeClaims a StatefulSet's claim template made when the StatefulSet is deleted, unless its retention policy is `Delete` and the claims carry its owner reference. The graph now shows such a claim as made from the claim template, and as owned by the StatefulSet only when the owner reference is there.

#### A component step whose Helm install failed shows the release and its workloads apart

When helm-controller's install job for a component fails, the step stays failed and now also shows when the job failed, the latest Helm release revision with its status and time, and how many of the release's workloads are ready. When the release was deployed again outside Zeabur after the job failed, the step says so and notes that helm-controller's next install job may change it.

#### A docs page for working in Zeabur OSS with kubectl

"Use Zeabur OSS with kubectl" lists the Kubernetes objects behind projects, services, domains and builds, and shows how to check who you are and what you may do, wait for a deploy from Git, read why a build failed, and read events and logs. "Let an agent install for you" adds a prompt that hands an installed Zeabur OSS to a coding agent, which signs in as you with a device code.

With `--output json`, a zeaburctl error now names in `next` the docs page to read, such as `https://oss.zeabur.com/docs/zeabur/deploy/upload.md`. `zeaburctl --help` points to `https://oss.zeabur.com/llms.txt`.

#### Node memory use is measured against the whole machine

The Nodes page measured a node's memory use against what is allocatable to replicas, but the figure counts the system's processes too. On a server with a large system reserve, a healthy node could show more than 100% used and 0 free. Memory use, its parts and the cluster total are now measured against the machine's memory, as the node's health already was. The hatched start of the bar is the system reserve, with the system's own use drawn inside it, so the bar shows when the system uses more than its reserve. The mark for what replicas reserve starts after the hatch. Hover the bar to see how much is left to reserve. **Free** is now **Not in use**.

#### Spot deployment, routing and storage problems before they cause downtime

Project checks now flag autoscaling and eviction conflicts, broken Service and Ingress references, stale ConfigMap risks, scheduling and rollout problems, probe port mistakes, and policies that block the standard DNS path. Volume attachment errors also point you to the pod and node still using the disk.

#### A packaged Traefik or KEDA of an older chart major takes Zeabur's settings

Zeabur no longer refuses to install a component when RKE2 or k3s ships Traefik or KEDA with a chart major other than the catalog's. Zeabur Catalog v0.7.18 writes only its own settings to the packaged chart's HelmChartConfig, so they apply to the version the cluster runs.

#### A service shows only the pods its controller made

Health, rollout, restart and timeline views tie a pod to a workload by its controller's uid, as deletion already did. A pod of another Deployment that matches the same labels, a pod left by an older workload of the same name, and a pod made on its own no longer count toward a service. When the ReplicaSets cannot be read, a Deployment's pods are not shown rather than guessed from labels.

#### A plan names workloads that read a ConfigMap or Secret through a projected volume

A plan that changes a ConfigMap or Secret now lists a workload that mounts it only as a source of a
projected volume. Deleting the object, rolling back a workload and the connections between services
count these readers too.

#### A service deletion stops when what it takes is now used elsewhere

Before it deletes anything, an apply that deletes a service with what only it uses makes the plan again. If another service started to use one of those objects after the review, or the lists that show who uses them can no longer be read, the apply is refused and asks for a new review.

#### Plans read workload references from the same evidence as the graph

A plan that changes a ConfigMap or Secret now also names a workload that lists it in a pod volume
no container mounts: kubelet still needs the object to start the pod. Deleting a claim that a
StatefulSet's claim template made warns that the StatefulSet still uses it for every ordinal, not
only the first.

#### Backups show where each Velero schedule writes and whether Velero is running

Each schedule on the Backups page names the location its backups go to (the one it names, else the default one), with that location's status, its last run and its last complete backup, next to when it runs. A failed check of a location shows only its kind (keys refused, bucket missing, storage unreachable), never Velero's raw message with the endpoint or bucket. When Velero's server isn't available, the page says that no schedule will run.

#### Deleting a service selects only the objects labelled `zeabur.com/service`

Zeabur now writes the label `zeabur.com/service: <service>` on what it creates for a service, beside `app.kubernetes.io/name`: the Deployment, its Kubernetes Service, Secrets, volumes, routes from "Add domain", public and private ports, build variables and autoscaler. Deleting a service selects an object by default only when it has this label or a template's label. Other tools and hand-written YAML also write `app.kubernetes.io/name`, so an object with only that label is still listed but not selected.

Objects made by an earlier version have no `zeabur.com/service` label and are listed unselected. Select them in the list to delete them with the service.

#### One short zeabur-oss skill replaces the zeabur and zeabur-install skills

`npx skills add zeabur-oss/zeabur` now adds one skill, `zeabur-oss`. It tells a coding agent that Zeabur OSS is Kubernetes, how to sign in as you and check its rights, and the rules it follows, and links to the Markdown pages of the Zeabur OSS, Zeatend and Zeabur Identity docs for each task. The prompt in "Let an agent install for you" now installs the skill first.

If you added the old skills, remove them with `npx skills remove zeabur zeabur-install`.

#### zeaburctl errors are JSON for agents, with one table of exit codes

Every zeaburctl command now takes `--output json`. With it, an error is one JSON object on stderr with `kind`, `detail` and `next`, the commands to run next. A failed command exits with `2`, and `3` when zeaburctl cannot reach the cluster or Zeabur Catalog. `doctor` keeps its own exit codes.

Without a terminal, zeaburctl never asks. A missing value exits with `4` and names the option. In a script, `zeaburctl up` now makes a missing service only with `--yes`. An error without `--output json` starts with `error:` instead of `zeaburctl:`.

#### `zeaburctl up --output json` names the build it started

After the upload, `zeaburctl up` waits up to 60 seconds for Zeabur Builder to start the BuildRun of the uploaded folder, and names it. With `--output json` it prints one JSON object on stdout: the project, the service, the folder's digest and the BuildRun, so the next command can follow the build without reading the progress text.

#### The GitHub Actions example for `zeaburctl up` makes the service on its first run

The workflow in "Deploy from outside the cluster" now passes `--yes`, so its first run makes the service instead of stopping with exit code `4`. The page says what `--yes` does in CI.

## 0.3.13 (2026-12-16)

### Fixes

#### v0.3.12 ships in this release

The v0.3.12 run failed while it pushed the Helm chart, so v0.3.12 was not published. This release carries every change listed under 0.3.12.

#### Apply errors identify objects by API version, kind and name

The applied and unknown objects in an apply error no longer include the redundant `plural` field.

#### Switches and namespace pickers for component settings

Above a chart release's values, each boolean in its settings has a switch, and each list of namespaces, such as SeaweedFS Operator's `watchNamespaces`, has a checkbox for each namespace.

### Security

#### Search engines leave the panel and the sign-in pages out of results

The Zeabur panel asks search engines to leave its pages out of search results. Zeabur now installs Zeabur Identity v0.3.13, whose sign-in and account pages ask the same. Run `helm upgrade` to move Zeabur Identity to it.

## 0.3.12 (2026-12-15)

### Features

#### Update MySQL and MariaDB from database settings

MySQL and MariaDB databases created from **New → Database** now use templates from the Zeabur Catalog. MariaDB 12.3 is available for new databases; 11.8 is no longer offered.

When a newer patch release is available for your database's version line, open **Settings** and choose **Update to** to review the image change. Your database stays on its current image until you apply the change. If it has only one instance, requests are interrupted while it restarts.

#### New Dragonfly databases follow the operator's image

Dragonfly databases created from **New → Database** now use the catalog template. When you upgrade Dragonfly Operator, the review shows which databases will switch to a new image. Databases with an explicitly configured image keep it. A database with only one instance experiences a brief interruption while it restarts.

#### Warn when project network policies have no effect

The cluster page and `zeaburctl doctor` now warn you when project network isolation is unavailable, either on KubeSolo or on a cluster whose administrator has marked NetworkPolicy enforcement as disabled.

The cluster gaps API returns the new fix kind `manual` when a cluster administrator needs to resolve the issue.

#### Deploy another copy of a template in the same project

Choose **Deploy another copy** to deploy the same named template again without creating a separate project.

#### Edit a template before deployment

Before deploying a template, open **Settings** next to a service to adjust its storage, compute resources, or scheduling. Expand **All objects** to edit the Kubernetes YAML directly. The form keeps your edits as you change other inputs and flags conflicts before you review the deployment.

You can also inspect your edits as JSON Patch or export a Kustomize project for local review.

New deployments can save their settings and YAML edits in the project, and upgrades reapply those edits. To return to an earlier configuration, review a previous version and deploy it again. This does not roll back volume data or generated passwords.

#### Reuse secrets across template deployments

When a template asks for sensitive information, such as an API key, storage credentials, or an SMTP login, you can choose an existing project secret that contains the required keys. This works with templates such as Hermes Agent, LobeChat, LibreChat, OpenClaw, Dify, and Ghost.

To create one, choose **New secret**, keep the suggested name, and enter each value in its password field. For a new deployment, Zeabur creates the secret as part of the same reviewed change and adds the template's labels. Secret values stay out of the review and deployment inputs.

Upgrades start with the secret already in use. If you choose a new secret during an upgrade, review and create it separately first. It remains in your project even if you cancel the upgrade.

### Fixes

#### Keep build step titles visible beside long image references

Long image references no longer hide the build step's title or duration. Hover over a shortened reference to see it in full.

#### Show namespaces created before a cluster change fails

If saving the first S3 destination fails after Zeabur creates its namespace, the error now lists that namespace along with any other objects already written.

#### Report unsupported settings when importing Docker Compose

Zeabur now recognizes more forms of `privileged`, including strings such as `"true"` or `yes` and variables that resolve to a true value, as Docker Compose does.

If Zeabur cannot read a `privileged`, `network_mode`, `pid`, `cap_add`, or `devices` value, the import reports that it was left out instead of silently skipping it.

#### Configure dashboard sessions

The dashboard still signs users out after 1 hour of inactivity or 12 hours overall. To change these limits, set `global.session.idle` and `global.session.absolute`. The bundled Identity chart uses the same limits.

Enable `sessionPersistent` to keep session cookies across browser restarts. Use this setting only on trusted devices, as it affects all users, including administrators.

#### Component exports use the catalog namespace selectors

The unused `--zeabur-namespace` flag has been removed from `zeaburctl components export`. If your scripts pass this flag, remove it and its argument to continue exporting the same objects.

#### Reinstalling the GitHub App no longer duplicates repositories in the picker

Each repository appears once, using the most recently refreshed grant. Under **Cluster → GitHub App**, cluster administrators can review and revoke grants for installations that GitHub no longer lists.

#### Report unreadable field ownership

If Zeabur cannot parse a field key in `managedFields`, it no longer assumes that the entry owns no fields. Zeabur rejects changes that depend on that entry, explains why, and reports the error in the timeline.

#### Jump to sections in project settings

The sidebar now lists the available project settings and highlights the section you're viewing. Jump directly to a section without scrolling through the entire page. The terminal and account controls stay at the bottom.

#### Release signatures go to Rekor v2

Zeabur now records signatures for release files, images, and the chart in Sigstore's Rekor v2 log, with a timestamp from Sigstore's timestamp authority.

Use cosign 3.0.5 or later to verify these signatures. The verification commands remain unchanged, and earlier releases still verify.

#### Domain checks recognize a matching CNAME when addresses rotate

A domain that follows the configured CNAME to a working address no longer shows “Points elsewhere” when a separate lookup of the CNAME target returns a different IP address.

#### Keep non-string secret values out of error messages

Errors when writing a Secret now hide `data` and `stringData` values even when they are numbers, booleans, lists, or maps. Previously, only string values were hidden.

#### Share project reads when opening the service overview

When you open a service, the project, rollout, and route trace requests can share one fresh project snapshot instead of reading it separately. Each request still uses your cluster connection, and route checks run independently of rollout progress.

#### Report fields that cannot be read

Zeabur now identifies fields whose values do not match the expected type in a plan, its preview, project gaps, and the object's page. Previously, Zeabur treated these fields as absent, which could cause a plan to skip a mount, a claim, or a route, or leave an object's readiness unreported.

## 0.3.11 (2026-12-11)

### Fixes

#### Windows builds of zeaburctl and Zeabur Desktop are signed again

The Windows runner image no longer has `unzip`, so the v0.3.10 run could not sign the Windows files and v0.3.10 was not published. This release carries every change listed under 0.3.10.

## 0.3.10 (2026-12-11)

### Fixes

- Connection checks recognize named ports on native sidecars when the transport matches

#### The Builds tab shows each build in four phases

Each build in the Builds tab shows a thin progress bar over its four phases: get the source, analyze the project, build the image and push the image. The line under the bar says which phase runs or failed, how many are done and the total time. Under it, each phase has its own time, a short summary and its own output: the source and analysis output, and the build's steps with their output and errors, with cached steps folded into one line. The newest build opens its phases while it runs or when it failed. After the build's replica is deleted, the phases and their times stay without the output.

#### Zeabur Catalog v0.7.11

The MySQL and Dragonfly templates have a name input. It names the template's objects and its generated Secret, so they no longer take fixed names such as `dragonfly-auth`.

When you deploy one of these templates with a name such as `cache`, Zeabur keeps its generated password in the Secret `cache-auth` and labels each of its objects with `app.kubernetes.io/instance: cache`. Two copies with different names can then run in one project.

#### Components install through Zeabur Catalog's engine

Zeabur plans and applies cluster components with the engine that Zeabur Catalog releases, so a component installs the same way from Zeabur and from `zeabur-catalog install`. An install that needs a newer CRD than one another tool installed, such as Gateway API's, now says which CRD and which versions, and how to fix it. The plan of a removal lists the namespaces it leaves. A cert-manager install finishes once its ACME issuers have registered their accounts.

#### The server builds changes to running databases and object storage

Setting up, changing or turning off a database's backups, backing up now, removing a stalled backup, resizing a database, the MongoDB 8 memory setting, and adding or deleting a bucket or growing an object storage each have a draft endpoint. The server reads the database or the store and returns the writes for its operator, and the web plans them as before. A form the server refuses, such as a bucket name that is taken, shows why.

#### Diagnoses name their fix

Each diagnosis of a service now says what fixes it, such as reading the logs, raising the memory limit or changing the health checks, so the button under a problem no longer depends on how its sentence is worded. A Service that has no ready replica because none starts is marked as following from that failure.

#### The sign-in pages have the Zeabur favicon and a title per page

Zeabur now installs Zeabur Identity v0.3.10. Its sign-in pages show the Zeabur favicon, and each page has its own title in the browser tab. Run `helm upgrade` to move Zeabur Identity to it.

#### New services and databases start from values with a source, not a size

The Small, Medium and Large sizes are gone. A service made from an image or Git starts with 20m CPU, 128 MiB of memory and a 256 MiB memory maximum; change them in **Settings** → **Compute**, where the Vertical Pod Autoscaler's suggestions show once it has measured the service. A new database or object storage starts from the CPU, memory and disk of its Zeabur Catalog template, and its settings take CPU and memory amounts instead of a size. The plan API ignores the `size` field of image and Git services, and `GET /api/v1/service-sizes` is gone.

#### Access keys limited to some buckets

An object storage's **Overview** has an **Access keys** section. **New access key** makes a key that can only read, or read and write, the buckets you choose, for a CDN, a backup tool or another outside service. The key is the SeaweedFS Operator's own user, key and S3 policy, so the S3 gateway refuses the key on other buckets, and refuses uploads and deletes from a read-only key. Each key shows its buckets and access and its credentials, and revoking it stops it at once.

#### Zeabur's own refusals no longer blame the cluster

When Zeabur refuses a change before it reaches the cluster, such as basic auth on an HTTPRoute, the message now says Zeabur refused it and points at the details, instead of saying the cluster rejected it. The API answers these with the problem kind `refused` and the refusal's code, such as `feature_unsupported`.

#### Project settings sections are named by what they do

Project settings now has the sections Project, Builds, Connections, Backups, Notifications, All services and Danger zone, each with a line that says what it is for. Build limits sit in Builds, and pausing or restarting every service moves to All services. The page is one long list of plain rows under the title "Project settings".

#### Set the public DNS records and Kubernetes API address

Cluster admins can set **Public addresses** on the cluster page, for a cluster people reach through NAT, a CDN or a load balancer the cluster doesn't know about. The DNS records you write (A, AAAA, CNAME or another type such as ALIAS) are shown on the domain pages as written and in order, and the DNS check counts a domain as pointed when it resolves to an A or AAAA value or to an address a host name value resolves to. The Kubernetes API address becomes the `server` of the kubeconfig of each new API token and shows in the kubectl guide. With neither set, domain pages use the address the ingress reports, as before; a host name in that address is now looked up too.

#### Secret variables on the service page

The **Variables** tab shows two sections. **Environment variables** lists the values set on the service and the variables it reads from config files. **Secret variables** lists the variables it reads from secrets, with their values hidden.

In **Edit**, the lock at the end of a row moves the variable's value into a secret: one of the project's secrets, or a new one you name. The variable keeps its place in the service and reads the value from that key, so it still takes effect over the same name in sources read in whole. Saving plans the key's value with the other edits, and creates the secret when it doesn't exist yet. Click the lock again to move the value back. A row that reads a key of a config file or secret has no value field: it shows that source under its value, with a link to edit the value in that source's editor. A secret's value stays hidden until you show it. The `.env` view holds only the variables kept on the service.

A config file or secret that a service reads in whole now shows each variable it gives: a line names the source, then one row per key, with the value for a config file. A secret's values stay hidden until you show them.

When the same name comes from more than one source, the variables that don't take effect are crossed out, with the source that wins.

#### A config file or secret is shared when several services read it

Project settings no longer has a **Shared variables** section, and Zeabur no longer uses the `zeabur.com/shared-variables` label. A config file or secret that two or more services read is shared, whatever made it, and its editor lists every service that reads it. On a service's **Variables** tab, **Read a config file or secret** lists every config file and secret of the project and says which other services already read the one you choose. A config file or secret that no service reads shows as **Unused** under **Other objects**, where you can delete it. A label left on an existing object changes nothing, so there is nothing to do when you upgrade.

#### Upgrade a deployed template

Open **Add** → **App template** and choose a template already in the project to upgrade it. Template objects are now written with the field manager `zeabur-catalog`, so an upgrade keeps the fields someone changed after the deploy and lists them. For each field you keep the current value or take the template's. To deploy a template with kubectl, apply the export with `--field-manager zeabur-catalog`.

## 0.3.9 (2026-12-09)

### Security

#### Fixes for advisory GHSA-9v5x-2xcv-fwm9

Advisory [GHSA-9v5x-2xcv-fwm9](https://github.com/zeabur-oss/zeabur/security/advisories/GHSA-9v5x-2xcv-fwm9) reported problems in Zeabur OSS 0.3.8 and earlier. This release fixes the ones below. They matter most on a cluster that several people sign in to, and to anyone who runs `zeaburctl up`.

- **Image inspection.** Any signed-in person could make Zeabur read an image from a registry, without rights in the project, and a registry served over HTTPS could redirect that read to a plain HTTP address inside the cluster. Zeabur now first checks that the person may create Deployments in the project, and does not follow a redirect from HTTPS to HTTP.
- **Zeabur's domain.** When an HTTPRoute served Zeabur OSS (`httpRoute.enabled` without an Ingress), a project's Ingress or HTTPRoute could take Zeabur's domain. A project's Ingress could also take every domain that no rule names, through `spec.defaultBackend`. The `zeabur-system-hosts` policy now refuses both.
- **Terminals.** An open terminal stayed open after its session ended by the idle or absolute limit, or after Zeabur Identity refused to renew it. It now closes.
- **Metrics and log stores.** A replica in any project could query the VictoriaMetrics and VictoriaLogs stores, which hold every project's metrics and logs. The cluster page now suggests a NetworkPolicy for each store that lets in only its collectors, Zeabur and Zeabur Proxy. Apply it from the cluster page: Zeabur does not add it by itself.
- **Database export.** A MySQL or MariaDB database whose name starts with a dash reached the dump tool as an option, and a double quote or backslash in a password could add settings to the dump tool's config file. Names are now passed after `--`, and passwords are escaped.
- **`zeaburctl up`.** A chain of symbolic links in the folder could point outside it, and `zeaburctl up` uploaded the file it reached. Such links are now skipped, as Builder skips them.
- **Smaller fixes.** A project's plan accepted a cluster-scoped write to an object named like the project, such as a Node; Kubernetes still checked the person's rights. It now accepts only the project's own Namespace. Every `/api` answer carries `X-Content-Type-Options: nosniff`, and creating a GitHub App sends you back only to Zeabur's own origin.

### Fixes

#### Templates from Zeabur Catalog's format v3

Zeabur reads Zeabur Catalog's templates in format v3, from `https://oss-catalog.zeabur.com/v3/`: plain Kubernetes YAML that each input changes. Earlier Zeabur releases keep reading `/v2/`.

On the deploy form, an input with a fixed set of values is a select, and each refused value says what it must look like: a choice, a number in a range, a length or a pattern. An inline release with inputs, such as Victoria Logs' storage class, shows those inputs in the component settings.

`zeaburctl templates export` takes every input with `--set`, the domain and the cluster issuer too: `--set domain=rss.example.com --set clusterIssuer=letsencrypt`. The `--domain` and `--cluster-issuer` options are removed. If a required input is missing, the command prints nothing and names the input.

#### Component removal survives a status write

Removing a component no longer fails with a conflict when a controller, such as cert-manager on its ClusterIssuer, updates an object's status while the removal runs.

#### One component catalog

The components page shows one catalog. Each card shows the installed version, the update Zeabur Catalog tests and the action it needs: **Install**, **Update to**, **Apply changes** or **Manage**. A line above the cards counts the components that need something, and the **Needs attention** filter shows only those, failing ones first.

#### Export databases with any name and password

Exporting a MySQL or MariaDB database whose name contains a space or a wildcard, or starts with a dash, now works. A password with a double quote or a backslash no longer breaks the export of MySQL, MariaDB and MongoDB databases.

#### New databases with two or more replicas go on a local disk

A Longhorn storage class with one replica and `dataLocality: strict-local`, such as Longhorn's `longhorn-local`, now shows as **Local disk**, and a volume on it shows the node it is kept on.

When you create a database with two or more replicas, the form picks a local disk: `longhorn-local` when the cluster has Longhorn, else `local-path` on K3s. The database already copies its data to its other replicas, so Longhorn no longer copies each write to other nodes again. A database with one replica keeps the cluster's default storage class. You can still pick another class. Databases that already exist keep their storage class.

#### Every change in a plan shows what the server would store

A plan now sends every write to Kubernetes as a dry run before it shows the change, and shows the object as the server answers it: its defaults, such as the rolling update settings of a Deployment, come from the cluster and not from Zeabur. A YAML edit of a Secret sends the values typed as `stringData`, and changes only what the edit changed, after a check that each metadata field it changes, such as the labels, annotations or finalizers, is still as read.

#### Each connection reason shows once

On the architecture page, a connection whose variable is set in several containers named that variable once for each container. Each reason now shows once.

#### Generated passwords are made when the plan is applied

The restic password of a volume backup and the passwords of a new or restored database are no longer in the plan: Zeabur makes them when the plan is applied. In the API, a planned write's `fill` is now `fills`, a list.

#### Image inspection checks deploy rights and keeps redirects on HTTPS

Reading an image's ports in the deploy form now needs the right to create Deployments in the project; without it the answer is `403` and Zeabur does not contact the registry. A registry served over HTTPS can no longer redirect the read to plain HTTP. The install guide now names the link-local ranges that Zeabur never connects to.

#### Attribute an Ingress TLS Secret to its workloads

The project sidebar no longer lists the TLS Secret of an Ingress (`spec.tls[].secretName`) as unused. The Secret now belongs to the workloads the Ingress routes to, as the Ingress does.

#### Fence the log store from project replicas

Zeabur in the cluster now reads the log store at its Service address, after checking that the person may `get` its `services/proxy`, as it does for the metrics store. Zeabur no longer adds its own NetworkPolicy for Zeabur Proxy to VictoriaLogs.

The cluster page now suggests a NetworkPolicy for the VictoriaLogs store from Zeabur Catalog. It lets in only the collector, vmagent, Zeabur and Zeabur Proxy. Zeabur on your computer still reads through the service proxy, so it shows log history only when the store runs on the node that runs kube-apiserver.

#### Longhorn volume health

A volume on Longhorn shows how many copies of its data are usable, next to its storage class. When Longhorn reports a volume as degraded or faulted, the service that mounts it shows a gap that opens its **Storage** tab. You see these details only if you may read `longhorn-system`; without that right the volume shows as before, with no error.

#### Field ownership comes from the server's dry run

A plan now learns which fields a change takes from Helm, Argo CD, Flux or another manager from the server's dry run, not from Zeabur's guess. The server names the fields each manager loses, so list entries whose key the server filled, such as a container port's `protocol`, are found too. A change that takes a field Helm, Argo CD or Flux owns is still refused, and the plan still names any other manager whose field it takes.

#### Fence the metrics store from project replicas

Zeabur in the cluster now reads the default metrics store at its Service address, after checking that the person may `get` its `services/proxy`. The same people can read usage history, disk use and the store's state in Settings as before.

The cluster page now suggests a NetworkPolicy for the VictoriaMetrics store from Zeabur Catalog. It lets in only vmagent, vmalert, Zeabur and Zeabur Proxy, so replicas in projects can no longer query every project's metrics. Zeabur on your computer still reads through the service proxy, so it shows usage history only when the store runs on the node that runs kube-apiserver.

#### Objects that own or are owned by a service's objects go with the service

An object that owns an object a service uses, such as an External Secrets `ExternalSecret` that writes a Secret the service reads, now goes with that service instead of Other resources. So does an object owned by an object of the service, such as a K8up `Restore` owned by the service's claim.

A restore Zeabur creates is now owned by the claim it restores, so it goes with the claim and Kubernetes deletes it with the claim.

#### Pod Security warnings come from Kubernetes

Project namespaces now warn at the Pod Security `restricted` level, and the plan shows the warning Kubernetes returns for a service that does not meet it. Zeabur no longer works out a Pod Security level for each service itself, and the service list no longer shows one. A project without the warn label shows a suggestion on its page that adds it.

#### New PostgreSQL databases come from Zeabur Catalog

New → Database and Docker Compose create a PostgreSQL database from Zeabur Catalog's `postgresql` template. Its image follows the image catalog of the CloudNativePG component, so a component update moves it to the new image. The form offers the versions and member counts the template allows.

When a component update changes the image catalog, the plan lists the databases that restart and marks those with one member, which stop for a short time. Existing databases keep their image and do not restart. The size presets of PostgreSQL now set a CPU limit, so the settings page shows the size of an existing database as custom until a preset is picked.

A component installed before the catalog added an inline step, such as CloudNativePG's image catalog, now shows that step as not started. Until its changes are applied, New → Database and Docker Compose do not offer PostgreSQL to people who can read the cluster's components, and say why.

#### A change the cluster refuses stops at the plan

When Kubernetes refuses the dry run of a change, the plan shows why and offers no apply. A refusal for a missing right names that right, such as a `get` when you may change an object but not read it. A refusal from an admission webhook names the webhook. A name that is already taken, for a new object, route or volume claim, is now answered by Kubernetes itself, in the same way for objects written as YAML.

#### Review changes opens after the repository address is read

In "Deploy from Git" and a service's Settings → Build, clicking Review changes while Zeabur is still checking the address now opens the plan once the check answers. Before, the click did nothing.

#### Secret key changes show what the server would store

A change to one key of a Secret now shows the Secret as Kubernetes would store it, taken from a dry run of the write, and never shows a value. The write fails if the Secret changed after the plan, so it no longer overwrites another change. To edit keys, a person now needs `get` on the Secret.

#### Build with serde 1.0.228

serde 1.0.229 was yanked. Zeabur OSS and Zeabur Desktop now build with serde 1.0.228.

#### Stricter plan scope, API headers and GitHub App redirect

A project's apply takes a cluster-scoped write only when it is the project's own Namespace. Every `/api` answer carries `X-Content-Type-Options: nosniff`. Creating a GitHub App sends you back only to Zeabur's own origin, the same scheme, host and port as the public URL. The agent skill tells the agent never to print a Secret's values.

#### A StatefulSet or DaemonSet with a pod not ready for 10 minutes fails; deploy notifications removed

A StatefulSet or DaemonSet whose pod has not been ready for 10 minutes now fails on the status light as **Not ready for over 10 minutes**, whether an update is under way or not. The rollout panel says the same, and offers **Roll back** when there is an earlier release. Zeabur does not roll back on its own. A Deployment still shows **Rollout stuck** once it passes `progressDeadlineSeconds`.

The **Deploy failed** and **Deploy succeeded** notification events are removed. The status light and the **Crash loop** notification cover a stalled rollout. A channel saved with these events keeps its other events, and drops the removed ones the next time you save it. You do not need to do anything.

#### Zeabur keeps its domain when an HTTPRoute serves it

With `httpRoute.enabled` and no Ingress, the `zeabur-system-hosts` policy found no domain of Zeabur OSS to keep, so a project's route could use it. The policy now also reads the HTTPRoutes of Zeabur's namespace. A project's Ingress can no longer set `spec.defaultBackend`, which takes every domain that no rule names.

#### The template form shows inputs in the groups the template gives

The "App template" form shows the domain first, then the inputs without a group, then each group the template lists, such as Ghost's email settings, under its title and description. Required inputs come first in each block.

#### Terminals close when the session ends

An open terminal now closes when the session ends because of the idle or absolute limit or a refused renewal, not only at sign-out.

#### Skills for agents that run Zeabur OSS

`npx skills add zeabur-oss/zeabur` installs two skills into Claude Code, Codex or another agent: `zeabur-install` installs Zeabur OSS by following its docs, and `zeabur` deploys and changes things with `zeaburctl templates export` and server-side `kubectl apply`, showing you `kubectl diff` first.

#### The web interface has a favicon and a title for each page

The browser tab of the web interface now shows the Zeabur mark. Each page sets the tab's title to where you are, most specific first, in your language: the project, a service in a project, Settings, or a page of the Cluster, each followed by Zeabur.

#### The account menu shows your display name

The account menu shows the display name from Zeabur Identity. Without one, it shows your user name without `zeabur:`. Other user names show in full: the browser no longer cuts them at the last `:`.

Zeabur now installs Zeabur Identity v0.3.9, whose access tokens carry the display name. A new install maps it into the cluster's user `extra`. On an existing cluster, run `zeabur-identityctl kube-config` again and install its output, as in the install guide; until then, the menu shows the user name.

#### Diff colours follow a sideways scroll

In a YAML diff, the red and green background of a changed line stopped at the edge of the box when the diff was scrolled sideways, which on a phone cut most lines. The background now spans the whole line. Highlighted lines in a YAML block are fixed the same way.

#### Apply one link rule when packing a folder

`zeaburctl up` now skips a symbolic link that goes up (`..`) after a folder name, or that has an empty target, as Builder does.

## 0.3.8 (2026-12-08)

### Features

#### The Deployments tab lists your releases

The Deployments tab shows one row per release, the running one first, with its image, when it started, who started it and its pods. Roll back from any older release. Below the releases, **Recent activity** counts the warnings, crashed containers and object writes that the cluster still keeps for the service; open it to see them, newest first. The Events view still has the raw events. A service with no saved release says so, instead of "No deployments yet".

#### A service's Overview tells you when a domain is the problem

A running service no longer shows a green "Ready" when one of its domains isn't set up, points to another server or can't be reached: the status names that domain. Each domain and the private address get one line with their state inside the status card; the DNS record to add is on the Networking tab. The Connections card lists only the services this one connects to. Recent warnings that no cause explains are now one line that leads to Deployments, in place of a card.

#### Passwords and allowed IPs are set per Ingress

On the Networking tab, **Password and allowed IPs** under the domains lists each Ingress that Traefik serves. Ask visitors for a password or let in only some IP addresses there, and it covers every domain of that Ingress; the row shows which is on. A domain's own panel now only sets its redirect, and the old IP limits section is gone. To limit where a service can connect, use **Add rule** under **Connection rules**; the **Outgoing** row shows the limit with **Edit**. When an allow list can't be read, the panel shows the error and leaves the list as it is.

#### Each node is a card

The cluster page shows each node as a card with CPU, memory, disk and replicas. A one-node cluster gets one wide card under the four totals, with the four bars in a row. Memory is one bar split into system, Zeabur components, services and free; point at it, or tap it on a phone, to see each part's size. The percentage, the bar and the reserve mark all count against the node's allocatable memory, so the bar fills as far as the percentage says.

#### Fewer labels in the component catalog

**Cluster** → **Components** filters by **All** or **Installed**. The **Recommended** and **Optional** labels are gone, because the catalog no longer sets them. When a capability has no component yet, Zeabur offers the first one, by id, that runs on your cluster's distribution and Kubernetes version. `zeaburctl doctor` no longer warns about missing components; it still reports installed ones that are older than their tested version.

#### A component plan shows fields that another tool changed

When kubectl or another tool has changed a field that Zeabur OSS writes, the install plan lists the field, the tool that set it, its value now and the value Zeabur OSS will write, before anything is written. The install waits at that step until you choose **Take over fields**, and the write then replaces those values. When Flux or Argo CD owns the field, the plan warns that Flux or Argo CD will write its own value back. This replaces the two kubectl commands the plan used to show for an edited HelmChart.

#### Most reviews no longer expire

The review of a change no longer runs out after ten minutes, and its dialog no longer counts down. This covers project changes; notifications, backups and restores, S3 destinations, the GitHub App and node maintenance; invitations, access changes, member removal and API tokens; and opening or removing a node shell. Apply now writes exactly what the plan showed, after Zeabur OSS checks that each write is one that change makes. For a project change it also checks that each write stays in the project and dry-runs it; writes inside a new namespace are dry-run once the namespace exists. Node shell writes are made as you. Only a plan with sealed values still expires after ten minutes: a new backup key, or a new GitHub App's private key and webhook secret. Keys copied from an S3 destination are read when you apply, so they are always the destination's current keys.

- If the response to a write is lost, the error marks that write as unknown instead of guessing whether it was written.
- Deleting a project is refused when the project has a database that the plan did not show.
- An invitation's link is made when you plan the invitation, and the page shows it after apply.
- The cluster kubectl terminal opens without a plan token: apply checks that you're a cluster administrator, works out the tools pod again, and starts it or uses the one that still runs.

#### Template passwords and keys are made on the server

Deploying a template no longer makes its passwords and keys in your browser. The plan shows the Secret that holds them, with a stand-in for each value, and Zeabur OSS makes new values when you apply.

#### Your account and preferences on one Settings page

**Settings** now holds only your own things: your username and groups, the projects you can open, your language and theme, and a link to Zeabur Identity to manage your sign-in methods. `/account` redirects to `/settings`. Use **Time zone** to choose whether times show in this device's time zone or in UTC, as `kubectl` and most logs print them. With Zeabur Identity, **Connect from a terminal** gives a prompt to paste into a coding agent, which writes a kubeconfig for your own account, for `kubectl`, `zeaburctl ui` and `zeaburctl up`.

The cluster's name, sign-in and metrics store move to **Cluster** → **Settings**, a tab that only people allowed to change them see. The account menu shows the Zeabur version and the Zeabur Catalog commit.

#### Project Settings is grouped by object

Like a service's Settings, Project Settings has a section nav at the top, with one link per part. **Namespace** holds the details, the namespace and members; **Services** holds shared variables, build limits and batch actions; then come **Network**, **Backups** and **Notifications**. The danger zone stays last.

#### Other resources show the columns `kubectl get` prints

On the Objects page, Other resources lists the objects that belong to no service, database or disk, one table per kind. Each table has the columns its CRD declares, with the values kube-apiserver computes for `kubectl get`; a CRD with no printer columns shows the name and age. A dot shows each object's state.

#### A file mounted with `subPath` opens in the Files tab

A ConfigMap key mounted as a single file with `subPath`, such as `/etc/nginx/nginx.conf`, now opens on the Files tab with its text and the button that edits the ConfigMap. Before, it showed a "not a folder" error.

### Fixes

- **Folder uploads work again** on clusters with Zeabur Builder. zot's NetworkPolicy now lets Zeabur push the folder and read built images (Zeabur Catalog v0.7.3).
- **Velero installs without S3 settings.** It needs no bucket, S3 URL or credentials file; pick a destination on **Cluster** → **Backups** after the install. Velero moves to 1.19 (Zeabur Catalog v0.7.2).
- **CrowdSec never bans 100.64.0.0/10**, the shared address space that Tailscale and source NAT use (Zeabur Catalog v0.7.2).
- **The first page after an upgrade loads sooner.** The in-cluster server reads the Zeabur Catalog as soon as it starts, so the page no longer waits for the whole catalog to download.
- **Nodes no longer counts every pod as movable** when you may not list PersistentVolumes. Before, every pod counted as movable and none as pinned. Now it leaves out the movable, leaving and pinned counts, and names `persistentvolumes` among the resources it could not read.
- **The component dialog shows each release's values once.** **Values** lists only Secret keys, and is left out when the component has none; the HelmChartConfig step shows each release's values.
- **Every Kubernetes quantity reads the same everywhere**: the interface uses one parser for them. Storage and volume sizes accept every quantity form that Kubernetes accepts, such as `5G` and `1e9`.
- **A result whose input could not be read shows as unknown**, with the failed read as the reason, never as "none" or "ok". This covers results such as a backup target's state and the Backups verdict.
- The zh-TW and zh-CN warning about skipped cleanup uses everyday words.
- Zeabur Catalog v0.7.4.
- serde_json 1.0.157, which fixes RUSTSEC-2026-0649.

### API changes

These change the HTTP API. The web interface in this release already uses them.

- **Apply takes the reviewed writes, not a token.**
  - `POST /api/v1/projects/{project}/apply` takes `changes` and `writes`. The plan answer has no `token` or `expiresAt`. Each applied write reports its `uid` and `generation` with its `resourceVersion`. A project deletion gets `409` when the project has a database the plan did not show.
  - The apply endpoints of notifications, backups and restores, S3 destinations and node maintenance take `request` and `writes`. The GitHub App apply takes only `writes`. Their plan answers have `writes` in the shape of a project plan, and `expiresAt` only when they carry sealed values.
  - `POST /api/v1/members/apply` takes `change` and `writes`. The plan answer has `writes` in the shape of a project plan, and `link` for an invitation, and its `Invitation` write holds only the link's hash. A new or renewed API token's `TokenRequest` is the last write, and apply issues a token only for that write. The apply answer has no `link`.
  - `POST /api/v1/cluster/node-shells/apply` takes `writes`. `POST /api/v1/cluster/tools/apply` takes no body. Neither plan answer has `token` or `expiresAt`, and their `writes` have the shape of the other cluster plans.
  - In the cluster and member applies, a write that the change does not make gets `400` before anything is written. In the member apply, a write to an object that changed after the plan gets `409`.
  - kube-apiserver names a new tools pod: the plan shows its name prefix, and the apply answer gives the full name. The `toolsPod` warning has no `pod` field.
- **Taking over fields.** `POST /api/v1/cluster/components/{id}/plan` and `apply` take `takeOver`. Each write in the plan has `conflicts` and `takeOver`, and the `edited` warning is gone. A plan's field owners have `reappliers`: the tools that write the field again (Helm, Argo CD, Flux or kubectl).
- **Readiness from kstatus.**
  - A workload sends kstatus `readiness` and its `status.conditions` as the controller writes them, instead of `phase`. A placed object and an other resource send `readiness` instead of `state`. A placed root, a tab and an other resource send `health` for the status dot.
  - A database and an object storage send `status` (health and word, as a service does) instead of `state`, `conditions` as the operator writes them, and `readiness` by the kstatus generic rule when the operator writes conditions: CloudNativePG, MariaDB Operator, MOCO and SeaweedFS do; Dragonfly and the MongoDB operators write only a phase, so they send none.
  - A cert-manager issuer, a domain's certificate, a Zeabur Builder build and builder, a node and the Reloader Deployment send kstatus `readiness` and `conditions` as their controller writes them, instead of their own readiness fields. An issuer, a certificate, the builder and Reloader also send `health` for the status dot.
  - An object storage bucket sends `health` for its status dot, so the page no longer works it out from the phase. A phase the operator does not write today shows as idle, with the phase as written next to it.
  - A Velero location sends `phase` as Velero writes it, `Available` or `Unavailable`, and no `phase` before Velero checks it.
- **One refusal code for what an HTTPRoute cannot carry.** A chosen certificate, basic auth, error pages or an address limit on a domain served by a Gateway API `HTTPRoute` is refused with `feature_unsupported`. It replaces `parent_with_certificate`, `certificate_needs_ingress`, `basic_auth_needs_ingress`, `error_pages_need_ingress` and `ip_allow_needs_ingress`.
- **Kubernetes shapes.**
  - Every reference to a Kubernetes object is a core/v1 `ObjectReference`. The Objects route, a `delete` change and an `edit` change take the kind as well as the plural. Evidence carries the value read beside its reference, and a diagnosis's fault names its `layer`.
  - Amounts of CPU, memory and pods are a core/v1 `ResourceList`, a map of quantity strings, everywhere: node capacity, requests, limits and usage, namespace usage, template requests and container resources. A node's capacity and allocatable list every resource the kubelet reports.
  - A list you may not read, an API the cluster does not serve, and an object that does not match its definition are a Kubernetes `Status` in `errors`, with its `reason` (`Forbidden`, `NotFound`, `Invalid`) and, for a field, the `field` that does not read. Rights such as "may change" have the shape of a `SubjectAccessReview` status: `allowed`, `denied`, `reason`.
  - A container lists which of its mount points are files.
- **Generated secrets.** A `create` change of a Secret takes `generate`: the `stringData` keys that apply fills with random bytes (`bytes` 12 to 64, `encoding` `base64url` or `hex`). The plan object has `fill` of type `random`. The `template` change creates the Secrets of the template's generated inputs, so a request no longer sends them as `create` changes.
- **New endpoints.**
  - `GET /api/v1/git/repository?url=…` reads a repository address as Zeabur Builder does: its host and path, the SSH host of a deploy key, whether Zeabur pins that host's keys, the `ssh-keyscan` command, the page where GitHub or GitLab takes a deploy key, and the user name for an access token. It answers `422` for an address Zeabur Builder does not take.
  - `GET /api/v1/service-sizes` gives what each instance of a small, medium or large service reserves and may use, from the same values the plan writes.
  - `POST /api/v1/projects/{project}/shared-variables/plan` (`planSharedVariables`) takes `{name, kind, values}`, where `kind` is `ConfigMap` or `Secret`, and returns a `Draft` that creates the object with the `zeabur.com/shared-variables` label. A Secret keeps the values in `stringData`. The web interface no longer sets this label itself.
  - `POST /api/v1/projects/{project}/volumes/{claim}/restores/plan` takes a snapshot and where it goes, a new claim or the claim itself, and returns the changes to plan. A new claim copies the access modes, storage class, volume mode and size of the restored claim. A claim with a `schedule` can now be restored.
- **Removed.** `getVolumeRestores` no longer returns `template`. The OpenAPI document no longer has the `GitRepositoryHost`, `GitRepositoryPathSegment`, `GitUrlScheme` and `PinnedGitHost` schemas.

## 0.3.7 (2026-12-06)

### Features

#### Choose what goes when you delete a service

When you delete a service, the plan offers every Kubernetes Service, route, ConfigMap, Secret and volume that only this service uses, whatever created it: the service form, a template or `kubectl`. Before, Zeabur offered only the objects that carried the service's label or a name that Zeabur gives, and kept the others with the warning that the service did not create them.

Select which objects to delete with the service. The objects Zeabur made for the service are selected; volumes, which hold data, and objects Zeabur did not make are not, as something Zeabur cannot see, such as an app that reads them through the Kubernetes API, may still use them. An object that another service or any other pod uses stays: a pod made with `kubectl run`, or an old pod of another service's rollout. A pod counts as the deleted service's only when its owner chain (Pod → ReplicaSet → Deployment, or Pod → StatefulSet, DaemonSet or Job) leads to it. Objects that Helm, Argo CD, Flux or another object owns stay as before.

In the API, a `delete` change with `owned` takes a `with` list that names the objects to delete. Without `with`, the plan deletes the offered objects Zeabur made, except PersistentVolumeClaims. An offered object that is not selected stays, with the reason `notSelected`. A selected certificate Secret of an Ingress that stays stays too, with the reason `usedByRoute`. If you may not list the project's pods or workloads, a `delete` with `owned` of a workload is refused: Zeabur cannot tell what else uses its objects. A `shared` warning names the pods of no workload that use the object in `pods`. The reason `notMade` is gone.

### Fixes

#### A build whose build engine did not start says so

When Zeabur Builder fails a run because buildkitd never started (reason `BuildkitdNotStarted`, Zeabur Builder v0.3.3 or later), the builds page says that the build engine did not start and that building again will not help yet, and opens the run's details, which give the cause. It used to say that the build was interrupted and to build again.

#### The chart can install helm-controller

Clusters other than K3s and RKE2, such as KubeSolo, EKS, GKE, AKS and kind, run no helm-controller, so Zeabur could not install components there. Install the chart with `--set helmController.enabled=true` on such a cluster, and the chart installs helm-controller in its namespace. It watches `kube-system`, as K3s's own does. The install docs say which clusters set the value.

#### The chart installs Zeabur Identity v0.3.8

The chart installed Zeabur Identity v0.3.3, an older release than the one Zeabur was tested with. It now installs v0.3.8. Run `helm upgrade` to move Zeabur Identity to it.

#### A PostgreSQL database with no status yet shows as starting

Zeabur now reads CloudNativePG's clusters, scheduled backups and backups, and the Barman Cloud plugin's object stores, through small types that are checked against the CRDs. A PostgreSQL database with no status yet, or with no `Ready` condition yet, shows as starting, not unknown. A backup with no status yet shows as running.

A cluster that does not read shows as one row that says why, and the other databases still show. A backup or schedule that does not read stays as a row that says why. An object store that does not read is named, and the backups of its database are shown as unknown; before, it made the whole database fail to read.

#### Backups of a database to an S3 destination save again

Saving a database's backups with an S3 destination failed with "The keys of an S3 destination go into a Secret given by its name, type and stringData only." Zeabur refused the label that marks the keys' Secret as the database's. It now keeps the label, so the backups save, and deleting the database also deletes that Secret.

#### Connect to a database from your computer with kubectl

- **Connect from outside the cluster** on a database page now shows the `kubectl port-forward` and `kubectl get secret` commands with the database's own namespace, Service, Secret and key, and the connection string on `127.0.0.1`. They work in PowerShell, zsh and bash, so you can open the database in TablePlus or DBeaver from Windows too.
- `zeaburctl connect` is removed. Use `kubectl -n <project> port-forward svc/<service> <local port>:<port>`, as the database page shows. [Connect from your computer or CI](https://oss.zeabur.com/docs/zeabur/deploy/from-outside) has the steps.

#### Zeabur Desktop's text reads like a desktop app in all three languages

- Progress, error and status lines in Zeabur Desktop use the phrasing of desktop apps in each language. In Traditional Chinese, 「正在找 aws…」 now reads 「正在尋找 aws…」.
- When Zeabur can't find the exec plugin a context names, the context says "Can't find aws" instead of "aws isn't installed": the plugin may be installed where Zeabur does not look.
- The shell notice says that reading the shell's environment variables failed or took more than 10 seconds.
- Errors no longer start with the app's name: "Couldn't open dev" instead of "Zeabur can't open dev".
- In Chinese, a context, cluster or file name written in Chinese no longer gets a space before it.
- Simplified Chinese uses “重试” for "Try again", as macOS does.

#### A HelmChart edited with kubectl shows the HelmChartConfig to write

When someone changes the values of a component's `HelmChart` with `kubectl`, Zeabur's next write of it fails. The plan now marks that step as failed and shows two commands: one keeps the change in `spec.values` of the `HelmChartConfig` with the chart's name, and one gives the `HelmChart` back to Zeabur. The card of a component Zeabur installed, `zeaburctl components --help` and the docs say where to change a component's values.

#### The first S3 destination saves on a cluster without its namespace

Saving the first S3 destination failed with "zeabur-s3-destinations doesn't exist." because Zeabur tested the ConfigMap and Secret before the namespace that the same plan creates. Zeabur now creates the namespace first, then tests and writes the destination.

#### Gateways and GatewayClasses are read against their CRDs

Zeabur reads the Gateway API `Gateway` and `GatewayClass` through types that a test checks against the CRDs the catalogue installs, in place of the generated types of the `gateway-api` crate. A Gateway listener that chooses namespaces in a way a later Gateway API release adds no longer hides the Gateway's other listeners when you attach a route: that listener accepts no route, and the others still show.

#### ClusterIssuers and HTTPRoutes are read against their CRDs

Zeabur reads cert-manager's `ClusterIssuer` and the Gateway API `HTTPRoute` through types that a test checks against the CRDs the catalogue installs. A `ClusterIssuer` that does not read no longer stops the cluster page from listing the other issuers: it shows with what could not be read. An issuer with no status yet shows as not reported. A route whose spec or status does not read names that part as a gap, and the other part still reads.

#### A MariaDB server with no status yet shows as starting

Zeabur now reads mariadb-operator's servers and backups, and MOCO's MySQL clusters and backup policies, through small types that are checked against the CRDs. A MariaDB server with no status yet, or with no `Ready` condition yet, shows as starting, not unknown.

A server or cluster that does not read shows as one row that says why, and the other databases still show. A backup or backup policy that does not read is named, and the backups of its database are shown as unknown. The backup Jobs of a MariaDB backup that does not read still show.

#### A component's namespace gets the Pod Security level it declares

Zeabur sets a component's namespace to the Pod Security level the component declares. Before, Zeabur kept a namespace's level when it was looser. Now Zeabur keeps the current level only when Pods in the namespace break the declared level, and the plan shows the Pods that break it.

#### The Nodes page splits each node's memory by who uses it

With metrics-server installed, each node on **Cluster** → **Nodes** shows its memory in four parts: the system, Zeabur components, services and free. Below the split, a line says how much memory the node's replicas reserve of its allocatable memory, and **Out of memory** shows there when the kubelet reports memory pressure.

#### The project page shows each problem once

Needs attention lists every problem of the project, failing backups included, and the other parts of the page no longer repeat them. Activity shows changes only. Alerts, domains, storage, object storage and backups are one Resources summary: each line gives its count and what is wrong, and opens its full list.

A backup tool's schedule and its runs, such as a K8up `Schedule` and the `Backup` and `Prune` it makes, no longer show as services. A backup run's page lists the Job it created. Object stores are listed under Services, with the databases.

#### A public port says how to connect when no load balancer gives an address

A public port now always has a node port (`allocateLoadBalancerNodePorts: true`). On a cluster with no load balancer, such as kubeadm without MetalLB, the Networking tab says so next to the waiting port and points to the node addresses, which the cluster numbered, instead of only waiting.

#### Reserved amounts suggested from measured use

When the cluster has the Vertical Pod Autoscaler component, each new service gets a `VerticalPodAutoscaler` that only measures it (`updateMode: Off`), and deleting the service with what it made deletes it. A service's Settings show the CPU and memory the recommender suggests reserving, with a button that puts them in the draft; nothing changes a running service by itself. A service made before the component has a button that starts measuring it.

#### New services request 20m CPU

The Small size, which new services get by default, and the resources fix for a container that sets none now request 20m CPU instead of 100m. No CPU limit is set, so a service can still use idle CPU; a node now has room for more small services. Memory is unchanged.

#### Zeabur's web interface reads like a localized product in all three languages

- Progress, error and status lines use the phrasing of a localized product in each language. In Traditional Chinese, 「正在找…」 now reads 「正在尋找…」, and errors start with 「無法…」 or 「找不到…」.
- Chinese text uses 此 in place of 這個／这个, 你 throughout, full-width punctuation, and 「」 quotes in Traditional Chinese and “” quotes in Simplified Chinese.
- Titles, buttons and labels no longer end with a period.
- Terms follow the glossary in every screen: a Pod is a 副本 in Chinese and a replica in English, and a Secret is a 機密變數／机密变量.
- English errors say "Couldn't …" for a failed attempt, and a backup object that can't be read now says so instead of "doesn't match its definition".
- In Traditional Chinese, connecting a database to a service is 「連結」, and the problem panel is titled 「問題診斷」.

#### Chinese text uses 「；」 and 「它」 the way Chinese does

The zh-TW and zh-CN docs and interface used 「；」 to join a sentence to a remark about it, and 「它」 or 「它的」 where English says "it" or "its", so a reader could not always tell what 「它」 meant. Those sentences now end with 。, join with ， and 但／則／而, drop the pronoun when the subject is the same, or name the thing. 「；」 stays where it separates two parallel parts.

## 0.3.6 (2026-12-06)

### Breaking Changes

#### Read Zeabur Catalog v2 and keep your component values in the HelmChartConfig

Zeabur reads the catalog from `https://oss-catalog.zeabur.com/v2/`. If you set `catalog.url` in the chart's values, change `/v1/` to `/v2/`.

The values you set for a component's chart go into `spec.values` of the HelmChartConfig with the chart's name, under the field manager `zeabur-settings`. The HelmChart holds the catalog's values. Zeabur no longer writes the `catalog.zeabur.com/inputs` annotation; the first plan after the upgrade moves the values in that annotation to the HelmChartConfig. A value that you set with `kubectl` in `spec.values` stays when Zeabur applies the component again. When you save a key in the form that you also set with `kubectl`, the form's value replaces it. When you remove a key in the form, only that key goes.

Installing a component that takes values needs helm-controller v0.16.27 or later (K3s or RKE2 1.33 or later). On an older cluster, the plan tells you to upgrade.

Zeabur compares the architectures of a template or component with the `kubernetes.io/arch` labels of the nodes. If no node matches, the plan is refused. If only some nodes match, the plan shows a warning.

`zeaburctl components export` no longer takes `--profile`. The catalog has one set of values for each component.

### Features

#### Offer PostgreSQL 19 for new databases

The new-database form offers PostgreSQL 19 next to 18, 17 and 16. PostgreSQL 18 stays the default. A Docker Compose service on `postgres:19` keeps version 19 when you import it.

#### Show the template's setup guide in the deploy form

The app template form folds the template's README under **Setup guide**, in the interface language, or in English when the template has no translation. A catalog release without READMEs keeps the link to the guide's page.

### Fixes

#### Each backed-up object shows one state on every screen

A project's backups now give each volume, database cluster and namespace one state (ok, failing, waiting for its first backup, no schedule, or unknown) and its own last ten backups, newest first. A volume's card lists only its own backups, with the schedule, the backup tool and the keys behind "Backup settings". When the project's Velero backup also copies the volume, one line says so. A failing backup shows in the project's Needs attention.

The `runs` list of `GET /api/v1/projects/{project}/backups` is gone, and each coverage row now has `state` and `points` in place of `lastRun`.

#### Cluster Backups shows the same state as each project

A storage location on Cluster Backups now follows its newest finished backup. A location that Velero can reach, but whose newest backup failed, says so instead of "Reachable". A new list at the top names every project with a failing or unreadable volume, database or namespace, with the same state the project's own Backups tab shows.

`GET /api/v1/cluster/backups` gives each location a `state` and each backup the `location` it wrote to. `GET /api/v1/cluster/backups/targets` is new.

#### Error messages say whether the cluster or Zeabur failed

When a part of the cluster fails a request, such as an admission webhook with no running pod, the error now says the cluster could not complete the request and asks you to read the details. It no longer says something went wrong in Zeabur. The API returns these errors with the new problem kind `cluster-error` and status `500`.

When Zeabur stops a project deletion because it cannot read a database or one of its backups, the error now says the request conflicts with how things are now. It no longer says the cluster rejected the change.

#### Three interface lines no longer say what is not true

- On the cluster overview, an issuer without ACME solvers, such as a CA issuer, no longer shows "—" before what it can sign.
- The note under node alerts no longer says alerts are kept per project. Node alerts belong to no project.
- The project delete plan points to "Restore deleted project" only when the cluster has a Velero backup of the project. Otherwise it says to restore a database or volume from its S3 backup in a new project, and links to the steps.

#### More data-store images are recognised

Zeabur now recognises more images as data stores, so they get the right icon, the data lane in the architecture view and the public-port warning. The new images include Redis Stack, Dragonfly, TimescaleDB, pgvector, PostGIS, Meilisearch, Qdrant, Redpanda and InfluxDB.

#### A database's Backups tab shows the same state as the project

The Backups tab of a database shows one state and the database's own last backups, the same card a volume has. It reads them from the project's backups, so the tab and Needs attention agree, and the tab no longer says there is no backup yet above a list of backups. This holds for every engine Zeabur backs up, not only PostgreSQL.

The `target` of a database in `GET /api/v1/projects/{project}/backups` has its `engine`, so databases of two engines may share a name. A database of MongoDB, MySQL or MariaDB now has a row with its state and backups too. The rule that a database has no backup schedule is still PostgreSQL's.

#### A database's overview shows its status the way a service's does

- The overview card shows the ready replicas next to the status, such as "Ready 1/1". Open the count to see each replica, which one is the primary, and a link to the replica settings.
- The card says when the database last started, as a service's card does.
- The page header shows the ready count next to the status.
- The interface and the docs call a database's servers replicas everywhere. "Instances" is gone.

#### Databases are listed with the services

The project sidebar now lists databases together with the services, with a database icon, in the group their `zeabur.com/group` or `app.kubernetes.io/part-of` label names. The separate Databases section is gone.

The projects list now counts databases in a project's services and health, so a project with only a database no longer says it has no services. The API gives each database its `group`.

#### A field Zeabur cannot read names its apiVersion

When Zeabur cannot use a field of an operator's object, the message now names the `apiVersion` it read the object as, such as `postgresql.cnpg.io/v1`, in place of an operator release. The release was typed by hand and could differ from the one the catalog installs.

#### Services group by app.kubernetes.io/part-of, and the sidebar has no role sections

A workload with no `zeabur.com/group` label is now in the group its `app.kubernetes.io/part-of` label names, so the services of a Helm chart that sets `part-of` are listed together. An empty `zeabur.com/group` label keeps a workload in no group. When you move such a workload to **Ungrouped**, Zeabur sets that empty label. When you move it back to the group `part-of` names, Zeabur removes the label, so the workload follows the chart again.

The project sidebar no longer sorts services into role sections such as **Web** and **Data**. With no groups, it lists all services in one list. Each service still shows its role icon.

#### Home shows your projects sooner

Home now shows the projects as soon as they are read. The problems section now comes after the projects, and it and the warnings load in their own place, so a slow read no longer holds back the whole page or moves the projects.

#### Log history works without Zeabur Proxy

When Zeabur has no Zeabur Proxy, such as in Zeabur Desktop and `zeaburctl ui`, the Logs tab now reads log history from the cluster's VictoriaLogs through the Kubernetes API as you. This needs `get` on `services/proxy` for the log store's Service, which is the right to read every project's logs, and the page names it when it is missing. The log store is `observability/vlsingle-victoria-logs:9428` unless you set `--logs-service` (`ZEABUR_LOGS_SERVICE`, or `logsStore.service` in the Helm chart).

#### A component input can take a map, such as Zeabur Builder's agent sign-in

An input whose catalog default or test value is a map asks for its value as YAML in the install dialog, with the catalog's description below it. The value goes to its path in the chart's values as one object, and the component's settings show it again. Plan and apply refuse a value that is not a map, and name the input. The API has the input kind `map`, and an input value can be an object.

Zeabur now reads Zeabur Catalog v0.6.6, which has map input values and says where the objects of a component belong.

#### system-upgrade-controller, Falco and notification channels are read through typed kinds

Zeabur now reads system-upgrade-controller plans, Falco's policy reports and VictoriaMetrics `VMAlertmanagerConfig` objects through small types that are checked against the CRDs of the releases the catalogue installs, as it does for Zeabur Builder. A plan that does not read is left out of the upgrade assessment and shown as unreadable, a report that does not read is named in `unread` and the other reports still show, and a notification channel that does not read is named in the new `unread` of the notification channels. Before, a single such object made the whole answer fail or was read with default values. The notification pages list those channels and no longer show a healthy verdict while one cannot be read.

#### Network policy answers use namespace labels and ports

When you check which services can reach each other, Zeabur now reads the labels of the namespaces you can list, so a policy that admits a namespace by any label gives a clear answer. It also follows each Service port to the port the pod receives, and checks named ports, port ranges and protocols. Before, both cases showed "limited". A namespace you cannot list, or a service no Kubernetes Service selects, still shows "limited".

#### The project overview counts databases as services

The services table on a project's overview now lists the project's databases with the services, with their state, ready members and restarts, and sorts and filters them together. The service count and the health badge include them, so the overview, the sidebar and the projects list give the same number. The separate Databases panel is gone; New → Database still creates one. A project with only a database no longer shows the first-steps page.

#### A component offers an update when Zeabur changes what it adds to it

When you install VictoriaMetrics or VictoriaLogs, Zeabur also adds objects of its own: the alert rules for notifications, and the network policy that lets Zeabur Proxy read logs. Before, a newer Zeabur never wrote these objects again. Now the component shows **Update available** on the Components page, and **Manage** writes the update. The notification rules use the same check.

#### Components added to a chart k3s or RKE2 installs get that chart's full settings

When a component such as CrowdSec adds settings to Traefik that k3s or RKE2 installed, Zeabur now also writes Traefik's own catalog settings, as it does for a Traefik it installed. Before, only the added settings were written, so CrowdSec found no access log and detected nothing.

Zeabur does this only when the cluster's chart has the same major version as the catalog's. Otherwise it refuses and says to upgrade the cluster or turn off its packaged chart. k3s 1.36 and older package Traefik charts 39 and 40, and the catalog uses chart 42.

#### Percona MongoDB, MongoDB Community and Dragonfly are read through checked types

Zeabur now reads these three database kinds through small types that are checked against the operator CRDs. A database that does not read shows as one unreadable row, and the other databases still show. A database with no status yet shows as starting.

#### Project pages open faster when Zeabur runs far from the cluster

A project page now waits on fewer kube-apiserver requests one after another: discovery, the controllers of failed Jobs, and the last reads run at the same time.

#### The API says where each object of a project belongs

`GET /api/v1/projects/{project}/placement` puts each object under a service, database or volume and on its Backups, Domains, Scaling, Variables or Runs tab, or in Other resources. Objects of a catalog component's CRDs go where the component declares, such as a mariadb-operator Backup on its MariaDB's Backups tab and a K8up Schedule on each volume it backs up. Only the newest run of a schedule counts toward the state, so an old failed backup no longer keeps a database red.

#### Start the service after a restore opens its plan at once

After you restore a volume in place, "Start the service" on the volume's Settings tab now opens the plan dialog right away. Before, it only added a change to the draft bar, so the click looked like it did nothing. Switching the service to the new volume works the same way.

#### A closed button says which action is missing and whom to ask

- A closed button no longer names a role or a Kubernetes rule. It says which action you may not do, and to ask a project admin or a cluster administrator.
- The YAML view's Edit and Delete follow the object's own access reviews: `GET /api/v1/projects/{project}/objects/{group}/{version}/{resource}/{name}` answers `canEdit` and `canDelete`.
- `GET /api/v1/rights` is removed. Zeabur asks kube-apiserver what you may do and keeps no permission table of its own.

#### One SeaweedFS store that does not read no longer fails a project's object storage

Zeabur now reads the SeaweedFS Operator's stores, buckets, access keys and IAM objects through small types that are checked against the operator CRDs. A store that does not read shows as one row that says why, and the other stores still show. A bucket, access key or IAM object that does not read is named, and what depends on it is left out. Before, one such object made the whole answer fail.

A store with no status yet, or with no `Ready` condition yet, shows as starting, not unknown. A bucket whose reclaim policy is a value Zeabur does not know no longer shows as keeping its contents; whether deleting it deletes them is shown as unknown.

#### API answers say where their time went

Every API answer now carries a `Server-Timing` header: `kube` is the time Zeabur waited on kube-apiserver, with the number of requests it sent, and `total` is the whole answer. The browser's network panel shows them, which makes a slow page easy to explain.

#### A link to a part of Settings opens the page at that part

A link such as `?tab=settings#storage` now opens Settings scrolled to the part it names. Before, the page stayed at the top when the part loaded after the tab opened.

#### One Velero object that does not read no longer fails a project's backups

Zeabur reads Velero's schedules, backups, storage locations, volume backups, restores and download requests through types that list only the fields it uses, checked against the CRDs of the Velero release the catalogue installs. On a project's backups, a Velero schedule or backup that does not read is one row that says why and counts as possibly covering the project and its volumes; the other objects still show. Before, one such object made the whole answer fail. A Velero backup that does not read also counts as a backup a project deletion may lose. Fields of a schedule or storage location that Zeabur does not know stay as they are when Zeabur changes it.

A Velero or K8up backup that its operator has not picked up yet, with no status, now shows as running, not unknown. A Velero download request whose status does not read fails at once with the reason, not after the wait for a signed URL.

#### Backups read Velero where its server runs

Zeabur finds Velero's server Deployment by the labels of the chart or `velero install` and reads Velero in that Deployment's namespace. A Velero you installed yourself in another namespace now shows on the Backups pages. Before, Zeabur picked a namespace from the objects it could list, so a stray location in another namespace could change what the pages showed. When Velero servers run in two namespaces, the Backups page says it cannot tell which one holds the cluster's backups instead of picking one.

## 0.3.5 (2026-12-02)

### Features

#### Browse and change a bucket's files

An object store's page has a **Files** tab for its buckets: open folders, preview text and images, download, upload (larger files in parts), make a folder, rename a file and delete a file or a folder. Zeabur reads and writes through the store's S3 gateway with the store's keys, which stay on the server. Browsing needs the right to read the keys' Secret; changes also need the right to change the bucket. The API has the same operations under `/api/v1/projects/{project}/object-storage/{store}/buckets/{bucket}/`.

#### `zeaburctl` for Windows

Releases have `zeaburctl` for Windows (`zeaburctl-v<version>-windows-amd64.zip`, with `zeaburctl.exe`), beside the Linux and macOS builds. The database page lists the steps to connect from outside the cluster with `zeaburctl connect`.

### Fixes

#### The fresh-plan switch lines up with the auto-deploy switch

On the Builds tab of a service built by the agent, the "Plan again on every build" switch is its own row with the same spacing as "Auto-deploy new builds", and the plan facts no longer sit an extra 16 px below the line above them.

#### Objects a service's workload controls show inside the service

A ConfigMap, Secret, volume claim, Service or Ingress whose owner references lead to a workload now belongs to that workload's service, even when the workload does not reference it. Before, such an object was listed among the project's other resources.

#### Backup rows name their object

Each K8up, Velero and CloudNativePG schedule and backup in the project backups answer, and each Velero schedule, backup and restore in the cluster backups answer, carries `object`: the namespace, API group, version, resource and name of the object it comes from, for the Objects page to open.

#### The server builds the changes of a Build's options

A service's build settings now ask the server for the changes that give its Build a new directory, Dockerfile or variables. The review dialog shows the same changes as before. A request that fails shows its problem under the form.

#### Zeabur reads its components and templates only from Zeabur Catalog's API

Zeabur no longer carries a copy of Zeabur Catalog. The server reads the components, the templates and their measured idle use from the catalog's API together, and keeps what it read in the ConfigMap `zeabur-catalog`, so a restart offers the same templates until the next read. `zeaburctl components export` and `zeaburctl templates export` read the API too. With `templateFetch.enabled=false`, Zeabur offers no templates.

#### CloudNativePG objects are read by their own schemas

Zeabur now reads CloudNativePG clusters, scheduled backups, backups and Barman Cloud object stores with types made from the CRDs of CloudNativePG v1.30.1 and plugin-barman-cloud v0.15.1. An object that does not match its definition, such as a cluster without `spec.instances` or a condition without a reason, shows only its name, labels and annotations, without the details read from its spec or status.

#### A CloudNativePG object that does not match its definition is shown as unreadable

A CloudNativePG cluster that does not match its definition is now listed as unreadable with the reason, instead of as a database with default values. A scheduled backup or backup that does not match stays in the backups list marked unreadable, and counts for no database and no restore. Deleting a project that holds an unreadable database or backup stops with an error naming it, and `zeaburctl connect` refuses an unreadable database.

#### A CloudNativePG field Zeabur cannot read leaves out only what needs it

A CloudNativePG database whose object has a field of another shape than Zeabur expects, such as one a newer operator version changed, now shows the rest of its values. Before, the whole database could not be read. The instance count and the conditions decide the state, and the plugin and store fields decide the backups. When one of them does not read, the database page lists the field and the operator version under "Zeabur cannot tell", and the backups answer lists the same.

#### A component install goes on after its dialog closes

The tab now runs a component install, not its dialog. **Hide** closes the dialog while the install goes on, a line at the bottom of every page shows the step it is on, and clicking it opens the dialog again. Closing or reloading the tab during an install asks first. On **Cluster** → **Backups**, a backup tool with a step not started shows "installation incomplete" instead of installed.

#### Create from YAML lists the documents as you wrote them

The list beside the editor shows the documents in the order you wrote them, with no wait after an edit. The review shows the order Zeabur creates them in.

#### The order of a YAML create comes from the server

The list on the Create page that shows the order objects are created in now asks the server, which uses the rule the plan uses. It looks the same as before.

#### A database's backup list says why a run cannot be read

On a database's Backups tab, a backup run that Zeabur cannot read now shows the reason under its name, as the cluster's backup list does.

#### A database shows even when its backups cannot be read

When you may list a project's databases but not their backups, backup policies or backup Jobs, the databases page now lists the databases and says their backups could not be read. Before, the whole engine showed as refused. Exporting a Dragonfly database now says that Dragonfly has no dump to export, instead of that the database could not be found.

#### A database lists every pod and volume its operator made for it

A database's members are now the pods and volume claims whose owner references lead to the database's object, whatever their labels. Click the instance count on the database's overview to see each pod with its logs and YAML, and the database's volumes. Before, Zeabur found them by each operator's naming convention and missed the ones that did not follow it.

#### A Job that failed hours ago says why

The diagnosis of a failed task now reads the Job's `Failed` condition, what the container printed when it stopped and what the object that runs it (a K8up `Prune`, for example) recorded, before the cluster's events, which the cluster deletes after an hour. Objects shows a condition that is `True` with reason `Failed` as a problem, not as healthy.

#### The Files tab shows a stopped container's mounts

When a container is not running, for example in `CrashLoopBackOff`, the Files tab no longer shows an error. It names the container's state, lists its mounts from the replica spec with each mount's `subPath` key, and opens the ConfigMap or Secret behind a mount, so a broken configuration can be fixed. Browsing files still waits until the container runs. The Files API answers such a container with the reader `notRunning` and its `reason`, and a mount's `part` flag is replaced by its `subPath`.

#### HTTPRoutes are read as the Gateway API standard channel defines them

A route that sets only `useDefaultGateways` and lists no `parentRefs` is now reported as attached to nothing, because that field is part of the experimental channel. Routes are read through the standard-channel types, so a route whose status lacks a field the API requires, such as a condition's `lastTransitionTime`, is not read.

#### The Git forms check the repository URL as you type

The repository URL is checked at once again, with no wait after typing and no blocked Review while it reads.

#### A route with a filter Zeabur does not know no longer refuses the project

An HTTPRoute with a filter or a field outside the standard Gateway API channel now reads, so the project page and its plans work. A route with a field that does not read at all stays on the project page with that field named, and a plan stops only when it could change that route, a hostname, or a Service the route may send to.

#### One K8up object that does not read no longer fails the backups page

Zeabur reads K8up's schedules, backups, restores and snapshots through types that list only the fields it uses, checked against the CRDs of the K8up release the catalogue installs. A schedule or run that does not read is one row that says why and counts as possibly covering every annotated volume; the other objects still show. Before, one such object made the whole backups answer fail. A snapshot or restore that does not read is named on the volume's restore panel, and a snapshot that does not read leaves the backups a project deletion would lose unknown, not none.

#### A K8up schedule that cannot be copied is refused, not run without its backend

When Zeabur builds a K8up Backup or Restore from a Schedule and cannot copy the backend, Pod security context or Pod config, it now names the field and refuses the request. The volume restore shows the problem, and the schedule shows as unreadable with no run-now action. Before, the Backup or Restore was written without the schedule's backend.

#### A slow cluster no longer holds a page open

Every call to kube-apiserver now has a 30-second deadline. A call that passes it answers as a problem that says kube-apiserver did not answer in time, instead of waiting for up to five minutes. Opening a terminal, running a command and following logs are not cut off.

#### A large cluster's pods and events load in full

The 30-second deadline on a cluster call now applies to each page of the cluster-wide pod and event lists, not to the whole list. A large cluster whose pages keep arriving no longer fails the read.

#### Sign in with kubectl after a chart install

The chart now registers `kubectl` with Zeabur Identity, next to `zeabur`: a public client for kubelogin on `http://127.0.0.1:8000/`, so signing in with kubectl works right after `helm install` or `helm upgrade`. A `kubectl` client you registered yourself with `zeabur-identityctl` stays as it is. [Sign in with kubectl](https://oss.zeabur.com/docs/zeabur/deploy/from-outside/#sign-in-with-kubectl) now holds the whole kubeconfig for a chart install, where to find the CA certificate on K3s and RKE2, and a prompt that lets a coding agent write it for you.

#### Object storage files in Zeabur Desktop and `zeaburctl ui`

The **Files** tab of object storage now works in Zeabur Desktop and `zeaburctl ui` with a cluster on another machine. Zeabur reaches the store's S3 gateway through a port-forward to one of its ready pods, with your rights, like `kubectl port-forward`. Without `create pods/portforward` in the project, the tab says that this right is missing.

#### A MOCO or mariadb-operator object without a spec is unknown

A MOCO cluster or backup policy, or a mariadb-operator server, with a missing or null `spec` no longer shows as a database with no backups. Its state, connection and backups are unknown, and the database page names the missing `spec`.

#### MOCO and mariadb-operator objects read through the fields Zeabur uses

Zeabur now reads MOCO MySQL clusters and backup policies, and mariadb-operator servers and backups, through the fields it uses. A newer operator that adds a field or a value of an enum no longer makes the object unreadable. A field of another shape than its CRD gives it leaves out only what needs it, such as the state or the connection, and the database page names the field.

#### A MOCO backup policy that does not read leaves out only the backups

A MOCO cluster whose backup policy is not a map, or has the wrong shape, stays in the list with its state and connection. Only what backups can do is unknown, and the database page names the policy.

#### The node shell opens on a node without bash

A node shell on a node that has no `bash`, such as a k3d node, now starts `sh`. Before, the session ended at once with status 127.

#### Objects and diagnosis read one readiness answer

An object's page now shows the failure that the server's readiness answer names, and the diagnosis of a failed task reads the same answer for the object that runs it. A `Completed` condition that is `True` with reason `Failed` (a failed K8up `Prune`) now also marks the owner as failed in the project page.

#### Saved browser choices are read one way

The web now reads every choice it saves in the browser (locale, dock height, project view, recent items, pinned kinds, sidebar and list state, last known cluster) through one checked reader. A saved value that no longer parses gives the default again. Choices saved by an earlier version are read once more as defaults.

#### Percona MongoDB and Dragonfly objects read through the fields Zeabur uses

A Percona MongoDB cluster or backup, or a Dragonfly store, with a field of another shape than its CRD gives it now stays in the list. Only what needs the field is left out, such as the state or the connection, and the database page names the field. A newer operator that adds a field or a value of an enum still reads.

#### Domain changes read HTTPRoutes as the Gateway API standard channel defines them

Adding, redirecting and removing a domain, and the maintenance page, now read a route through the standard-channel types. A route that does not read as one, such as a rule with an unknown filter type, is treated as having no rules or hostnames instead of being read field by field.

#### The server builds the private address Service

The Networking tab asks the server for the Service of a workload's private address, and the review and the "Use kubectl instead" box show that same Service. The box now always shows `kubectl apply` with the Service as YAML, never `kubectl expose`, and it appears once the port is valid.

#### The API description writes its standard problem responses once

The routes of Zeabur OSS's API are listed in `openapi.yaml` only. The crate documentation no longer keeps a second route table by hand. The description itself does not change.

#### The project document names the owners of its objects

The project document now lists, in `owners`, the objects that its objects name as their controller, of any kind, up to the roots: a CronJob, a K8up `Schedule` and its `Backup` and `Prune` objects, a database operator's cluster. Each owner has its kstatus readiness, absent when you may not read it, and a `rollup`: the worst health of the owner and the objects below it, where only the newest run of each kind counts. Every workload names its `ownerReferences`. Jobs that another object controls are in the document, and the project's service list, health counts and project list leave them out, as they did for a CronJob's runs.

#### The private address form and the node shell no longer show a kubectl command

The private address form no longer looks up the address while you type the port, and the "Use kubectl instead" box is gone. Review shows the address. The node shell's review no longer shows "The same with kubectl".

#### Restart a PostgreSQL database, and see what deleting a database takes with it

A PostgreSQL database page has a Restart button. It sets the restart annotation on the CloudNativePG `Cluster`, as `kubectl cnpg restart` does, and the operator restarts the instances one at a time. Other engines do not show the button yet.

The delete plan of any object lists every object whose owner references lead to it, of any kind, such as a PodDisruptionBudget or a custom resource. Deleting a database now also lists the objects Zeabur made for it (passwords, backup settings and schedules), which the server finds, and names a Secret that another database still uses, which stays.

#### A plan over an HTTPRoute that does not read is refused

A route with a field the Gateway API standard channel does not define, such as a filter of an unknown type, used to read as a route without rules and hostnames, so adding, renaming, redirecting or removing a domain could miss it. The plan is now refused, and the problem names the route and what failed to read.

#### A route outside the Gateway API standard channel fails the read of its project

An `HTTPRoute` that does not read as a standard-channel route, such as one with a filter type from the experimental channel, now fails the read of its project and the error names the route. Before, the project views left it out and only a change that looked routes up refused.

#### SeaweedFS objects read through the fields Zeabur uses

Zeabur now reads SeaweedFS stores, buckets and access keys through the fields it uses. A newer operator that adds a field or a value of an enum no longer makes the object storage page fail. A field of another shape than its CRD gives it leaves out only what needs it, such as the state, the connection or whether deleting a bucket deletes its files, and the store page names the field.

#### The sidebar folds workloads under the objects that made them

Inside each role group, the project sidebar lists the objects at the top of each controller chain. A K8up `Schedule` now shows under 批次工作 as `Schedule db-data`, with its Backup and Prune runs folded under it, newest first. Each run shows its kind and age, older runs are dimmed, and the Schedule's dot shows the newest run of each kind. A service page made by another object names the chain under **Created by**, for example `Prune db-data-prune-drhxr ← Schedule db-data`, and each name opens that object on the Objects page. A CronJob and its runs look as before.

#### cert-manager, Falco and system-upgrade-controller objects read through the fields Zeabur uses

Zeabur now reads cert-manager issuers, Falco's policy reports and system-upgrade-controller plans through the fields it uses. A newer operator that adds a field or a value no longer makes the issuers, alerts or upgrades page fail. A field of another shape leaves out only what needs it, such as whether an issuer can issue wildcard certificates, and the response lists the field.

#### The project snapshot reads autoscalers and disruption budgets

Zeabur now lists a namespace's HorizontalPodAutoscalers and PodDisruptionBudgets with the person's credential and attributes each to the workload it names or selects. A person who may not list one of these kinds sees it under `unreadable`, as with the other kinds.

#### Templates and services link to their documentation

A workload or template object with the annotation `org.opencontainers.image.documentation`, set to an https URL, now links to that page. The service overview shows it as Documentation, and the template drawer as Setup guide. The API names it in a service's and a template's `documentation`.

#### Builds, volumes, members and notification channels are read as typed objects

Zeabur OSS reads uploaded-folder Builds, PersistentVolumes, member bindings and Users, and notification channels through typed fields. A field of another type in one of these objects no longer shows as a value Zeabur OSS guessed at; it reads as missing.

#### The upgrade command comes from the server

The update dialog on the cluster page shows the Helm upgrade command the server sends with the newer release. It reads the same as before.

#### Velero, k3s and cert-manager objects are read by their own schemas

Zeabur now reads Velero backups and schedules, k3s Helm charts, system-upgrade-controller plans and cert-manager cluster issuers with types made from each tool's own definitions, and writes HTTPRoutes with the Gateway API project's types. What you see changes in a few places:

- On **Cluster** → **Backups**, a backup that Velero has queued or is about to start shows as running. A backup that Velero is deleting shows as unknown.
- A schedule, pause or **Back up now** plan is refused when the Velero schedule it changes does not match Velero's definition, instead of writing to it. Plans for the backup location still work.
- An object that does not match its tool's definition shows only its name, labels and annotations, without the details read from its spec or status.

#### A Velero object that does not match its definition is shown as unreadable

On the cluster Backups tab, a Velero location, schedule, backup or restore that does not match its definition now shows as a row with the reason, instead of a row with default values. The tab says it cannot tell how backups are doing, and the row counts for no backup total, no main location, no schedule and no latest backup. A backup whose volume backup does not match its definition shows its size as unknown, not as the sum of the others.

## 0.3.4 (2026-11-30)

### Features

#### Build a repository without a Dockerfile with Zeabur Builder's agent

When the cluster's Zeabur Builder has its agent set up, **Build with** offers **Agent**: a model reads the repository or folder and writes a Dockerfile, and later builds reuse it. The **Builds** tab shows the newest plan (where the Dockerfile came from, the language, port and variables the model found, the model tokens it used, or why it stopped) and **Plan again on every build**, which has each build ask the model again.

An agent build of an uploaded folder with no Dockerfile starts with the **Strict** security profile, because Zeabur Builder v0.3.1 refuses a Dockerfile the model writes if its image runs as root. A folder with its own Dockerfile starts at **Compatible**, because the agent builds it as it is, and so do a Git repository and a `.tar.gz`, whose files the form cannot see. With Zeabur Builder v0.3.0, the model's image may run as root and not start under Strict: upgrade Zeabur Builder to v0.3.1 (Cluster → Components installs it), or choose **Compatible**. The pinned Zeabur Builder is now v0.3.1.

#### Pick any backup time, in the browser's time zone

Database, volume and cluster backup forms take any time of day, every day or on one day of the week, picked in the browser's time zone. The schedule is stored as cron in UTC, and the form and the Backups tabs show both times. A cluster schedule written another way stays as written until a time is picked.

#### Component cards show the memory Zeabur Catalog measured

A component card under **Cluster** → **Components** says how much memory the component uses when idle and, for Zeabur Builder, with one build running, from the figures Zeabur Catalog measured. The Git deploy docs say what a server needs to build from Git.

#### Move replicas off and remove a node from its menu

The node menu on Cluster → Overview has **Move replicas off** and **Remove node**. Move replicas off picks the common `kubectl drain` flags and types the command into the cluster's kubectl terminal; you check it and press Enter. Remove node deletes the Node after a plan that warns about the only node, the last control-plane node or fewer than three left, replicas still on the node, and replicas whose volume is only on it. On a K3s or RKE2 server, deleting the Node also removes it from etcd.

#### `zeaburctl templates export` prints what deploying a template writes

`zeaburctl templates export <id> --project <project>` prints the objects that deploying a Zeabur Catalog template into that project writes, the same ones the web interface writes, with Zeabur's labels, as YAML for `kubectl diff --server-side` and `kubectl apply --server-side`. Inputs that are not given show as `<name>` placeholders. When the cluster lacks a component the template needs, it says so and names the `zeaburctl components export` command. The template docs page has a prompt that has a coding agent deploy a template this way.

#### Plans return what kube-apiserver warns about their dry runs

A project plan's objects and a component plan's writes carry `warnings`: the text of the `Warning` headers kube-apiserver sent for the plan's dry run of the write, or of a Pod the write starts. They include Pod Security admission, deprecated APIs and `ValidatingAdmissionPolicy` warnings. A component plan dry-runs a change to the labels of a Namespace that exists, so Pod Security admission names the Pods in it that break a new `enforce` level.

### Fixes

#### Zeabur no longer predicts before apply whether new pods fit

The template form, the Error pages review and the restore plan no longer say whether the cluster has room. `GET /api/v1/cluster/template-rooms` and the `room` field of a restore plan are removed. After apply, the service shows the scheduler's reason when a pod cannot be scheduled. The nodes page still shows the room each node has left.

#### The project map marks a node that has a warning

A service or database on the project map with a Warning-level suggestion, such as a database without a backup schedule, has a warning mark on its corner. The mark opens that node's warnings, each with its fix.

#### The project list leaves out projects you cannot open

A member's project list, Home, the project switcher and the command palette leave out the projects whose contents the member may not read, and the project list ends with how many there are. A project that could not be read for another reason, such as a timeout, still shows, marked as not read. The namespaces that are not projects yet, with Adopt, show only to people who may create projects. The project list in the API gives each adopted project `read`: `read`, `refused` when kube-apiserver refuses to list its workloads, or `failed` when the list fails for another reason.

#### Plans show what Kubernetes warns about each write

The plan views show the warnings kube-apiserver sent for each write in the plan's dry runs, such as Pod Security admission naming the Pods a stricter level breaks, next to that write.

#### zeaburctl up can reach the build registry again

The registry role now also grants `get` on `pods/portforward`. kube-apiserver checks a port-forward over WebSocket as `get`, so `zeaburctl up` from a Developer's computer was refused at the registry.

#### Put a service in a sidebar group from its Settings

A service's **Settings** has a **Group** field. It offers the project's groups, takes a new name, or takes the service out of its group when empty. The change sets or removes the `zeabur.com/group` label on the workload, so nothing restarts. The sidebar lists services by group as soon as one service has the label, with the others under **Ungrouped**. A chart's `app.kubernetes.io/component` label no longer makes a group. The service settings docs describe both the field and the label.

#### Usage views show the replicas that ran out of memory, not the ones near the limit

The **Usage** tab, the project's services table and **Cluster** → **Usage** no longer warn at 90% of a memory maximum, and a replica is no longer marked **At CPU max**. They mark a replica whose container last stopped with `OOMKilled`, as Kubernetes reports it, and say when it stopped. The API drops `nearLimit` from a project's usage and `nearMaximum` from the cluster usage.

#### Service Settings warns when usage is above the request or memory ran out

When the busiest replica of a container uses more than the reserved CPU or memory, the CPU and memory fields in a service's Settings now say that it may get less when the node is busy. The warning follows the fields as you type, and nothing shows without usage data. When a container last stopped because it went over its memory maximum (`OOMKilled`), the memory fields say when, and suggest raising the maximum.

#### Cluster backups trust the CA of a self-hosted S3 store

S3 destinations and the cluster backup location take the CA certificates of a store whose certificate a private CA signs, such as a self-hosted MinIO. Velero trusts that CA through the Secret `zeabur-backup-ca` instead of the deprecated inline `caCert`, and writing the location no longer drops a CA reference set by hand.

#### zeaburctl acts through kube-apiserver only, and Developers can run `zeaburctl up`

`zeaburctl up` no longer has a server mode: it always acts with your kubeconfig through the Kubernetes API, as `zeaburctl ui` and `zeaburctl connect` do, and pushes the folder from your computer. `--server` and `ZEABUR_SERVER` are removed. The Zeabur server no longer accepts a Zeabur Identity token in `Authorization: Bearer`, which only the server mode sent: the API signs people in with the session cookie only.

A Developer in any project now gets a RoleBinding in the build registry's namespace to the new `zeabur-registry-client` ClusterRole, so `zeaburctl up` works with a Developer's kubeconfig or API token. The binding is made when an admin saves the member's or token's access: save each Developer's access once to give existing Developers this right. Images in the build registry are not separated by project, and a Developer can list their repository names. Uploaded folders stay unreadable.

`zeaburctl connect` takes `<name>` with `--project`, and `<project>/<name>` still works. Without a project, `connect` and `up` use the namespace of the kubeconfig context, which an API token's kubeconfig sets when the token has a role in one project only.

A new guide, [Connect from your computer or CI](https://oss.zeabur.com/docs/zeabur/deploy/from-outside/), covers signing in from your computer with Zeabur Identity, `zeaburctl connect` with psql or DBeaver, `zeaburctl up`, and an API token for GitHub Actions.

## 0.3.3 (2026-11-27)

### Features

#### A build's commit status on GitHub opens the service's Builds tab

When Zeabur creates a service's Build, or gives a running service a Build, it sets `builder.zeabur.com/details-url` on the Build to the service's Builds tab under `--public-url`. From Zeabur Builder v0.3.1 (zeabur-oss/builder#273), the commit status of each build links to it, so **Details** on GitHub opens the service's builds in Zeabur. Zeabur Builder v0.3.0 ignores the annotation. A Build made before this change gets the link the next time its source is set.

#### Choose the external port of a public port

**Open a port** in the Networking tab has an **External port** field. A service that listens on 8080 can take connections from the internet on 12345, and other services in the project still connect to it on 8080. The `publicPort` change takes the same port as `external`.

#### List each Kubernetes Service with its addresses by kind

The Networking tab has one **Addresses** section in place of **Private network** and **Public ports**. Each Kubernetes Service shows its type and, under each port, its addresses: in this project, from another project in this cluster, on the nodes for a `NodePort` or `LoadBalancer` Service, and from the load balancer. A `NodePort` or `LoadBalancer` Service is marked **Open to the internet** and comes first. A `NodePort` Service made with YAML now shows its node addresses. Zeabur OSS reads the nodes as the person; when it can't, it says so and shows the node port alone.

The API gives each `Port` its `addresses`, each with a `kind`. `Endpoint.externalAddresses` is removed: read the addresses of kind `loadBalancer` instead.

### Fixes

#### The experience program sends `signed_in` at each sign-in

`signed_in` is sent each time someone signs in, in place of `zeabur_active`, and PostHog counts daily people from it. `feature_used` is still sent once a day for each feature and set of values, and names nobody.

#### A PostgreSQL backup can no longer take all of a small server's CPU

New PostgreSQL backups give the Barman Cloud sidecar a CPU limit of half a CPU and compress with snappy instead of gzip, so the API server keeps answering on a 1 vCPU server while a backup runs. Backups set up before keep their settings.

#### Object storage lists buckets that point at their store with seaweedRef

An object store now lists `Bucket` objects that name it in `spec.seaweedRef`, not only in `spec.clusterRef`. New buckets use `seaweedRef`, the field the SeaweedFS Operator documents. `clusterRef` is its deprecated alias.

#### Choose a service's build source in Settings

Settings → Build lets every long-running service build from a Git repository or from a folder on your computer. A service that already builds from Git opens the Git form with its current repository, branch and settings, so you can change any of them. Uploading a folder to an image or Git service switches its Build to that folder.

#### The experience program counts services that start to build from Git or a folder

`feature_used` with `build_source_set` is sent after a running service is set to build from a Git repository or an uploaded folder, with `source` `git` or `upload`. Like every `feature_used`, it is sent at most once a UTC day for each value and names nobody.

#### Catalog components get the platform label, so isolated projects let operators in

Every namespace the catalog creates for a component is now labelled `zeabur.com/platform: "true"`, in each install form. Isolated projects admit these namespaces, so operators such as CloudNativePG can reach the databases they run in a project, and new projects are isolated. A component installed before this release gets the label the next time Zeabur updates it. To label it now, run `kubectl label namespace <namespace> zeabur.com/platform=true`.

#### The chart sets pod security, ServiceAccount annotations and priority class by value

`podSecurityContext` and `securityContext` set the security contexts of Zeabur, Zeabur Proxy and the install-time Job, `serviceAccount.annotations` annotates Zeabur's ServiceAccount (for workload identity on a managed cluster), and `priorityClassName` sets the pods' priority class. The defaults render the same objects as before.

#### A component with a step that has not started shows as incomplete

When Zeabur OSS had written only some of a component's steps, as with CloudNativePG without its Barman Cloud plugin, the Components page showed the component as installed. Now its card says it is incomplete and names the step that has not started, and the overview marks it the same way. **Manage** installs the rest.

#### The plan preview shows a database start for every engine

A plan that adds a PostgreSQL, MongoDB, MySQL, MariaDB or Dragonfly database now says that a database starts, with the engine's name. Before, only PostgreSQL did.

#### Delete project lists every stored backup of the project

The Delete project review now finds a volume's backups from K8up's snapshot list, so backups of a stopped schedule are listed too. A database or a project backup is listed when any of its runs stored a backup, or when the database's store says it holds one, not only when one of its recent runs did. Each is told as going with the project, staying, or unknown, as before.

#### The experience program sends which cluster features are set up

`feature_used` is now also sent after backups are scheduled, a notification channel is added or changed, a Zeabur Catalog component is installed (with its catalog ID), the GitHub App is connected, a node is taken out for maintenance, and the sign-in setting changes.

Like the other features, each one is sent at most once a UTC day for each set of values, and names nobody.

#### The experience program sends traces viewed and database exports

`feature_used` is now also sent after a service's trace or evidence is read and after a database dump finishes. Each one is sent at most once a UTC day and names nobody.

#### The experience program sends which project features are used

`feature_used` is now also sent after an apply opens a public port, turns on an access limit (with its kind), turns on automatic image updates (with the policy), makes a scheduled task, rolls back, or restores a volume, after the fix of a suggestion is applied, and after a project is restored from a cluster backup. The web interface tells the server when a plan comes from a suggestion's fix button; which suggestion it was is not sent.

Each one is sent at most once a UTC day for each set of values, and names nobody.

#### Connect Git to an existing service, and stop building from source

Settings → Build now connects a Git repository to a service that runs an image or an uploaded folder, with the same choices as a new Git service. A service that builds from source can also stop building: Zeabur deletes its Build and the credentials only it reads, and pins the service to the image it runs, so it keeps running.

API clients write every Build with one `build` object: `createBuiltService` replaces `createUploadService` and `createGitService`, `setBuild` gives a running service a Build or changes its source, and `removeBuild` stops building a service.

#### Services update to new image versions on their own, when you turn it on

A service that runs an image from a registry, such as PostgreSQL or Redis, has an **Automatic updates** section in Settings. Pick which new versions it takes (patch, minor, all versions, or a new image under the same tag) and when Keel looks for them: every hour, or in a weekly window. Zeabur offers only the choices the image's tag allows: version choices need a version tag, such as `8`, `1.27`, `7.2.4` or `latest`, and the hint names the versions the service will move to.

#### kube moves to 5.2.0 for RUSTSEC-2026-0600

The advisory covers kube's `openssl-tls` connector, which Zeabur OSS and Zeabur Desktop do not build, so they were not exposed. kube 5.2.0 has the fix, and with it the dependency audit passes again. Which certificates a kubeconfig with no `certificate-authority` trusts does not change.

#### Zeabur Desktop and zeaburctl ui name themselves in the experience program

`cluster_connected` now carries `client`, `desktop` or `zeaburctl`, and a local run sends `feature_used` each time a feature is used, with `mode: local` and its `client`. This shows how many people use Zeabur Desktop. The experience program page lists the new property, and it is still off with `DO_NOT_TRACK=1`.

#### Logs tab hides time zone offset timestamps

The Logs tab now removes timestamps that carry a time zone offset, such as `+08:00`, from the line text. It shows them in your time zone when you turn on Timestamps, and the histogram counts these lines by their time.

#### Each page shows only to those who can use it

Cluster, Components, Backups, Notifications, GitHub App and Members now appear in the navigation only when you may read what the page lists. The cluster name in the account menu follows the same answer, and opening a page you may not use shows one note that says to ask a cluster administrator.

#### The members table counts every way a member can sign in

The **Passkeys** column on **Members** is now **Sign-in methods**. It counts passkeys, linked GitHub or Google accounts and a password, and its tooltip lists them. A member who signs in with a password or a linked account no longer shows as unable to sign in. The warning marks members who cannot sign in yet and members with only one way to sign in.

#### Members names Zeabur Identity objects it cannot read

When a user, credential, invitation or sign-in session in Zeabur Identity has a shape this version of Zeabur does not know, Members now lists it with why, instead of leaving it out without a word. A member whose passkeys were missing for this reason now shows which credential is not shown.

#### MongoDB Controllers for Kubernetes databases show in the project

A `MongoDBCommunity` made with MongoDB Controllers for Kubernetes now shows in the database list, on the project map and on its own page, with its state, members and how to connect. Zeabur OSS does not create, back up, restore or delete these databases, and the page says why; members who may change databases can edit their YAML. A member who cannot read them sees a note instead of a missing database.

#### Add domain on the Networking tab starts with the generated address

When the cluster has an application domain, **Add domain** on a service's **Networking** tab now starts with the same generated address that the add-service forms use, such as `web-shop.apps.example.com`. The address is selected, so typing replaces it with your own domain. The field stays empty when the cluster has no application domain or the service already has that address.

#### A new setup link ends the earlier ones

Making a setup link for a member now removes the links they already had, so a link that was lost or sent to the wrong person stops working as soon as you make a new one. A member has one setup link at a time.

#### The experience program sends one event for each save

`app_change_submitted` is now sent once for every save, whatever it changes, with the answer you got. Before, only a save of exactly one change to one Deployment counted, so most saves sent nothing. `rollout_finished`, `change_id` and `operation` are gone, and Zeabur OSS no longer reads the Deployment with your credential after a save.

#### The command palette offers only the pages you can open

The command palette no longer lists Components to a member who cannot open it. It follows the same answers from the server as the navigation.

#### A refused request says why the cluster refused it

A refused change no longer says the object changed after you reviewed it unless it did. A name that is already taken now says it already exists, an expired watch or list says it expired, and other conflicts say what the cluster answered. Only a change whose objects moved on after the review says so and opens the review again. Removing a component that other components need now names them in your language and asks you to remove them first.

#### The remove dialog tells a rewrite of another component from a delete

When a component you remove added settings to another component, Zeabur first installs that other component again without those settings. The remove dialog listed that step like a delete, so it read as if the other component went away too. Each write in the dialog now says "Update" or "Delete", and a rewrite step says the component keeps running without the settings the removed component added. The plan API gives each write an `op`, `apply` or `delete`.

#### New object storage sets CPU and memory for its SeaweedFS servers

Zeabur now writes CPU and memory requests and a memory limit for the master, volume, filer and S3 servers of a new object store, so the store adds no missing-requests suggestion to the project. A store made before keeps its settings.

#### A long image tag stays inside the service's Source row

The Source row on a service's overview shows the image's path and tag, such as `lab/storefront:main-12-c81e4a0`, and shortens both when they do not fit. Before, a long tag from Zeabur Builder hid the image name and ran into the usage panel.

#### Open the cluster kubectl terminal and node terminals when an operator may run commands everywhere

The cluster kubectl terminal and the node terminal no longer refuse to open when a role binding lets someone besides cluster administrators run commands in their replicas. Operators such as CloudNativePG grant their ServiceAccount that right in every namespace, so on those clusters the terminals never opened. Such an account can already run commands in every replica, so the check protected little.

#### A component installs after the one it needs passes its health checks

Zeabur OSS used to install a component as soon as helm-controller finished the component it needs, and ran the health checks only at the end. A chart that calls an operator's webhook, such as VictoriaMetrics with its operator, then failed while the webhook was still starting, and the install stayed in progress. Now each component's health checks run once its own steps are ready, and the next component waits for them.

#### A failed WAL archive shows the bucket it writes to

When a database could not archive its write-ahead log to the backup destination, the database page showed only "exit status 4". It now also shows the bucket and path the database archives to, so a wrong bucket name is easy to spot, and says that the S3 error itself is only in the backup plugin's log. CloudNativePG reports no more than the exit status of the archive command, so Zeabur cannot show the S3 error code.

#### Warnings go away with their cause

Replicas that a release is replacing no longer raise warnings. A review that raises the replicas of a service no longer says the service has only one replica.

## 0.3.2 (2026-11-25)

### Features

#### Helm installs join the experience program by default

The chart now sets `telemetry.enabled: true` and makes the installation ID itself: a random UUID, kept in the ConfigMap `zeabur-installation-id` so upgrades keep it. Set `telemetry.installationId` to use your own, which you need when a tool such as Argo CD renders the chart with `helm template`. A release that never set `telemetry.enabled` joins on its next upgrade, and the upgrade's notes say so. To stay out, set `telemetry.enabled=false` or `DO_NOT_TRACK=1`. What is sent and how to turn it off: https://oss.zeabur.com/docs/zeabur/reference/telemetry/

### Fixes

#### The Flux export pins the chart, orders releases and keeps what Zeabur keeps

`zeaburctl components export --format flux` now writes the catalog's chart digest on each `OCIRepository`, a `dependsOn` between a component's chart releases, and `kustomize.toolkit.fluxcd.io/prune: disabled` on its namespaces and input Secrets. Flux then installs releases in order, installs the chart the catalog pinned, and keeps the volumes and inputs when it prunes the export.

#### `zeabur components install --timeout` takes more forms

`--timeout` still takes `90s`, `10m` and `1h`. It now also takes `1h30m`, `1.5h` and `2 hours`. A number too large for a time limit now fails with an error where it used to stop at the largest value.

#### Built images are read with the CA the catalog publishes

Zeabur OSS now reads the build registry's CA from the Secret that the installed registry component, such as Zeabur Builder, names in the catalog (`provides.registry.ca`), as the person. The image form and folder uploads use it, so a project that never uploaded a folder can also read its built images. Zeabur OSS no longer reads `ca.crt` from upload Secrets.

Folder uploads need the Secret that Zeabur Builder 0.3.0 makes, so upgrade Zeabur Builder to 0.3.0 right after Zeabur OSS. How: https://oss.zeabur.com/docs/zeabur/upgrade/notes/

#### Usage events survive errors and shutdown, and Zeabur Desktop sends them

Zeabur OSS, `zeaburctl ui` and Zeabur Desktop now queue the experience program's events in memory and send them in batches. A request that gets no answer, a rate limit or a server error is tried up to three more times, and each one waits a few seconds for the queue when it stops. Before, a failed request lost its event, any answer from the endpoint counted as sent, and events on their way when Zeabur OSS stopped were lost. Zeabur Desktop now sends `cluster_connected` as `zeaburctl ui` does, under the same setting: `zeaburctl telemetry disable`, `ZEABUR_TELEMETRY=off` or `DO_NOT_TRACK=1` turns it off. What is sent: https://oss.zeabur.com/docs/zeabur/reference/telemetry/

## 0.3.0 (2026-11-22)

### Breaking Changes

#### Apply answers with its writes, and the deploy key is made at apply

`POST /components/{id}/apply` now answers with the plan and the result of each write, so a client sees which writes landed. A Git service's deploy key is now made when the service is applied: the Git drawer shows its public key after the service is created, and `createDeployKey` is replaced by `inspectDeployKeyHost`, which only checks the Git host. Removing a component now sends the objects it reviewed as preconditions, so a change made in the meantime stops the removal. Clients of the old answers must read the new shapes.

#### Catalog components are named by id

Zeabur OSS now uses Zeabur Catalog v0.5, which names each component by its id alone, such as `traefik` or `cloudnative-pg`, instead of `<capability>/<id>`. `zeaburctl components export` takes these ids, and the Components page links use them. Scripts that pass `ingress/traefik` must pass `traefik` instead. Velero moves to chart 12.2.3.

#### The server judges the cluster's health

The API now says what the cluster page shows, so every client reads the same verdicts. `GET /cluster/nodes` gives each node its issues, groups them for the attention list, sorts the nodes worst first and names the worst one, with the thresholds the bars use. `GET /cluster/upgrades` replaces `severity` with `badge` and `attention`, and a newer Zeabur OSS release carries its `health`. `GET /cluster/backups` gives a `verdict`, a project's backups say whether cluster backups cover it, namespace usage says whether memory is near its maximum, and volumes carry their `health`. Clients that read `severity` from the upgrades must read `badge` instead.

#### Plans say their risk and fixes carry their values

A plan now says how much its changes can hurt. `POST /projects/{project}/plan` returns `risk`, with a `level` (`low`, `normal` or `high`) and the `reasons` for it, each with the workloads it is about. A restart reads the ready pods when the plan is made, so every client confirms the same changes the same way.

A gap's fix names the `workload` it changes and, where Zeabur OSS can choose them, the `values` the plan sets: the requests and limits, the port of a readiness check, or the path and size of a new disk. The `service`, `container` and `mountPath` parameters of these fixes are gone; clients must read `workload` and `values` instead. A volume's backup fix names the workload that mounts the volume.

A diagnosis carries a `group`. Services whose diagnoses have the same group key fail the same way, and `sharedCause` says whether their cause can be said once for all of them.

#### The step that sends the GitHub App to GitHub uses the web interface

The page between Zeabur OSS's form and GitHub's confirmation is now part of the web interface, at `/cluster/github-app/continue`, with the same look as the rest of Zeabur OSS in light and dark and in Zeabur Desktop. It shows the App's name and the account it goes to. Only this page may send forms to GitHub. `GET /api/v1/cluster/github-app/form` now answers JSON with the form's address and the manifest instead of an HTML page.

#### The image form reads zot with the CA Zeabur Builder publishes

Zeabur now reads an image in the build registry, such as `zot.zot.svc:5000`, with the CA in the project's latest upload Secret, read as the person. It trusts that CA only for the registry's host. So the image form gets the ports and the user of an image in zot without a CA set at install, and a new CA after Zeabur Builder is installed again needs no restart.

The chart value `builds.caBundle`, the server flag `--build-registry-ca-file` (`ZEABUR_BUILD_REGISTRY_CA_FILE`) and `registryCa` in `zeabur-info` are removed. If you set `builds.caBundle`, remove it from your values. For a registry whose CA Zeabur Builder does not publish, set `extraTrustedCA`.

#### The server says which component installs a missing tool

`BackupProvider`, `Notifications`, `DatabaseOperator`, `ProjectObjectStorage` and `ProjectBuilds` add `component`: the catalogue component that installs the tool, with its id and name. `GET /cluster/backups` adds `providers` with K8up and Velero, each with its state and component. A missing capability on `GET /cluster/capabilities` adds `install`: a recommended component that runs on the cluster, else the first that does. A component incident names the component as Zeabur Catalog does, so a down ingress controller is now `ingress` instead of `ingress-controller`. The web no longer keeps its own component ids or picks a component for a capability.

#### The plan review no longer predicts whether new pods fit

The plan preview used to add up requests against quotas and the nodes' free room, and could warn "Not enough room" before you applied. That guess missed what the host uses, affinity, taints and LimitRange defaults, so it could be wrong either way. The preview now says only what is certain: which services restart or stop, the data that goes and the fields that are removed. If a pod can't start after you apply, the service shows the real reason from the cluster.

API: `Preview` loses `fit` and `unreadable`, and the `Fit`, `FitStatus`, `Blocker` and `BlockerKind` schemas are removed.

#### Rights come from Kubernetes reviews, not from matching rules

A project is read-only when its rules review grants no write. Each action, the Admin and Viewer roles and the cluster actions now come from access reviews, and cluster actions are checked cluster-wide. A `cluster-admin` bound only by a RoleBinding can no longer change nodes or cluster backups in the interface. `GET /projects/{p}/namespace` drops `can` and `workloadPatch` and adds `readOnly`, `canReadLogs` and `canReadSecrets`. On `GET /projects/{p}/creatable`, a kind's `access` is now `unknown` unless the project is read-only. `GET /projects/{p}/objects` answers 403 only when the person can list no kind in the project. Clients of the old fields must read the new ones.

#### The server names the role and rule behind each right

`GET /api/v1/rights` lists the rights the interface gates actions by, the least role and the Kubernetes rule behind each, and the right that covers each resource. `GET /api/v1/whoami` adds `member` and `admin`. Members carry `canRemove` and `canChangeAccess`, and an API token's `createdBy` is the Zeabur Identity user name without the `zeabur:` prefix. The web no longer keeps its own copy of these.

#### The server makes the objects of a new image or Git service

The "Docker image" form and a Compose import send one `createImageService` change per service, and "Deploy from Git" sends one `createGitService` change. The server makes the Secrets, claims, Deployment, Service, Ingress and Build from them, with the pod settings of the security profile, and checks the service name, the image, the replicas, the branch and the host. `POST /projects/{project}/image-service/yaml` gives the objects of an image service as YAML for the YAML editor. The `deployKey` change is gone: a Git service with `access.type` `deployKey` gets its key at apply. The public key is now read by `POST /projects/{project}/builds/{build}/deploy-key`, which replaces `…/deploy-keys/{name}/public`. The `ServiceReplicas` schema is gone; the limit is on `ImageServiceChange.replicas`. `UploadMethod` is renamed `BuildMethod`. The web interface builds every API address with the generated client.

#### The server judges each service

The API now says what the service pages show, so every client reads the same conclusions. A service carries its `role` and a `verdict` with its headline and tone, its status says the `cause` in plain words, and a project's `health` names the `worst` one. A pod summary says its `cause`, a diagnosis says the `refusedPort` and a concrete fix, a Warning event says which `warning` it is, and a domain check says its `setup` and whether Let's Encrypt refused for its rate limit. `GET /projects/{project}/builds` says whether a build is under way, gives each run its `health`, and says when a build ran out of memory or the Git host refused its credentials. A service's reachability gives the ranges of its outgoing IP limit.

#### Times in the API are typed and end in `At`

Every time the API returns is an RFC 3339 instant in UTC, stated as `date-time` in `openapi.yaml`. Calendar days, such as release dates and idle measurements, are `date`. A time that another tool wrote and that is not RFC 3339 is left out. Time fields are renamed to end in `At`: for example, `created` becomes `createdAt`, `since` becomes `startedAt`, and a usage `timestamp` becomes `sampledAt`. The commit that renames them lists every field. Clients must read the new names.

#### Forms check names and limits by the server's rules

The OpenAPI description now carries the length limits, patterns and defaults the server checks: project, task, volume, token, notification, S3 destination and uploaded service names, build paths, bucket names, kept task runs and the backup schedule. New schemas `ProjectName`, `DatabaseName` and `ServiceReplicas` name rules no request field carries. The web reads all of them from the generated rules instead of its own copies, so a bucket name may now have dots everywhere. A backup schedule may leave out `cron` and `keepDays` for daily at 03:00 UTC, kept 7 days. A plan that creates objects is now checked by a dry run, so what Kubernetes refuses in a built object, such as a bad name, is refused at review, and a plan refuses an object whose `zeabur.com/database` label is not a database name. The YAML editor no longer checks documents itself: the review shows what the server refuses, at its line.

### Features

#### API tokens on the Members page

Admins can now create API tokens on the Members page, so scripts and CI can call the Kubernetes API. Each token is a ServiceAccount in the `zeabur-api-tokens` namespace, which the chart creates, and gets roles the same way a member does: Developer or Viewer in chosen projects. A token is never an admin; cluster-wide work uses an admin's own kubeconfig. A token expires and is shown once with a kubeconfig template and the cluster's CA certificate. Renew issues a new token for the same ServiceAccount, and Delete revokes every token issued for it. Tokens work without Zeabur Identity, so the Members page lists them even when Identity isn't installed.

#### The experience program reports changes of a Deployment and their rollout

When it is on, Zeabur OSS sends `app_change_submitted` when the cluster answers a new image, a new replica count or new environment variables for one Deployment, and `rollout_finished` when an accepted change becomes available or passes its progress deadline. Zeabur OSS reads the Deployment with the person's own credential to see it.

#### `zeaburctl ui` joins the experience program

`zeaburctl ui` joins the experience program by default and says so each time it starts. It sends `cluster_connected`: whether it could connect to the cluster of your kubeconfig. It keeps a random ID in its configuration directory, made only when the first event is about to be sent; `zeaburctl telemetry reset` deletes it. `zeaburctl telemetry status` shows whether it sends and which setting decides it; `zeaburctl telemetry disable` (or `DO_NOT_TRACK=1`) turns it off and `zeaburctl telemetry enable` turns it back on. Sending never delays the link or the browser.

#### Install components that add values to other components

Components that add values to another component's release, such as CrowdSec's bouncer in Traefik and VictoriaMetrics' Alertmanager in Falco, now install from **Cluster** → **Components**. The plan shows the other component as a step: Zeabur OSS writes its chart again, or a `HelmChartConfig` for Traefik that K3s or RKE2 packages. Removing the component takes its values out again. When another tool installed the other component, or you wrote its `HelmChartConfig`, Zeabur OSS leaves it as it is and the plan shows the values to add yourself.

#### Install components that ask for values

Components that ask for values, such as Velero's bucket and credentials, now install from **Cluster** → **Components**. The dialog shows a field for each value; secret values go into a Secret before the chart and never show again. Zeabur OSS makes a random value for a key the catalog lets it generate, keeps every value for the next install, and **Change values** on an installed component writes new ones. A component Zeabur OSS cannot install yet says why on its card, and **How to install** shows the commands that print it for Flux or Argo CD.

#### Install and remove components from the Components page

On K3s and RKE2, a cluster administrator installs a component from **Cluster** → **Components**: Zeabur OSS shows each step and the objects it writes, then writes one step at a time and waits for it to be ready, starting with cert-manager. **Manage** continues an unfinished install, or removes a finished one: Zeabur OSS deletes what it installed in reverse order and keeps CRDs and keys. Template updates read the same `catalog.url`. Zeabur OSS downloads Zeabur Catalog from `https://oss-catalog.zeabur.com/v1/` and keeps the last release in the ConfigMap `zeabur-catalog`; set `catalog.url` to serve a mirror to a cluster without internet access.

#### Install components from the command line

`zeabur components install <id>...` installs catalog components the same way **Cluster** → **Components** does, as the pod's service account. It waits until every step and health check is ready, or until `--timeout` passes. A component that something other than Zeabur OSS installed stays as it is.

#### Connect to any service from outside the cluster

`zeaburctl connect <project>/<name>` also reaches a service that is not a database: it forwards a local port to the service's Kubernetes Service and prints `127.0.0.1:<port>`. When the service has several ports, pick one with `<project>/<name>:<port>`.

#### Connect to a database from outside the cluster

`zeaburctl connect <project>/<database>` forwards a local port to any database and prints a connection string on 127.0.0.1. The database page shows the command, and says when your role can't use it.

#### Zeabur Desktop on the release page, with updates

Each release now carries Zeabur Desktop for macOS on Apple silicon (`.dmg`), Windows on x64 (an installer and a portable `.exe`) and Linux on amd64 and arm64 (`.deb`, `.rpm` and `.AppImage`), covered by the release's signed `SHA256SUMS` and attestation. The app checks for a new version when it starts and from **Check for updates**, shows what changed, and installs only when you confirm. The macOS app, the Windows installer and the AppImage update themselves; the others open the release page.

Releases are now signed by this repository's own release workflow, `zeabur-oss/zeabur/.github/workflows/release.yml`. To verify a release, accept that signer as well as the shared workflow that signed earlier releases; [Releases](docs/reference/releases.mdx) shows the command.

#### Dragonfly has no backups

A Dragonfly database no longer has a **Backups** tab. Dragonfly keeps its data in snapshots on its volume and loads the newest one when it starts. A snapshot folder in a bucket is where the store keeps its data, not a separate copy, so Zeabur OSS no longer sets one up or restores a new database from it.

#### Remove zeabur-installer; the chart guards system hosts

`zeabur-installer` and its release archives are gone. To run Zeabur OSS, install the chart on an existing Kubernetes cluster. Setting up a server from nothing moves to Zeatend ([#430](https://github.com/zeabur-oss/zeabur/issues/430)). The cluster page no longer shows installer steps for upgrades, and "How to install" on a missing component prints the `zeaburctl components export` command.

The chart now has the `zeabur-system-hosts` ValidatingAdmissionPolicy that the installer used to apply. Outside namespaces labelled `zeabur.com/platform: "true"`, a new or changed Ingress rule needs a host and an HTTPRoute needs hostnames, and neither can claim the host of Zeabur OSS or Zeabur Identity. It reads those hosts from the release's namespace and from each namespace in `systemHosts.namespaces` (default `zeabur-identity`). Set `systemHosts.enabled: false` to leave it out.

#### Edit or turn off a database's backups

A database's **Backups** tab now has **Edit** and **Turn off backups**. Edit changes the destination, schedule, retention or access keys. The form never shows the saved keys, and leaving them empty keeps them. Turning off stops the schedule and keeps the keys secret and the backups already in the bucket.

#### Force delete a project held by finalizers

When a project stays in Deleting because an object's controller is gone, the banner offers **Force delete**. After you type the project name, Zeabur OSS removes the finalizers from the objects Kubernetes is still waiting on, running as you, and never from the namespace itself. The plan lists each object and finalizer and warns that their controllers won't clean up what they made outside the cluster. For a Kubernetes finalizer such as `kubernetes.io/pvc-protection`, it adds a separate warning to deal with the Pod or node that holds it first.

#### Install with Homebrew

On macOS and Linux, `brew tap zeabur-oss/tap` and then `brew install zeabur-oss/tap/zeaburctl` installs `zeaburctl`, and `brew upgrade` updates it. On a Mac, `brew install --cask zeabur-oss/tap/zeabur-desktop` installs Zeabur Desktop, which keeps updating itself. Both install the signed files of the release and check them against its `SHA256SUMS`, and each new release updates them.

#### Install pre-releases with Homebrew

Pre-releases go to the Homebrew tap's beta channel. `brew install zeabur-oss/tap/zeaburctl-beta` installs the newest pre-release of `zeaburctl`, and on a Mac `brew install --cask zeabur-oss/tap/zeabur-desktop@beta` installs the newest pre-release of Zeabur Desktop. Each conflicts with its normal-release version, so uninstall one before you install the other.

#### Install Falco, System Upgrade Controller and Traefik's Gateway API CRDs

Zeabur OSS now installs components whose releases are manifest files at URLs. It downloads each file and uses it only when its SHA-256 matches the one in Zeabur Catalog. A release is left out when the cluster already has the CRDs it lists in `skipIfPresent`, such as the policy report CRDs that Kyverno installs. Removing a component keeps the CRDs Zeabur OSS wrote, and the removal dialog lists them under **Stays on the cluster**. The cluster where Zeabur OSS runs needs to reach these URLs.

#### One `helm install` for Zeabur OSS and Zeabur Identity

The chart now installs Zeabur Identity with Zeabur OSS, registers Zeabur OSS as its client and makes the client secret, so no `zeabur-identityctl` step comes first. With no `global.domain`, Zeabur OSS is at `zeabur.<ip>.sslip.io` and Identity at `identity.<ip>.sslip.io`, where `<ip>` is the first node's address. Right after the install, a hook Job installs cert-manager from Zeabur Catalog, and both addresses get Let's Encrypt certificates. The install notes print the link that creates the first administrator. Set `identity.enabled=false` to keep an issuer of your own.

#### Change settings of K3s and RKE2 built-in components

The card of a component that K3s or RKE2 installed as a Helm chart, such as Traefik, names the `HelmChartConfig` that changes its settings and links to an example in the docs.

#### A plan dry-runs the pods it starts

A plan that starts or scales up a Deployment or StatefulSet sends one of its Pods as a dry run. A quota, a LimitRange maximum or a Pod Security level that would refuse the pods now refuses the plan at its change. The pods the plan adds, with the LimitRange's default requests, are held against the project's quotas.

#### Zeabur OSS offers Zeabur Catalog's newest templates without an upgrade

When someone opens the template list, at most once every 6 hours, the Zeabur OSS server reads `catalog.json` from Zeabur Catalog's API at `https://oss-catalog.zeabur.com/v1/`, fetches `templates/<id>.json` for each template that changed, and offers those templates in place of the ones it was built with. Zeabur OSS trusts the HTTPS address it fetches from; the files carry no signature. A template that does not read or needs a component this Zeabur OSS does not know is not offered, and the one offered before stays. Components stay as built, and deployed services do not change. Turn it off with the chart's `templateFetch.enabled=false` or `ZEABUR_TEMPLATE_FETCH=false`; `DO_NOT_TRACK` does not turn it off. It reads the same address as component installs, the chart's `catalog.url` or `ZEABUR_CATALOG_URL`, so one setting points both at a mirror. See [Template updates](docs/reference/telemetry.mdx#template-updates).

#### Template room is counted node by node

Whether the cluster has room for a template now comes from Zeabur OSS (`GET /api/v1/cluster/template-rooms`). Each pod must fit on one ready, schedulable node that keeps a tenth of its room free, so room spread over several nodes no longer counts.

#### Zeabur OSS applies its own alert rules and log access

Zeabur OSS now applies the `zeabur-notifications` VMRule when it installs VictoriaMetrics, and the NetworkPolicy that lets Zeabur Proxy read VictoriaLogs when it installs VictoriaLogs. They come from the Zeabur OSS binary, so the rules match the Zeabur OSS version that reads them. `zeaburctl components export` prints them after each component for Helm, Flux and Argo CD installs. When the rules are missing or come from another Zeabur OSS version, **Cluster** → **Notifications** says so and offers **Install rules** or **Update rules**. The rules read the custom resource metrics as `kube_customresource_*`.

### Fixes

- A long list of services no longer makes the page scrollable

#### The Add menu opens a missing component's install dialog

An entry in **New** that needs a component first, such as a database operator or Zeabur Builder, now looks like the other entries and opens that component's install dialog on the Components page. Before, it looked disabled and showed only a `zeaburctl` command.

#### The Backups tab says when WAL archiving fails

A PostgreSQL database whose CloudNativePG `ContinuousArchiving` condition is false used to look like one that was still starting. The Backups tab now shows the operator's message and when archiving began to fail, and the disabled Back up now button says why.

#### Uploading a folder and deploying from Git work with Zeabur Builder v0.2.4 and later

"Review changes" for **Upload a folder** and **Deploy from Git** no longer fails with `spec.source.type: Required value`. Zeabur now writes and reads the Build source in the shape Zeabur Builder v0.2.4 introduced: `spec.source.type` is `git` or `archive`, the repository's credentials are under `spec.source.git`, and the directory and Dockerfile are on `spec.source`. Builds in the old shape are not read; Zeabur Builder v0.2.4 does not take them either.

#### Zeabur Catalog 0.5.5

Zeabur OSS embeds Zeabur Catalog 0.5.5. Its `builder` component installs Zeabur Builder 0.2.3: builds can be capped per cluster, run on build nodes set aside by a taint, and record their steps. Build Jobs get a memory limit.

#### Zeabur Catalog 0.5.6

Zeabur OSS embeds Zeabur Catalog 0.5.6. Velero takes the CA certificate of an S3 store that has its own certificate, such as a self-hosted MinIO. OpenClaw reaches its Browser Sandbox, and the Longhorn node check no longer names zeabur-installer. VictoriaMetrics and VictoriaLogs leave Zeabur OSS's alert rules and log access to Zeabur OSS.

#### Zeabur Catalog 0.6.1

Zeabur OSS embeds Zeabur Catalog 0.6.1 and reads every catalog file with the catalog's own types. A component whose file this version cannot read shows as one that needs a newer Zeabur, and the other components still load.

#### Zeabur reads every Zeabur Catalog release on `/v1/`

Zeabur no longer refuses a Zeabur Catalog release of a newer minor version, such as 0.6.0, with "needs a newer Zeabur". Every release on `/v1/` only adds to the API, so Zeabur reads any of them and leaves out the fields it does not know.

#### Certificate failure shown without a click

The cert-manager message under a domain is open when the certificate failed to issue.

#### Components pick a fixed ClusterIP

Installing a component with an input that takes a fixed ClusterIP, such as `clusterIp` of Zeabur Builder, fills it with the lowest free address in the Service CIDR's static band when it is left empty. The install review shows the address, and a later install keeps it. Before, the input stayed empty, zot got a random address, and nodes could not pull built images.

If you installed Zeabur Builder before this release, its zot Service already has an assigned address that cannot change, so installing it again fails. Run `kubectl -n zot delete service zot` first: the install then creates the Service at the picked address. zot's pod and its images stay.

#### Removing a component that is still in use names what uses it

Removing a component while other objects use it, such as Zeabur Builder with a Build, no longer says the object changed after you reviewed it. The dialog lists what still uses the component and asks you to delete it first, in your language.

#### Removing a component no longer fails when an object is already gone

Removing a catalog component could fail with `404` when helm-controller finished deleting a HelmChart while Zeabur was deleting it again. A removal now leaves alone an object that is already being deleted, and a delete that finds the object gone counts as done.

#### A failed component install no longer fails `helm install`

The Job that installs `components.install` is no longer a Helm hook. `helm install` returns as soon as Zeabur OSS is deployed and prints the admin link, and the Job installs cert-manager after it. The Job retries for about 45 minutes, so a short outage of Zeabur Catalog heals by itself. When it succeeds, it deletes its `cluster-admin` binding. Its pods no longer carry the labels of the Zeabur OSS Service, so the Service never sends requests to them. Before, a catalog that Zeabur OSS could not read failed the release, and Helm printed no admin link.

#### The components Job trusts extraTrustedCA and uses outboundProxy

The `post-install` Job that installs `components.install` now mounts `extraTrustedCA` and sets the `outboundProxy` variables, as the server does. Before, a `catalog.url` behind a private CA or a proxy made the Job fail with `invalid peer certificate: UnknownIssuer`.

#### A Compose variable such as `discovery.type` imports again

Creating an image or built service no longer refuses a runtime variable name that is not a C identifier. Kubernetes judges the name in the plan's dry run, so names such as `discovery.type` from a Compose file plan as before. Build variables keep the stricter rule.

#### Connection string placeholders

A database connection string shows `<password>` while the password is hidden, instead of the text `PASSWORD`.

#### Every create checks the kinds the cluster serves

A plan that creates an object from a form, such as a database, a bucket or a backup, now reads the cluster's API discovery, as a create from YAML already did. A kind the cluster does not serve, for example a database whose operator is not installed, is refused when the plan is made instead of when it is applied. Zeabur OSS no longer keeps its own list of kinds to fall back on. When discovery cannot be read, the plan is refused.

#### A database operator's volumes no longer get volume-backup advice

Missing setup suggested a K8up or Velero volume backup for each volume of a database that an operator runs, such as a CloudNativePG `Cluster` or a `MariaDB`. Copying the files of a running database does not give a consistent backup, and the database has its own backups. These volumes now have no row of their own under Backups and no volume-backup advice. Other volumes keep their advice, and a CloudNativePG database without a `ScheduledBackup` still shows its warning.

#### Delete project tells which backups go with the project

The Delete project review now lists backups kept in object storage inside the project under what goes, with a warning to copy them or switch to another S3 destination first. Before, it always said "Backups in S3" stay, so deleting a project whose database backed up to its own object storage lost every backup. The review shows the backups that stay, and the restore line, only when such backups exist.

#### The Desktop screenshots are taken with Playwright

The Desktop images in the docs come from the pages of the app in Chromium with the app's commands mocked, in English, zh-TW and zh-CN, light and dark. `scripts/docs-shots.sh desktop` takes them.

#### Zeabur Desktop checks for updates again

Check for updates failed with "Could not fetch a valid release JSON from the remote", because the app asked for the newest release and GitHub's newest release skips pre-releases. Zeabur Desktop now looks for the newest release that has an update: a release build takes newer releases, and a pre-release build takes newer pre-releases too. **Check for updates** moves into a small menu beside the language picker, with the version. The answer comes as a notification: up to date, or a short message with **Try again**. A newer version shows an **Update to** button in the sidebar, and its dialog links to the release notes on GitHub.

#### The desktop app uses url 2.5.9

The desktop app now builds with `url` 2.5.9, which fixes RUSTSEC-2026-0592. In 2.5.8, `Url::origin()` on a URL with many nested `blob:` prefixes overflowed the stack.

#### digests.txt lists the images Zeabur OSS runs by default

A release's `digests.txt` now also names the busybox image used for debug containers (`debug index`) and the `alpine/k8s` image used by terminals (`tools index`). Zeabur OSS runs both without publishing them, so a registry mirror built from `digests.txt` alone left terminals stuck in `ImagePullBackOff`. The release checks that each is still served for `linux/amd64` and `linux/arm64`, and `verify` checks that `digests.txt` names the images the code pins. Zeabur OSS does not sign these two.

#### The env editor opens on the main container

A service that has init containers lists its regular containers first, so the environment editor opens on the container that runs the app.

#### Experience program also counts log, terminal and invitation use

With the experience program on, Zeabur OSS's server also sends `feature_used` with `logs_viewed` when a log stream opens, `terminal_opened` when a terminal session is ready and `member_invited` when an invitation succeeds, at most once a day for each.

#### Experience program counts how services, databases and domains are created

With the experience program on, Zeabur OSS's server sends `feature_used` after a successful apply that creates a service (`git`, `upload`, `image` or a catalog `template`), a database or object storage (its kind), or a domain (`generated` or `custom`), at most once a day for each feature and set of values. See the Experience program page for what is sent.

#### Flux and Argo CD commands in the component install dialog

The install dialog on **Cluster** → **Components** shows the `zeaburctl components export` commands that print the component for Flux or Argo CD, for a cluster managed with either. On a cluster without helm-controller, the refusal names the same command.

#### Growing a volume names only the StatefulSet it belongs to

Before you grow a volume, the confirmation says which services the change also affects. It also named a StatefulSet whose name only ended the volume's name, such as `replica` for `data-db-replica-0`. Now it names the StatefulSet that created the volume from its claim template or controls it, and the services that mount it.

#### Components read from Zeabur Catalog 0.5.6

Zeabur OSS reads the components of Zeabur Catalog 0.5.6 again. Their health checks of a Deployment, StatefulSet or DaemonSet name no condition, because kstatus decides when a workload is ready, and Zeabur OSS no longer requires one.

#### The chart installs Zeabur Identity v0.3.3

With Zeabur Identity v0.3.3, a later `helm upgrade` of the chart no longer fails with a conflict on `app.kubernetes.io/managed-by` of the Secret `zeabur-identity-signing-keys`. Zeabur Identity now changes only the keys of that Secret and keeps the labels and annotations Helm set.

#### Public domain choice in the image form

The image form asks whether the new service gets a public domain, and the review says which.

#### Size and Replicas shown in the image form

The image form shows Size and Replicas above "More settings", so the memory limit is no longer hidden.

#### Start a new project member as Developer on the Members page

The invite dialog on the Members page now starts a ticked project at the role the server sends, which is the same role the project's own Members route starts with. It was Viewer before, and a Viewer cannot read logs.

#### Kinds outside their group's preferred version count as served

A kind that its API group serves only at a version other than the preferred one, such as VictoriaMetrics' `VMRule` at `v1beta1` while the group prefers `v1`, no longer shows as not served. Templates and installs that need such a kind now go ahead. Zeabur OSS uses the version kubectl uses: the preferred version when it serves the kind, otherwise the highest-priority version that does.

#### The status light shows a StatefulSet or DaemonSet update until it finishes

After an image change on a StatefulSet or a DaemonSet, the status light said Running while the old pods still served, and the rollout panel said the update was still under way. Both now use the same kstatus rules, so both show the update until every pod runs the new template. A Deployment whose old ReplicaSet still has pods also shows as rolling out. An `OnDelete` StatefulSet still waits for its pods to be deleted, and the rollout panel now shows it as done once every pod was recreated.

#### Template licences as names

The template drawer shows licence names in words instead of the SPDX expression.

#### Members show their passkeys again

The Members page showed `沒有通行密鑰` for every member, also for those who signed in with a passkey. Zeabur read the kind of a `Credential` from `spec.type`, which Zeabur Identity v0.3 no longer writes: the field that is set (`passkey`, `external` or `password`) names the kind. Zeabur now reads that shape. The passkey count, linked accounts, removing a credential or a member, an account reset and the device-bound passkey check for admin AAL3 work again.

#### Memory alert no longer fires on a healthy small server

The Overview divided the memory in use by the whole machine, including the system's, by allocatable memory, which leaves out the system reserve. A new install on a 4 GB server showed "memory used 153%". It now divides by the machine's memory.

#### A MongoDB database shows the user and password the operator wrote

A new MongoDB database names its users Secret `<name>-secrets`, and the database page and `zeaburctl connect` read the Secret the cluster names. A cluster that names none is read at the operator's own default, `percona-server-mongodb-users`, which is where its users really are.

#### A domain with no ready replica is not reachable

The route trace no longer calls a domain reachable while the service has no ready replica.

#### The telemetry command after install keeps the installed version

The `helm upgrade` command that the chart prints to join the experience program now names the release namespace and the installed chart version. Before, it failed outside that namespace, and it upgraded to the latest stable release, so on a pre-release it went back to an older version.

#### Object storage fits its volumes to its disk

A new object storage sets the size and number of its SeaweedFS volumes from the disk size you choose, and growing the disk adjusts them. Before, SeaweedFS made volumes of up to 30 GB, so a store on a small disk had one volume. Every bucket needs volumes of its own, so each upload to a bucket failed with `InternalError`, and PostgreSQL backups to it failed.

#### Zeabur OSS's outbound requests can go through an HTTP proxy

Set `outboundProxy` in the chart to send the requests Zeabur OSS makes itself (images, backups, GitHub) through an `http://` proxy with a `CONNECT` tunnel. Local addresses, `.svc`, `.cluster.local` and the cluster network are never sent to the proxy, and the same addresses are refused as without one.

#### The project overview decodes each object once

Reading a project overview allocates about 22% fewer bytes and 41% fewer times, and runs faster, because each list is decoded straight into its type. Secrets read through the generic path are decoded without their values.

#### Open a replica's YAML from the service page

The replica list under a service's squares links each pod to its YAML, so a person can read why one pod is not ready without leaving the page.

#### Problems describe the pod as it is now

A service that failed its health checks while it started kept a red `健康檢查沒通過` banner and a `需要調整設定` tag on the canvas for up to 10 minutes after its pods were Ready. The Overview counted the same start-up warnings, so a fresh install showed warnings. Zeabur now leaves out an event about a pod from before the pod last became Ready. The service's and the project's event lists still show it. A probe that fails after the pod was Ready still shows the problem.

#### Project deletion with a running database

Deleting a project with a running CloudNativePG database no longer leaves the project `Terminating` for up to 5 minutes. The database is deleted together with its pods before the project's namespace.

#### Registry credentials go only to the token service the registry names, over HTTPS

When Zeabur OSS reads an image's ports and user, it sends the registry's username and password only to the token service in the registry's `WWW-Authenticate` challenge, and only over HTTPS. A token service on a loopback, link-local or private address is refused unless it is on the registry's own host. Redirects of registry requests carry no credentials or token, and a challenge after a redirect is not answered.

#### Remove and add a domain in one review

Removing a domain and adding the same host again in one review now makes one plan. Before, the review failed.

#### Resources form error in your language

The Resources form shows the error for a request above its limit in the interface language.

#### The restore form says what will exist afterwards

Restoring a database makes a second one, and the form now says so: the new database is created, the original keeps running, and services keep using it until you point them to the new one. The new database's page lists the next steps in order, with a link to delete the original.

#### A restore copy fits only when each pod fits on one node

A restored copy used to fit when the nodes' free room added up to what its pods request. Each pod is now placed on one ready node that has its CPU, memory and a free pod slot, the largest pods first. Three nodes with 1 GiB free each no longer report room for a pod that requests 2 GiB.

#### Review step named alike

The component install flow calls its review step "Review changes", and a review row for a whole object is titled by its kind.

#### Add destination opens a drawer

On the Cluster Backups page, Add destination and Edit open the S3 destination form in a drawer with the first field focused, in place of a form below the page where it could not be seen.

#### A secret key change checks who owns each key it writes

Setting one key of a secret no longer fails because Helm, Argo CD or Flux owns another key. Removing a key and setting it again is refused when one of those tools owns it. A key removed in a later change of the same plan is removed.

#### A secret's YAML shows its values, and its keys are edited one at a time

The YAML of a secret is the object as the cluster stores it, with `data` in base64, for a person who may read the secret. In the key editor each value is masked until you press its eye, a copy button copies the decoded value, and a binary value shows its size with a download. Saving sends only the keys you changed. A secret's YAML is planned like any other object's: removing a key from `data` removes it from the secret.

#### Diagnoses and build times follow the server's clock

Project, database, object storage and build reads, and the cluster events' `sinceSeconds`, count time from the server's clock instead of the machine's. On a real cluster nothing changes; a fixed clock (tests, the demo's screenshots) now sees recent events as recent.

#### Ask before closing a setup link that was not copied

Closing the setup link dialog before the link is copied now asks first, with a way back to the link. Copying from the link box counts as a copy. The link is still shown only once.

#### Default domain after a name ending in a digit

The suggested sslip.io domain uses a dashed address when the service name ends in a digit, so the host reads as the right address.

#### A PostgreSQL backup that never ends shows as stalled

A PostgreSQL backup that has run for more than an hour shows as Stalled on the database's Backups tab. The row says that the next backup waits for it, and a Remove button opens a review that deletes it.

#### A name that is already taken says the object exists

Creating a service over an object left behind, such as a `<name>-env` Secret that kubectl did not delete, no longer fails with "changed after the plan was made". The review says the object already exists in the project, so you can delete it or pick another name.

#### Deleting a template service takes what its template made

Deleting a service that a template made also deletes the domain, certificate and volume the template made for it, unless another service still uses them.

#### Times name their time zone

A time shown in your browser's time zone, such as a backup or a restore point, now names the zone, so it can be read beside a schedule written in UTC.

#### Upload a folder says to keep the page open

The **Upload a folder** form now says to keep the page open until the upload finishes, and that an upload that stopped can be sent again from the service.

#### Folder uploads trust the registry's own CA

A folder upload now trusts the CA that Zeabur Builder puts in the Build's upload Secret, so it reaches zot without a CA set in the chart. A failed upload also shows its error and a Retry button on the service overview, not only on the Builds tab.

#### Focus, hidden tabs, small targets and form fields on the web

Links and buttons show the design system's focus outline. Pages behind the object list, the create menu, settings and the project switcher load ahead, and switching projects uses a plain link, so it opens in a new tab too. Log follow and clocks stop while the tab is hidden. Small controls have a 24 by 24 px hit area, and the design system 0.1.5 gives checkboxes, radios and the dock and sidebar buttons the same. A cleared number field no longer writes 0, and trimmed text fields keep the cursor where it was.

#### A built app that doesn't listen on its port says so

When a built service's health check is refused on its port a minute after the container started, Overview says the app isn't listening there and how to fix it: read `PORT`, or listen on `0.0.0.0` instead of `127.0.0.1`. When the image declares another port with `EXPOSE`, that message also offers **Use port …**, which moves the container port, health checks, `PORT` and the port the service's private addresses send traffic to.

#### zeaburctl reads a newer server's answers

`zeaburctl up` against a newer Zeabur OSS server no longer fails on a field or value this version does not know. It reads only the fields it uses, and a problem kind or backup provider state it does not know reads as unknown.

#### zeaburctl reads the API with the server's own types

`zeaburctl doctor`, `up` and `connect` send and read the API's requests and answers as the types the server writes, not as copies of their own. A field the server renames or retypes now stops the build of zeaburctl instead of failing when a command runs. A refusal reads as the server's problem, so a missing permission is named as before.

## 0.2.0 (2026-11-08)

Read [what's new in Zeabur 0.2.0](https://oss.zeabur.com/blog/zeabur-0-2-0) for the highlights.

### Breaking Changes

#### Zeabur and zeabur-proxy no longer take flags for session lengths and proxy limits

`zeabur --session-idle-minutes` and `--session-max-hours`, and `zeabur-proxy --timeout`, `--max-bytes`, `--review-cache`, `--max-inflight` and `--max-inflight-per-person`, with their `ZEABUR_SESSION_*` and `ZEABUR_PROXY_*` environment variables, are removed. The values stay the same: a session ends after one hour idle or twelve hours in all, and the proxy keeps its 30-second timeout, 16 MiB request limit and 10-second review cache. The chart and the installer never set them. If you added one to a Deployment by hand, delete it from its `args` and `env`.

#### The installer no longer renames old component input names

`apply` and `gui` no longer rewrite old input names in the configuration file, and no command reads an old name as the new one. If your `inputs` or `secretFiles` still use an old name, rename the key by hand before you upgrade:

- `builds/zeabur-builder`: `cluster-ip` → `clusterIp`
- `intrusion-prevention/crowdsec`: `bouncer-key` → `bouncerKey`, `lapi-secret` → `lapiSecret`, `registration-token` → `registrationToken`
- `remote-access/tailscale-operator`: `oauth-client-id` → `oauthClientId`, `oauth-client-secret` → `oauthClientSecret`
- `volume-backup/velero`: `s3-url` → `s3Url`, `repository-password` → `repositoryPassword`, `backup-key` → `backupKey`, `file-backup` → `fileBackup`

#### The installer no longer takes over a standalone zot when it installs Zeabur Builder

`container-registry/zot` in `enable` or `disable` is now an unknown component, and `apply` no longer turns a zot that zeabur-installer 0.1.0 or 0.1.1 installed into Zeabur Builder's. If the server has that zot, remove it before you run `apply` with this version. `kubectl -n kube-system get helmchart zot -o jsonpath='{.metadata.annotations.installer\.zeabur\.com/component}'` prints `container-registry/zot` on such a server, and `builds/zeabur-builder` or nothing on any other. Remove `container-registry/zot` from `enable` and `disable`, then run `kubectl -n kube-system delete helmchart zot`, wait until `kubectl -n zot get pods` lists none, and run `kubectl delete namespace zot`. The namespace holds the images zot stored; builds push them again. `apply` then installs Zeabur Builder with its own zot.

#### The installer configuration has no `preset`

`plan` and `apply` refuse a `/etc/zeabur-installer/config.yaml` that still has `preset`; remove the line. A team install takes the catalog's recommended components for its profile, plus Zeabur Builder, Keel and CloudNativePG; `ingress`, `certificates` and `metrics/metrics-server` are always installed. `enable` and `disable` change that list, by capability or component ID.

#### `container-registry/zot` is now `builds/zeabur-builder`

Zeabur Builder and the zot registry it pushes to are one component. Replace `container-registry/zot` with `builds/zeabur-builder` in `enable` and `disable`.

#### A join configuration names the registry `registry`, not `zot`

`node add` prints `registry: {host, clusterIp, ca}`. Run `node add` again to join a node with this installer.

#### API: `installationsProblem` is a `Problem`, and every operation has a verb-first ID

`GET /api/v1/cluster/github-app` returns `installationsProblem` as a whole `Problem` (summary and fix) instead of a string. Every operation in `openapi.yaml` has an explicit camelCase `operationId` (`getProject`, `listProjects`, `getWhoAmI`), so a client generated from the description changes its method names.

### Features

#### Set a project's build memory and CPU

A project's Settings has a Builds section for the memory and CPU one build may use, up to what the largest node has. An empty field uses Zeabur Builder's default. A build that ran out of memory now links to it.

#### Zeabur reads the new Zeabur Catalog format

`zeabur-installer` marks a component untested where the catalog did not test it on the server's distribution and platform, and leaves out a component whose Kubernetes versions do not include the cluster's. Component inputs use the catalog's new names, such as `s3Url`, `fileBackup` and `clusterIp`, in `inputs` of the configuration file. A component or template that needs a release type, Pod Security level or generated value that this build does not know is not offered.

#### Suggest the port an image declares

When Zeabur Builder built a service's image and the image declares ports with `EXPOSE`, the Networking tab of a service with no private address says which ports the image declares and offers **Add a private address on port …** for each TCP port its containers and Services do not use yet. The button plans the same Service as the form; nothing changes until the plan is applied. Builder reports the ports from the version that records them in a Build's `status.exposedPorts`.

#### `zeabur-installer` marks components the catalog did not test on the server's distribution

`plan`, `doctor` and the installer's pages mark a component that was not tested on K3s, RKE2 or KubeSolo as untested, and `plan` installs it with a warning. `doctor` and `apply` run the health checks the catalog ships with each component, and `doctor` prints the catalog's advice when one fails.

#### A release tag may carry a SemVer pre-release part (`v0.1.2-beta.1`)

Such a release is a GitHub pre-release, never the latest, and has its own section here.

#### Add a private address from the Networking tab

A Deployment, StatefulSet or DaemonSet with no Service gets an **Add a private address** form on its Networking tab. It plans a ClusterIP Service named like the service, selecting its pods by `matchLabels` and carrying every port its containers declare, with the port filled in from the readiness probe or a declared port. The `kubectl` command is under **Use kubectl instead**.

#### Zeabur and `zeaburctl` tell people when a newer version is out

The cluster page shows Zeabur's version. Once a day, the browser checks GitHub's releases. When a newer one is out, the page says so and shows how to upgrade for the way Zeabur was installed. It also says when the running version has known security problems. `zeaburctl` prints one line when a newer version is out, at most once a day. Turn the update check off with the installer's review page checkbox or `updateCheck: false`, the chart's `updateCheck.enabled=false`, `DO_NOT_TRACK=1` or `NO_UPDATE_NOTIFIER`. See [Update check](docs/reference/telemetry.mdx#update-check). `GET /api/v1/cluster/zeabur` returns Zeabur's version, whether the update check is on, and how Zeabur was installed.

#### An experience program counts installations and daily active people

Zeabur sends one event the first time each person uses its web interface in a UTC day, and the installer sends one when `apply` starts, finishes or fails. Each event carries a random installation ID, the versions, the profile and the distribution; never domains, host names, IP addresses, names or the contents of the cluster. The installer joins by default: uncheck the box on its review page, pass `--no-telemetry`, set `telemetry: false` or `DO_NOT_TRACK=1`. With Helm, Zeabur stays out until `telemetry.enabled=true` with a `telemetry.installationId`. `ZEABUR_TELEMETRY=debug` prints what would be sent. See [Experience program](docs/reference/telemetry.mdx).

#### On an installed server, `plan` says what `apply` will change

`plan` reads the record that `apply` leaves in `kube-system/zeabur-installer` and starts with `Changes since the last apply`: the K3s, RKE2 or KubeSolo release, the host files that change and what restarts, components added, replaced or no longer updated, and each chart's version, or "values changed" when only its values differ. `plan --json` has the same under `changes`, and the installer page's review step shows it as "Changes to this server". A component that became a default after the last install is listed but installed only when `enable` names it. `plan` and `apply` stop when a newer installer wrote the record, and name the version to use.

#### Personal installs run KubeSolo v1.2.3 and can add databases

`enable: [databases]` adds CloudNativePG on a personal install; it is not a default.

#### The installer fixes the node's name at install

A hostname change, such as Parallels' hostname sync or a cloud renaming a server on reboot, made K3s register a second node with the same address. The installer now writes the name once (`host.nodeName`, else the hostname when it is valid and free, else `node-` and 6 characters derived from `/etc/machine-id`) and refuses to rename an installed node. The installer page has a "Node name" field, read-only once installed. A joining node avoids names already in the cluster.

#### `sources.proxyImage` replaces Zeabur Proxy's image

It is written to the chart as `proxy.image` when VictoriaLogs or VictoriaMetrics is installed. Unset, the chart's own image is used.

#### A `.zip` upload keeps file modes and symbolic links

Zeabur reads the execute bit and symbolic links of entries made on Unix, as a `.tar.gz` upload already kept them. A link that points outside the folder, or an entry under a link, is refused.

### Fixes

#### A failed build says why in a sentence

The build card leads with what went wrong and what to do next, with the builder's output behind Details and its line breaks kept. The services table keeps CPU and Memory on one line.

#### Git and folder services start with port 8080, and a public domain when the cluster has a domain suffix

The add drawers name the service after the repository or folder (or `web` before one is chosen) and, when the cluster has a domain suffix, fill in the public domain from the start. With Railpack the port defaults to 8080, which Zeabur passes as `PORT`, so a website gets a URL without extra steps. With Dockerfile the service starts with no network until a port is filled in. A folder with a Dockerfile switches the build to Dockerfile.

#### Webhooks reach pods on other K3s nodes

Calico on K3s now sends all traffic between nodes through VXLAN. Before, a node reached a pod on another node in the same subnet from its own address, which the baseline network policy blocks, so webhook calls from the API server timed out and `apply` failed. A cluster installed earlier keeps the old setting; Add nodes → Common failures has the command that changes it.

#### Components ask for the memory they were measured to use

On a single node, each default component's memory request follows what it used on a 4 GB K3s server. VictoriaLogs asks for less memory, leaves out Kubernetes' own namespaces and keeps kube-apiserver's audit log.

#### Upgrading an installation that has the VictoriaMetrics operator no longer stops on a field conflict over its CRDs

`zeabur-installer apply` now applies only the `crds/` folders Helm would install, and leaves CRDs a chart makes from its templates to Helm.

#### Doctor says how to delete a Longhorn node that Kubernetes removed

After you remove a worker, Longhorn keeps a node entry for it. `zeabur-installer doctor` used to say the node joined without Longhorn. It now says Longhorn still lists the node and gives the command to delete it. Add and maintain nodes → Remove a node has the full steps.

#### Doctor reports a Deployment scaled to 0

`zeabur-installer doctor` counted a Deployment with no Pods wanted as available, so a component whose Deployments were scaled to 0 passed. It now reports `deployment/<name> is scaled to 0`.

#### Doctor reports a broken workload once

`zeabur-installer doctor` lists an unavailable Deployment or DaemonSet once, under its namespace. Before, it was repeated under every component that installs into that namespace, such as the four in `observability`. A component's passing line now says `charts installed` (and `health checks pass` when the catalog has checks), since its workloads are reported under their namespace.

#### Dragonfly starts on any server and shows its logs

Each size sets a CPU limit, the thread count and `maxmemory` together, so a store no longer exits on servers with more CPUs than its memory allows threads for. Small now needs 384 MiB. Dragonfly's pods are found by the labels its operator sets, so Logs, the terminal and crash diagnosis see them.

#### Signing in from far away takes one redirect less

A page opened without a session goes straight to Zeabur Identity instead of through `/auth/login` first. The API gzips JSON answers from a kilobyte up.

#### Doctor and apply skip pods that have ended

After a full disk the kubelet leaves Completed and Evicted pods behind. `zeabur-installer doctor` and `apply` no longer wait for them to become Ready, so a component whose live pods are Running passes once the disk is free again.

#### A health check waits for the objects it checks to appear

`apply` and `doctor` no longer fail at once with "no matching resources found" when a check covers objects a controller creates after install, such as Longhorn's nodes or Traefik's pods. They wait for at least one to exist, then for its condition, both within the check's timeout.

#### A failed chart install or upgrade stops `apply` and says how to see why

`apply` used to wait 15 minutes and then only report that the chart wasn't ready. It now stops as soon as Helm marks the release failed and tells you to run `helm history` on a machine that has Helm installed and can reach the cluster. The installer doesn't install Helm. Fix the cause and run `apply`, which updates the chart and stops there again. Then run `helm rollback` (or `helm uninstall` if the first install failed) and run `apply` once more. Rolling back first doesn't help: helm-controller upgrades again right away with the chart's old values.

#### Zeabur Identity v0.1.2

A release installs it in place of v0.1.1. It stores the sign-in pages' styles and scripts brotli-compressed, asks for 24Mi of memory instead of 32Mi, and a passkey sign-in no longer ends on "This sign-in expired" when autofill and the **Sign in with a passkey** button both answered ([its release notes](https://github.com/zeabur-oss/identity/releases/tag/v0.1.2)).

#### Containers can signal their own processes on Ubuntu 26.04

On Ubuntu 26.04 with kernel 7.0.0-41 or later, containers on K3s, RKE2 and KubeSolo could not send signals to their own processes, so PostgreSQL and other images that rely on them hung at start. Where `kernel.apparmor_restrict_unprivileged_unconfined` is 1, the installer now writes and loads `/etc/apparmor.d/cri-containerd.apparmor.d` before the cluster starts: containerd's default profile with the rules that let such containers signal and trace each other. On a cluster that is already running, the next `apply` restarts K3s, RKE2 or KubeSolo once. `uninstall --purge` removes the file.

#### A one-node install estimates each component's memory from the catalog's measurement on K3s or RKE2

The review page used the figures measured on kind; the catalog also measures each component on K3s and RKE2, which can differ by tens of MiB.

#### The installer's components page no longer says a component left out for memory is about building apps

Any component a personal install leaves out because the server has too little memory now reads "Needs N MiB of memory, and this server has less".

#### `zeabur-installer apply` moves the redirect URI of Zeabur's OAuth client

It follows a changed `access.zeabur`, as it already did the home URL. It kept the first host's, so signing in to Zeabur at the new host failed with "This app's return address isn't registered".

#### The installer asks about the experience program and the update check on an Options page

They move out of the review page into an Options step between Components and Review. Review lists whether each is on and links back to change it.

#### Plan on a joined node doesn't ask for its own ports to be free

On a node whose `k3s-agent`, `rke2-agent` or `rke2-server` already runs, `plan` says ports 80, 443 and 10250 belong to the running unit, instead of listing them as ports that must be free. `apply` already skipped that check there.

#### A K3s or RKE2 server that runs out of memory stops a pod, not the cluster

`zeabur-installer` keeps memory for the OS and the distribution from pods with the kubelet's `system-reserved` and `kube-reserved`, and evicts pods when less than 400 MiB stays free for 30 seconds or less than 200 MiB at once. A build that runs out of memory fails alone instead of taking down K3s and every pod with it. On RKE2, etcd and kube-controller-manager ask for less memory, so the components still fit a 4 GiB server. The Options step shows how much memory is kept for the system. Running `zeabur-installer apply` again writes the new settings to an existing server and restarts K3s or RKE2; on a worker, run `zeabur-installer join` again.

#### Longhorn's node check passes after apply

Longhorn reports a node whose `dm_crypt` module is not loaded, so `apply` now loads it with `iscsi_tcp` and at every boot.

#### Doctor says how to refresh a Longhorn node's checks

Longhorn's manager reads a node's packages and kernel modules when it starts, so a node's conditions stay `False` after `zeabur-installer apply` fixed the node. `doctor` now tells the reader to restart that node's longhorn-manager Pod after `apply`, with the command.

#### MySQL backups can be set up again

Setting up backups for a MySQL database, or restoring one from a backup, no longer stops with "The cluster does not serve ServiceAccount (v1)".

#### The image is pushed by digest with no `candidate-*` tags left in GHCR


#### The installer chooses components from the configuration file alone

`zeabur-installer plan` no longer reads the install record to choose components: a default the record lacks is installed. The record still shows what `apply` adds and removes.

#### Keep node columns aligned when a node has no disk data

In the node list, a node without disk data leaves the Disk column empty. Before, its CPU and memory moved over by one column and no longer lined up with the other nodes.

#### The baseline network policies use each node's VXLAN address from the first apply

On a new K3s install, `apply` could write the baseline network policies before Calico wrote the node's VXLAN address. The policies then listed the first address of the node's replica network range instead, and `zeabur-installer doctor` reported that they did not let the node's VXLAN address in yet. `apply` and `node sync` now wait up to two minutes for the VXLAN address of every Ready node, and on K3s the policies use only the address Calico gives the node. Both commands leave out a node that isn't Ready, and once that node is Ready, `doctor` asks for another `node sync`.

#### A personal install records its KubeSolo version under `version`

A personal install now keeps the KubeSolo version in the `version` field of the install record, as K3s and RKE2 installs do, and the installer no longer reads the old `kubesolo` field. If you installed a personal server with a beta release, `apply` does not see the version it installed until you copy the field once. On the server, run:

```sh
sudo /var/lib/zeabur-installer/bin/kubectl --kubeconfig /var/lib/kubesolo/pki/admin/admin.kubeconfig \
  -n kube-system patch configmap zeabur-installer --type merge \
  -p "{\"data\":{\"version\":\"$(sudo /var/lib/zeabur-installer/bin/kubectl --kubeconfig /var/lib/kubesolo/pki/admin/admin.kubeconfig -n kube-system get configmap zeabur-installer -o jsonpath='{.data.kubesolo}')\"}}"
```

Running `zeabur-installer apply` again also writes the new field, so you can skip the command if you are about to apply.

#### Plan lists Zeabur's changes too

Under Changes, `plan` now lists the Zeabur and Zeabur Identity releases an upgrade installs, such as `Zeabur  v0.1.1 -> v0.2.0`, and the old and new URL when the Zeabur Identity or Zeabur domain changes. After an upgrade from an installer that didn't record the releases, it shows only the new one.

#### Plan checks the sources paths

`plan` and `apply` stop before changing the host when a `sources` path is missing or is a directory where a file belongs, naming the key, such as `sources.identityctl`.

#### A review that is still loading no longer shows Cancel where the main button appears

While a review loads, its dialog shows Cancel and its main button, disabled until the review is ready. Before, Cancel sat alone where the main button appears, so clicking it quickly closed the review without applying the changes.

#### Zeabur Proxy's image is published with each release

`ghcr.io/zeabur-oss/proxy` is signed and attested with each release, and the chart pins it by digest. 0.1.1 did not publish it, so an installation with VictoriaMetrics or VictoriaLogs left `zeabur-proxy` unable to pull its image.

#### Release notes are the changelog section and a link to the documentation

The digests of the image, each platform's image and the chart are in the signed `digests.txt` asset, as [Releases](docs/reference/releases.mdx) shows.

#### A team install needs 2700 MiB on K3s and 3500 MiB on RKE2

The minimums count what the scheduler counts: the memory requests of the distribution's own pods, of Zeabur, of Zeabur Identity and of the components, on top of the memory kept for the system and the eviction threshold. Below them pods stayed Pending after the install. The requests come from the catalog's measurements, Zeabur's chart and Zeabur Identity's release, not from numbers in the installer.

Components that need room for work, Zeabur Builder, VictoriaMetrics and VictoriaLogs, are left out on a server where they and their work would not fit, as a personal install already does. Zeabur Builder needs 3900 MiB on K3s and 4800 MiB on RKE2. So a 4 GiB server installs K3s or RKE2 without the builder.

An install that already runs is upgraded on a server below the new minimum, with a warning that suggests turning off the crash kernel reserve, and keeps the components it has.

#### Daily users are no longer counted again after Zeabur restarts

`zeabur_active` carries `person`, a hash of the user name and the day under a key derived from the plan key, so someone who uses Zeabur before and after a restart is counted once that day. The user name can't be worked out from it, and the hash changes every day.

#### Template summaries come from Zeabur Catalog

The template list shows each template's summary from the catalogue in English, zh-TW and zh-CN. A template without one shows its description. `GET /api/v1/cluster/templates` returns them as `tagline` and `taglineLocales`.

#### Zeabur asks for 24Mi of memory instead of 32Mi

Zeabur used about 6Mi in a cluster with 35 pods, so the chart's request drops to 24Mi. The limit stays at 128Mi.

#### Zeabur checks for a newer version each time a page opens, and zeaburctl no longer misses it

The cluster page used to ask GitHub from each browser once a day, and a failed request stopped the check for the rest of that day. Now the Zeabur server asks GitHub at most once an hour and keeps the answer, and each page reads it when it opens and hourly while it stays open. People behind one office address no longer share GitHub's limit of 60 requests an hour, and browsers no longer contact GitHub.

`zeaburctl` dropped the answer when a command ended before GitHub replied, and then waited a day to ask again, so quick commands never showed a notice. It now asks on every command and waits at most a second after the command for the answer. When GitHub's limit for the address is used up, it says to set `GH_TOKEN` or `GITHUB_TOKEN`, and sends that token when set.

**Settings** › **About** shows Zeabur's version, and **How to upgrade** there and in the cluster page's notice opens the steps for how Zeabur was installed, with the commands to copy. The new [Upgrade Zeabur](https://oss.zeabur.com/docs/zeabur/upgrade/steps/) page covers zeabur-installer, Helm, Argo CD, Flux and `zeaburctl ui`.

#### A worker that joined before Longhorn is prepared for it

`plan` and `apply` on a joined node now find Longhorn's manager running there and install the iSCSI initiator and NFS client, start iscsid and load iscsi_tcp, as they do on a node that joined with `longhorn: true`. `doctor` on the server names every node whose Longhorn checks of packages, kernel modules or the NFS client fail, and `doctor` on the node checks them too.

#### Upgrading with `helm upgrade --reuse-values` kept the old image

A release chart sets `image.digest` in its values, and `--reuse-values` keeps the last release's values, so the Deployment kept running the previous version. The install guide now upgrades with `--reset-then-reuse-values`; use it when you upgrade from 0.1.1.

#### A chart's CRDs are updated when it upgrades

Before applying a catalog chart, `apply` applies the `crds/` of the chart and its subcharts with server-side apply, so an upgrade such as K8up's no longer leaves its CRDs behind. CRDs are never deleted.

#### The installer closes the CIS gaps kube-bench found that it can fix

`local-path-storage`'s `default` ServiceAccount no longer mounts a token (5.1.5). On RKE2, the server certificates are no longer world-readable (1.1.20), and the kubelet gets the same cipher list and `streaming-connection-idle-timeout=5m` as on K3s (4.2.12).

#### `zeaburctl doctor` no longer warns about Zeabur Identity where nothing needs it

On a personal installation, or a cluster opened only with `zeaburctl ui`, the Zeabur Identity checks are skipped. They still run when a project you can see runs the Zeabur dashboard, or when doctor cannot tell.

#### A container is "crash looping" only by the kubelet's own rule

A ready container that had restarted once showed as crash looping. The status light and the diagnosis now share the kubelet's back-off rule: the container is in `CrashLoopBackOff`, or it has restarted at least twice, its last run lasted under 10 minutes and its current run has not lasted 10 minutes yet. The exit code only picks the wording.

#### A GitHub App Secret with an `api-url` that is not https is refused where it is read

Zeabur answers with "`api-url` must be an https URL" and how to fix it, localized, instead of failing later in Zeabur Builder.

#### The interface answers sooner on a slow connection

A page that takes longer than 100 ms to open shows a progress bar over the old page, and the plan dialog shows its title and "Checking changes…" while its code loads. The project page no longer waits for incidents and suggestions. A read that succeeds takes one request to the Kubernetes API instead of two.

#### Zeabur is smaller and starts with less memory

Zeabur registers its routes without building its OpenAPI document (3.4 MB off the binary, and the 433 KB document no longer kept in memory). It embeds its web files once, brotli-compressed, and decodes a copy only for a browser that does not accept brotli (4.7 MB fewer embedded bytes). Idle HTTP connections close 30 seconds after their last use.

#### Smaller fixes in the interface

In Safari, opening a service's quick look no longer scrolls the project map. A menu pressed before its code arrived no longer closes straight away. The zh-TW and zh-CN interface strings were reworded in everyday speech.

#### The docs say what to use on Windows

Run the Linux `zeaburctl` in WSL; there is no Windows build yet.

#### The API refuses a malformed request body or path as a problem

A request body that wasn't valid JSON, didn't match the request, or came without `Content-Type: application/json` got a plain-text answer, and so did a path parameter that didn't parse. These now get an `application/problem+json` `400` like every other refusal. The detail says where the body is wrong, such as the field `changes[0].op` or a line and column. It no longer lists every value the field accepts. A method a path doesn't take, and `/api` itself, had empty answers. They now get a `405` problem with the `Allow` header, and a `404` problem. A request whose handler panicked got no answer and lost its connection. It now gets an `internal` problem, and the panic's message goes only to the log.

#### Zeabur ships with Zeabur Catalog v0.4.2

On a personal install with less than about 1.7 GiB of memory, VictoriaMetrics and VictoriaLogs are no longer installed. Templates show their summary in English, Traditional Chinese and Simplified Chinese, and the memory they used when idle. A component shows as tested only once the catalog's tests passed on its current file, on the server's Kubernetes distribution and platform. Switching between `single-node` and `multi-node` no longer changes the size of zot's and VictoriaMetrics' volumes, so both keep running. CrowdSec agents come back after their node restarts, and CrowdSec now needs cert-manager. An install created on `multi-node` runs three commands before its first upgrade, as the [catalog's v0.4.0 release notes](https://github.com/zeabur-oss/catalog/releases/tag/v0.4.0) say.

On `multi-node`, the database and storage operators, Reloader and k8up request about what they use, half or less of before, and VictoriaMetrics requests 224 MiB instead of 512 MiB while keeping two weeks of history ([v0.4.1 release notes](https://github.com/zeabur-oss/catalog/releases/tag/v0.4.1)).

Zeabur Builder moves to chart 0.2.1, whose buildkitd always runs in a user namespace and starts again after its cache size or storage class changes. On a `multi-node` cluster whose `kube-system` lets in only its own pods, as K3s's CIS hardening does, `kubectl top` and the Nodes page no longer hang, because metrics-server now lets kube-apiserver in from every node ([v0.4.2 release notes](https://github.com/zeabur-oss/catalog/releases/tag/v0.4.2)).

#### apply says how to undo a failed chart without Helm on the server

When a chart's Helm release is left `failed`, `apply` now prints commands that run Helm inside the cluster, with helm-controller's own image and ServiceAccount: one shows the release's history. The other rolls it back, or uninstalls it when the first install failed. A server installed with zeabur-installer has no Helm, so before this you had to install it or copy the admin kubeconfig to another machine.

If you switched an install from `single-node` to `multi-node` on 0.2.0-beta.0 or beta.1, zot's release may already be `failed`, and the zot command in the catalog v0.4.0 notes doesn't fix it. Run the rollback that `apply` prints, then `apply` again.

#### apply restarts Longhorn's manager on a node it prepares

Longhorn's manager checks a node's packages and kernel modules only when it starts. When `apply` installed them on a node where Longhorn already ran, `doctor` kept reporting the node as not prepared until someone deleted its `longhorn-manager` Pod. `apply` now restarts that Pod after it prepares the node, on the server and on joined nodes. When the upgrade adds Longhorn to a cluster with other nodes, run the new installer's `apply` on each of them too.

#### plan warns when the memory reservation leaves a node short for its Pods

Zeabur 0.2 reserves memory for the system and K3s or RKE2, which shrinks what Pods can request. On a server that was nearly full, Pods could stay `Pending` with `Insufficient memory`, while `plan` reported nothing. On an upgrade, `plan` now compares what each node's Pods already request with what's left for Pods once the reservation applies, and warns and names the node when they don't fit. To make room, delete a service on that node or lower its replicas, move a service to another node, or add a node.

#### Zeabur Proxy leaves query concurrency to VictoriaMetrics and VictoriaLogs

Zeabur Proxy refused a third query from one person, or a seventeenth in all, while others were still running, so the usage tab could show "The metrics store did not respond." It now sends every allowed query on, and VictoriaMetrics and VictoriaLogs queue them under their own limits (`-search.maxConcurrentRequests`, `-search.maxQueueDuration`).

The proxy also no longer reads the namespace to cut history at its creation. The project's name is the boundary, so a new project with a deleted project's name shows its history until the storage's retention drops it. "Delete a project" says how to clear it first.

Logs and usage queries are no longer cut to the last week: they reach as far back as the storage keeps. The chart's `proxy.logs.maxHours` and `proxy.metrics.maxHours` are gone. The proxy also drops its own connection cap and header wait, since only Zeabur can reach it.

When it is stopped, as in a rolling update, the proxy takes no new connection and finishes the queries already under way instead of cutting them.

#### A long variable name on the Variables tab wraps instead of drawing over its value

In the list of a service's variables, a name wider than its column, such as `N8N_ENFORCE_SETTINGS_FILE_PERMISSIONS`, now breaks onto a second line and stays fully readable.

#### Logs say when the container has not started

The Logs tab of a service whose container has not started, such as one still waiting for its image, kept flashing between a loading placeholder and a message that the replica no longer exists. It now says the container has not started, and stays.

#### Usage stops waiting for a metrics API that doesn't answer

The Nodes page, cluster usage and a project's usage give metrics-server five seconds. When kube-apiserver cannot reach it, it answered only after about a minute, and the page showed nothing until then. Now the page shows nodes and requests at once and says usage is unavailable.

### Security

#### Zeabur and Zeabur Proxy no longer write Kubernetes response bodies to their logs

kube-rs logged a response body it could not parse, and some refusal messages, at `WARN`, which the default level shows. Such a body can be a Secret or a list of Secrets, and an admission policy's refusal can quote a Secret's value. Both binaries now drop kube-rs's log lines; Zeabur reports the same errors itself.

#### The form's YAML no longer passes through `sessionStorage`

Going from a form to its YAML kept the YAML, which can hold registry passwords and secret variable values, in `sessionStorage`, which a browser may write to disk to restore a session. It now stays in memory.

## 0.1.1 (2026-10-28)

The first published release. 0.1.0 was never published: zeabur-oss withdrew it in every repository, so everything listed under 0.1.0 in [CHANGELOG.md](https://github.com/zeabur-oss/zeabur/blob/v0.1.1/CHANGELOG.md) ships first in 0.1.1.

### Changed

- Releases are built, signed and attested by the shared release workflow of [zeabur-oss/.github](https://github.com/zeabur-oss/.github). Every signature and attestation names `https://github.com/zeabur-oss/.github/.github/workflows/release.yml@…` as its signer, with `zeabur-oss/zeabur` and the release tag as the certificate's repository and ref; verify with `--certificate-identity-regexp`, `--certificate-github-workflow-repository` and `--certificate-github-workflow-ref` (cosign) or `--signer-workflow` and `--source-ref` (`gh attestation verify`), as the Releases reference shows.
- A release checks that the catalog and Zeabur Identity releases it pins were signed by that same shared workflow.

## 0.1.0 (2026-10-28)

Never published.

### Added

- Projects and services: namespaces as projects, their objects grouped into services through owner and selector references, env and volume references, routes, operator conventions and the labels of Helm, Argo CD and Flux, with every value naming the object and field it came from.
- Diagnoses in plain words for unhealthy services (crash loops, failed Job runs, out of memory, image pulls, probes, unreachable traffic, quotas, scheduling, missing ConfigMaps and Secrets), each with its cause, fix and evidence; gap rules for resource requests and limits and readiness probes.
- Changes as plan, confirm, apply: environment variables, ConfigMap and Secret keys, hostnames, restarts, rollback to an earlier release, scaling, probes, resources, volumes and mounts, edits of an object's YAML, ready-made NetworkPolicies, deletes, adopting a namespace and a project's details. Applies are JSON Patches as the field manager `zeabur`, guarded by `test` operations and a signed plan token.
- Logs (followed live), a terminal in a container, events, CPU and memory now and over time, backups (K8up, Velero, CloudNativePG), NetworkPolicy reachability, and the cluster's nodes, Kubernetes version support and upgrades.
- Install suggestions for missing components from the [Zeabur Catalog](https://github.com/zeabur-oss/catalog), as a `helm` command, a Flux `HelmRelease`, an Argo CD `Application` or a k3s `HelmChart`.
- The web interface in English and Traditional Chinese (zh-TW), embedded in the binaries.
- `zeaburctl ui` (local mode with the kubeconfig) and `zeaburctl doctor` (cluster, Zeabur Identity and component checks as text or JSON).
- `zeabur`, the in-cluster server, with its Helm chart (`deploy/chart/zeabur`) and container image build: sign-in through Zeabur Identity as a confidential OAuth client.
- The HTTP API under `/api/v1`, described by a generated OpenAPI 3.1 document.
- The app template drawer shows what a template's author says to know before deploying it (the catalogue's `security.risks`, with how to contain each), folded under "Before you deploy". The template API (`GET /api/v1/cluster/templates`) carries them as `risks`.
- The installer checks each catalog chart and manifest URL against the catalog's `chartDigest` and `urlDigests` before applying it, and stops on a mismatch. The checked chart goes into the `HelmChart`'s `chartContent`, so helm-controller installs that archive instead of fetching the chart again. A catalog release without digests is installed without this check ([docs/zh-TW/reference/security.mdx](docs/zh-TW/reference/security.mdx)).
- Releases from CI only: the image `ghcr.io/zeabur-oss/zeabur` (linux/amd64, linux/arm64), the chart `oci://ghcr.io/zeabur-oss/charts/zeabur` pinned to the image's digest, and `zeaburctl` for Linux (amd64, arm64) and macOS (arm64), all signed with Sigstore and attested ([docs/reference/releases.md](docs/reference/releases.md)). The chart's `image.digest` value pins any image by content.
- IP limits on a service's Networking tab. "Who can open its domains" lists the allowed addresses in a Traefik `ipAllowList` Middleware (`<ingress>-ip-allow`) that each Traefik Ingress of the service lists first; an `HTTPRoute` refuses it. "Where its pods can connect" makes a `NetworkPolicy` for `Egress` (`<service>-egress-limit`) that keeps the project's pods and cluster DNS and allows the listed `ipBlock` ranges. Both are planned first, have no finalizer and work without Zeabur; the project's `zeabur-project` policy is not touched ([docs](docs/zh-TW/configure/ip-limits.mdx)).
- The installer adds the admission policy `zeabur-system-hosts` with Zeabur: an Ingress or HTTPRoute in a project cannot use Zeabur's or Zeabur Identity's domain, in a rule, in `spec.tls` or through a wildcard, and every rule outside the installer's namespaces must name a host. Routes that already break it stay; the security reference lists how to find them and how to switch the policy to `Warn`.
- Deploy from an uploaded folder: "Upload a folder" in the web interface (drop a folder or a `.zip`) and `zeaburctl up`. The client packs the folder (`.gitignore` and `.dockerignore` applied), Zeabur pushes it to the registry as an OCI artifact with the token of the `Build`'s upload Secret, and a `Build` with `spec.source.archive` builds it ([docs/zh-TW/deploy/upload.mdx](docs/zh-TW/deploy/upload.mdx)). Zeabur keeps no copy, and needs no new rights: a project Developer already may create and patch `Build`s and read Secrets. The changes `uploadToken` and `archiveDigest`, and `POST /api/v1/projects/{p}/builds/{b}/source`.
- `zeaburctl up` sends the archive through Zeabur in the cluster with the kubeconfig's bearer token, so it needs no registry address and no port-forward, and makes the service when it does not exist (`--project`, `--service`, `--port`, `--method`, `--yes`; asked for in a terminal) with the change `createUploadService`, which the web interface sends too. It finds Zeabur at the `url` of the ConfigMap `kube-public/zeabur-info`, which the chart publishes and every signed-in person may read (`--server` or `ZEABUR_SERVER` overrides it; `http://` only for localhost). It sends the token only when it is a JWT whose `iss` is the ConfigMap's `issuer`, so a cloud provider's, ServiceAccount or static token stays home. The server accepts `Authorization: Bearer` on the API when there is no session cookie, only for a token Zeabur Identity issued, acting as the token's holder; changes still carry `Origin` and `Zeabur-Request`.
- `zeaburctl up` runs in local mode when the token is not from Zeabur Identity or the cluster has no `zeabur-info` (an administrator's kubeconfig, a client certificate, a cloud provider's or ServiceAccount token): the same plans and upload run in the process, as in `zeaburctl ui`, and the credentials stay on the computer. It stops before uploading when the cluster serves no Zeabur Builder, and reaches an in-cluster registry through a port-forward. `zeabur-info` also has `registry` and `registryCa` (the CA's ConfigMap) from the chart's `builds`.
- The installer turns on Zeabur Proxy (`proxy.enabled`) when it installs VictoriaLogs, so the Logs tab shows the history of replicas that are gone on a team install.
- A new domain uses an Ingress unless "Add domain" names a Gateway listener.
- Maintenance on an Ingress adds a second Ingress (`<name>-maintenance`) that Traefik ranks first; on an HTTPRoute it sets the backends to weight 0 next to the page server. An HTTPRoute redirect adds one rule at the top.
- The Developer role can manage Traefik Middlewares in its projects.
- `ZEABUR_IDENTITY_PINNED` holds a release tag, Renovate moves it only to newer release tags, and `scripts/release-pins.sh` accepts a tag or a tagged commit.

### Security

- Every request to kube-apiserver carries the person's own credential; Zeabur's service account has no rights and no token, and nothing is impersonated.
- Secret values never appear in listings, YAML, `last-applied-configuration`, plans, MCP answers or logs; they are shown only on an explicit reveal, and a masked value is never written back.
- A write never takes over a field that Helm, Argo CD or Flux owns; a stale plan is refused.
- A strict Content Security Policy (no inline script, Trusted Types, no framing), `Host` checks and same-origin checks on every change, and `Cache-Control: no-store` on every API answer.
- Supply-chain policy: OSI-approved licences, aws-lc-rs as the only cryptographic backend, a seven-day minimum age for new crate and package releases, and a reviewed allowlist for shipped `unsafe` and native code.
