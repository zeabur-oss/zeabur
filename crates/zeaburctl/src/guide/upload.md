# Upload a folder

`zeaburctl up` uploads a folder to a service and builds it. It acts with the person's kubeconfig
through the Kubernetes API, with the same change plans as the web interface.

## Steps

1. Ask the person for the project and the service name. The project must exist; `up` does not
   make projects.
2. If the service does not exist, `up` makes it. Ask the person first: the build method
   (`railpack`, the default, or `dockerfile`) and the port the app listens on. Without a port, the
   service takes no connections.
3. After a clear yes, run:

   ```sh
   zeaburctl up ./site --project shop --service site --context prod
   zeaburctl up ./site --project shop --service site --context prod --port 3000 --method dockerfile --yes
   ```

   Run the first form for a service that exists; it keeps the service's build settings. Run the
   second form to make a new one.

4. `up` prints its progress on stderr. With `--output json`, it prints the `BuildRun` it started
   on stdout (see `zeaburctl guide output`). Follow the build with
   `kubectl get buildruns.builder.zeabur.com <buildRun.name> --namespace shop --context prod`.

## Without a terminal

An agent runs `up` without a terminal, so `up` asks nothing. A missing value exits 4 and names
the flag:

- Give `--service`. Give `--project` too, unless the context sets a namespace.
- `up` makes a missing service only with `--yes`. Ask the person first, then add `--yes`.

## What it needs

- Zeabur Builder in the cluster. Without it, `up` stops before it uploads. Deploy an image
  instead.
- The `zeabur-info` ConfigMap in `kube-public`, which the Zeabur OSS chart makes. Without it, `up`
  cannot make a new service and does not forward a port to the registry.
- For a registry inside the cluster, `get services`, `list endpointslices`, and `get` and `create`
  on `pods/portforward` in the registry's namespace. A Developer in any project has them.

## What it sends

- The files that `.gitignore` and `.dockerignore` leave out are not sent, and neither is `.git`.
- The limits are 256 MiB compressed and 1 GiB unpacked.
- A service that builds from Git takes no upload; `up` stops and changes nothing.
