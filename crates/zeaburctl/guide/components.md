# Install a cluster component

A component is cluster software from Zeabur Catalog, such as cert-manager. `components export`
prints what installs it, with the catalogue's pinned versions and values. It does not read the
cluster, so it takes no `--context`.

## Steps

1. Ask which format fits the cluster:

   - `helmchart`: K3s and RKE2 `HelmChart` objects, which helm-controller installs.
   - `flux`: Flux sources and `HelmRelease` objects.
   - `argocd`: Argo CD `Application` objects.
   - `helm`: shell commands with `helm upgrade --install`, for any other cluster.

2. Export it to a file:

   ```sh
   zeaburctl components export cert-manager --format helmchart > cert-manager.yaml
   ```

   You can name more than one component; their output comes one after another. Values the
   component asks for show as `<name>` placeholders. Ask the person for each one and replace it
   first. If K3s or RKE2 has the same component built in, the start of the output says how to
   turn that one off first.

3. Show the person the diff, all of it, and wait for a clear yes. Then apply the same file with
   the field manager `zeabur`:

   ```sh
   kubectl diff --server-side --field-manager zeabur --context prod -f cert-manager.yaml
   kubectl apply --server-side --field-manager zeabur --context prod -f cert-manager.yaml
   ```

   The `helm` format prints shell commands, not objects. Add `--kube-context <context>` to each
   `helm` command and `--context <context>` to each `kubectl` command in it. Show the person the
   whole script, and run it after a clear yes instead of this step.

4. Run `zeaburctl doctor --context prod --output json` and report what it says.

With Flux or Argo CD, the person can commit the file to the repository the tool watches instead.
Make later changes and removals in that file.

## Keep the Namespace objects

Keep the export's Namespace objects. Their `zeabur.com/platform: "true"` label tells Zeabur OSS
that the platform runs there, so project network policies let the component reach the projects.
Their `pod-security.kubernetes.io/*` labels give the component its Pod Security level. Never make
a component's namespace yourself, with `kubectl create namespace` or with YAML of your own; the
export makes it with its labels. If the namespace
exists already, applying the export adds the labels to it.

## Kinds the chart adds

An export can hold objects of kinds that its own chart adds, such as cert-manager's
`ClusterIssuer`. Until the chart is installed, `kubectl diff` and `kubectl apply` fail on them
with "no matches for kind". Split such a file in two:

1. Do steps 3 and 4 with the objects of kinds the cluster knows: the Namespaces, the `HelmChart`
   or release, and its Secrets.
2. Wait for the new kinds:

   ```sh
   kubectl wait --for condition=established crd/clusterissuers.cert-manager.io --context prod
   ```

3. Do steps 3 and 4 with the rest.

Zeabur's own objects for the component, such as its alert rules, come last in the export. Apply
them once the component is installed.

## Change a component's values

For a component that Zeabur OSS installed, set the values under Values in its Manage dialog, or in
`spec.values` of the `HelmChartConfig` with the chart's name in `kube-system`. Zeabur OSS keeps
that `HelmChartConfig`. Don't edit the `HelmChart`: Zeabur OSS writes it again on the next install
or upgrade. To patch the `HelmChartConfig`: `zeaburctl guide change`.
