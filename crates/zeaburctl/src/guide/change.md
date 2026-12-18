# Change an object you did not deploy

To change what you deployed yourself, edit its file: `zeaburctl guide deploy`.

For any other object, patch only the fields you change. Don't apply a partial file with
`kubectl apply --server-side`: server-side apply removes the fields that its manager owned and the
file leaves out.

## Steps

1. Read the object and its managers:

   ```sh
   kubectl get deployment api --namespace shop --context prod -o yaml --show-managed-fields
   ```

   If `metadata.managedFields` names Helm, Argo CD or Flux, stop. They put their own values back.
   Ask the person whether to change the source they apply from instead.

2. Write a patch file with only the fields you change, such as `api-patch.yaml`.

3. Show the person the patch and the server's dry run of it, and wait for a clear yes:

   ```sh
   kubectl patch deployment api --namespace shop --context prod --patch-file api-patch.yaml --dry-run=server -o yaml
   ```

4. Run the same command without `--dry-run=server`:

   ```sh
   kubectl patch deployment api --namespace shop --context prod --patch-file api-patch.yaml
   ```

## Lists in a patch

A patch keeps the fields it leaves out, but not always the items of a list.

- Built-in kinds, such as Deployments, take the default strategic merge patch. It merges
  `containers` and `env` by `name`, and container `ports` by `containerPort`.
- A custom resource takes only `--type merge` or `--type json`. A merge patch replaces each list
  it names, so write the whole list. To change one item, use a `--type json` operation.

## Stop and ask

- A dry run that deletes an object, scales to zero or removes a domain. Say what is lost.
- A field conflict. Never add `--force-conflicts` yourself.
- An error you cannot explain from its message. Quote it.
