---
name: zeabur
description: Run Zeabur OSS on the person's Kubernetes cluster — deploy a template or YAML into a project, change objects, check health — with kubectl and zeaburctl. Use when the person asks to deploy, change or check something in Zeabur OSS.
---

# Zeabur OSS

Zeabur OSS runs on the person's cluster. A project is a namespace. You act with the person's own
kubeconfig and rights, so every write is theirs.

## Before anything

1. Ask which kubeconfig context to use. Pass it with `--context` to every `kubectl` command and to
   `zeaburctl templates export` and `zeaburctl doctor`.
2. Check that zeaburctl matches the cluster's Zeabur OSS version:

   ```sh
   zeaburctl --version
   zeaburctl doctor --context prod --output json
   ```

   If the versions differ, tell the person and stop. To install zeaburctl:
   https://oss.zeabur.com/docs/zeabur/reference/zeaburctl.md.

## Reading

Read freely with `kubectl get`, `kubectl describe` and `kubectl logs`. `zeaburctl doctor` gives the
cluster's health and what to fix.

Never print a Secret's values. `kubectl get secret -o yaml` or `-o json` shows them, base64-encoded;
to see which keys a Secret has, use `kubectl describe secret`, which shows only their sizes.

## Writing

Every write goes through one file, a diff the person approves, and a server-side apply of that same
file.

1. Get the YAML. For a Zeabur Catalog template, export it; don't write manifests, Compose files or
   Helm commands yourself, and don't choose versions or values:

   ```sh
   zeaburctl templates export miniflux --project shop --context prod --set domain=miniflux.example.com --set clusterIssuer=letsencrypt > miniflux.yaml
   ```

   Ask the person for each value: `domain`, `clusterIssuer` and each field zeaburctl names as
   required. Give each one as `--set name=value`, and keep that one file: each export generates new
   passwords.
2. If zeaburctl says the cluster lacks a component, ask which format fits the cluster (`helmchart`
   for K3s and RKE2, `flux`, `argocd`, or `helm` for any other cluster) and handle its file the
   same way, first:

   ```sh
   zeaburctl components export cert-manager --format helmchart > cert-manager.yaml
   ```

   The `helm` format prints shell commands, not objects. Show the person the whole script, and run
   it after a clear yes instead of steps 3 and 4.

   Keep the export's Namespace objects. Their `zeabur.com/platform: "true"` label tells Zeabur
   OSS that the platform runs there, so project network policies let the component reach the
   projects; their `pod-security.kubernetes.io/*` labels give it its Pod Security level. Never make
   a component's namespace with `kubectl create namespace` or with YAML of your own. If the
   namespace exists already, applying the export adds the labels to it.

   An export can also hold objects of kinds that its own chart adds, such as cert-manager's
   `ClusterIssuer`. Until the chart is installed, `kubectl diff` and `kubectl apply` fail on them
   with "no matches for kind". Split such a file in two. Go through steps 3 to 5 with the objects
   of kinds the cluster knows (the Namespaces, the `HelmChart` or release, its Secrets) first. Wait
   for the new kinds with `kubectl wait --for condition=established crd/<name> --context prod`,
   then go through steps 3 to 5 with the rest.

3. Show the person the diff, all of it, and wait for a clear yes:

   ```sh
   kubectl diff --server-side --field-manager zeabur-catalog --context prod -f miniflux.yaml
   ```

4. Apply the same file:

   ```sh
   kubectl apply --server-side --field-manager zeabur-catalog --context prod -f miniflux.yaml
   ```

   Use `--field-manager zeabur-catalog` for a template export and `--field-manager zeabur` for
   every other file, such as a component export. Each writes the fields as Zeabur OSS does, so the
   person can later change and remove the objects in Zeabur OSS. With `zeabur-catalog`, a later
   template upgrade in Zeabur OSS keeps the fields the person changed by hand. The labels in the
   export let Zeabur OSS know the objects as its own template or component. Keep both.

   If apply reports a field conflict, another manager owns that field. Stop and ask; never add
   `--force-conflicts` on your own.
5. Run `zeaburctl doctor --context prod --output json` and report what it says.

To change what you deployed, edit the file you applied and go through steps 3 to 5 again.

To change an object you did not deploy, patch only the fields you change. Show the person the
patch and the server's dry run of it, and after their yes run the same command without
`--dry-run`:

```sh
kubectl patch deployment api --namespace shop --context prod --patch-file api-patch.yaml --dry-run=server -o yaml
```

A patch keeps the fields it leaves out, but not always the items of a list. For built-in kinds
such as Deployments, the default strategic patch merges `containers`, `env` and `ports` by name. A
custom resource takes only `--type merge` or `--type json`: a merge patch replaces each list it
names, so write the whole list, or change one item with a `--type json` operation.

Don't apply a partial file with `kubectl apply --server-side`: server-side apply removes the fields
its manager owned and left out.

## Stop and ask

- Any choice the person has not made: versions, values, domains, sizes, which project.
- A diff that deletes an object, scales to zero or removes a domain. Say what is lost.
- An object whose `metadata.managedFields` names Helm, Argo CD or Flux: they put their own values
  back. Ask whether to change the source they apply from instead.
- An error you cannot explain from its message. Quote it.

## Docs

Each page has a Markdown copy at the same address with `.md`:

- Templates: https://oss.zeabur.com/docs/zeabur/deploy/templates.md
- zeaburctl: https://oss.zeabur.com/docs/zeabur/reference/zeaburctl.md
- Objects and YAML: https://oss.zeabur.com/docs/zeabur/configure/objects-yaml.md
- Diagnosis: https://oss.zeabur.com/docs/zeabur/cluster/diagnosis.md
