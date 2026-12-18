# Deploy into a project

A project is a namespace. You act with the person's own kubeconfig and rights, so every write is
theirs. Every write goes through one file, a diff the person approves, and a server-side apply of
that same file.

## Steps

1. Get the YAML. For the person's own YAML, use their file with `--field-manager zeabur` in steps
   2 and 3. For a Zeabur Catalog template, export it. Don't write manifests, Compose files or
   Helm commands yourself, and don't choose versions or values:

   ```sh
   zeaburctl templates export miniflux --project shop --context prod --set domain=miniflux.example.com --set clusterIssuer=letsencrypt > miniflux.yaml
   ```

   Ask the person for each value: `domain`, `clusterIssuer` and each field zeaburctl names as
   required. Give each one as `--set name=value`. If a required value is missing, zeaburctl prints
   nothing and names the `--set` option to add. Keep that one file: each export makes new
   passwords for the template's Secret.

   If zeaburctl says on stderr that the cluster lacks a component, install it first:
   `zeaburctl guide components`.

2. Show the person the diff, all of it, and wait for a clear yes:

   ```sh
   kubectl diff --server-side --field-manager zeabur-catalog --context prod -f miniflux.yaml
   ```

3. Apply the same file:

   ```sh
   kubectl apply --server-side --field-manager zeabur-catalog --context prod -f miniflux.yaml
   ```

4. Check the result and report what doctor says:

   ```sh
   zeaburctl doctor --context prod --output json
   ```

## Field managers

- `--field-manager zeabur-catalog` for a template export. A later template upgrade in Zeabur OSS
  then keeps the fields the person changed by hand.
- `--field-manager zeabur` for every other file, such as a component export or the person's own
  YAML.

Each writes the fields as Zeabur OSS does, so the person can later change and remove the objects
in Zeabur OSS. The labels in an export let Zeabur OSS know the objects as its own template or
component. Keep both.

If apply reports a field conflict, another manager owns that field. Stop and ask. Never add
`--force-conflicts` yourself.

## Change what you deployed

Edit the file you applied, then do steps 2 to 4 again with that file.

Don't apply a partial file with `kubectl apply --server-side`: server-side apply removes the
fields that its manager owned and the file leaves out. To change an object you did not deploy:
`zeaburctl guide change`.

## Stop and ask

- Any choice the person has not made: versions, values, domains, sizes, which project.
- A diff that deletes an object, scales to zero or removes a domain. Say what is lost.
- A diff that changes an object whose `metadata.managedFields` names Helm, Argo CD or Flux: they
  put their own values back. Ask whether to change the source they apply from instead.
- An error you cannot explain from its message. Quote it.
