# Install Zeabur OSS

Zeabur OSS runs on Kubernetes. Zeabur Identity signs people in with passkeys. Both come from one
Helm chart, `oci://ghcr.io/zeabur-oss/charts/zeabur`.

## First

1. Ask the person for the server's address and how to reach it over SSH, or for the kubeconfig
   context of an existing cluster.
2. Check the server or the cluster first, and tell the person what you found.
3. Before each change to the server or the cluster, say what you will do and wait for a yes.
4. The version to install is the one `zeaburctl --version` prints, without a leading `v`, such as
   `0.3.13`. Always give `--version` to Helm. In the steps below, `<version>` is that version.

These stay with the person:

- Getting the server and paying for it.
- DNS records for their own domain.
- Opening the admin link and making the passkey. Never open that link yourself: the person makes
  the passkey on their own device.

## Choose the path

- A Linux server without Kubernetes: "New server" below. Zeatend sets up K3s.
- A server or cluster that runs Kubernetes 1.30 or later: "Existing cluster" below.

## New server

The server needs a public IP address, ports 80 and 443 open to the internet, root over SSH, and at
least 30 GiB of disk. Memory: at least 2 GiB for images, templates and databases; at least 4 GiB
to build from Git; 8 GiB to build often or run CI/CD. Run the commands as root on the server
(`sudo -i` first if you sign in as another user).

1. Zeatend sets up K3s on the server. If `zeatend` is missing, install it. The block checks the
   file against the project's checksum:

   ```sh
   version=$(basename "$(curl -fsSLo /dev/null -w '%{url_effective}' https://github.com/zeabur-oss/zeatend/releases/latest)")
   arch=$(uname -m | sed 's/x86_64/amd64/; s/aarch64/arm64/')
   curl -fsSLO "https://github.com/zeabur-oss/zeatend/releases/download/$version/zeatend-$version-linux-$arch.tar.gz" &&
     curl -fsSLO "https://github.com/zeabur-oss/zeatend/releases/download/$version/SHA256SUMS" &&
     sha256sum --ignore-missing -c SHA256SUMS &&
     tar -xzf "zeatend-$version-linux-$arch.tar.gz" zeatend &&
     install -m 0755 zeatend /usr/local/bin/zeatend &&
     zeatend --version
   ```

   `zeatend guide` says what each Zeatend step does, and what to do when `zeatend plan` shows
   `FAIL`.

2. Get Helm 4 and `zeabur-identityctl`. Each block checks the file against the project's
   checksum:

   ```sh
   arch=$(uname -m | sed 's/x86_64/amd64/; s/aarch64/arm64/')

   helm=$(curl -fsSL https://get.helm.sh/helm-latest-version)
   curl -fsSLO "https://get.helm.sh/helm-$helm-linux-$arch.tar.gz" &&
     curl -fsSLO "https://get.helm.sh/helm-$helm-linux-$arch.tar.gz.sha256sum" &&
     sha256sum -c "helm-$helm-linux-$arch.tar.gz.sha256sum" &&
     tar -xzf "helm-$helm-linux-$arch.tar.gz" --strip-components=1 "linux-$arch/helm" &&
     install -m 0755 helm /usr/local/bin/helm &&
     helm version --short

   ctl=$(basename "$(curl -fsSLo /dev/null -w '%{url_effective}' https://github.com/zeabur-oss/identity/releases/latest)")
   base="https://github.com/zeabur-oss/identity/releases/download/$ctl"
   curl -fsSLO "$base/zeabur-identityctl-$ctl-linux-$arch.tar.gz" &&
     curl -fsSLO "$base/SHA256SUMS" &&
     sha256sum --ignore-missing -c SHA256SUMS &&
     tar -xzf "zeabur-identityctl-$ctl-linux-$arch.tar.gz" zeabur-identityctl &&
     install -m 0755 zeabur-identityctl /usr/local/bin/zeabur-identityctl &&
     zeabur-identityctl --version
   ```

   `helm version --short` must show `v4`.

3. Choose the domain as "Domain" below shows, and set `DOMAIN` on the server.

4. Set up Kubernetes. `zeatend plan` changes nothing. If a line says `FAIL`, fix what it says
   first:

   ```sh
   zeatend plan
   ```

   With no `FAIL`, ask the person, then install K3s. If the SSH session drops, the install keeps
   running; run `zeatend apply` again to follow it:

   ```sh
   zeatend apply
   ```

5. Let the cluster trust sign-in. This writes Zeatend's configuration with the setting that
   `zeabur-identityctl` prints, and the second `zeatend apply` restarts K3s with it:

   ```sh
   export KUBECONFIG=/etc/rancher/k3s/k3s.yaml
   mkdir -p /etc/zeatend
   authn=$(mktemp)
   zeabur-identityctl kube-config --issuer "https://identity.$DOMAIN" --distro k3s --discovery public > "$authn" && {
     printf 'distribution: k3s\napiServer:\n  authenticationConfig:\n'
     sed 's/^/    /' "$authn"
   } > /etc/zeatend/config.yaml &&
     zeatend apply
   ```

   Ignore the steps that `zeabur-identityctl` prints to install the setting by hand: Zeatend does
   it. If it prints an error, the Zeatend configuration stays as it was and `zeatend apply` does not
   run. Fix the error, then run the block again.

6. Install Zeabur OSS as "Helm install" below shows. Skip "Let the cluster trust sign-in" there.
   In a new SSH session, run `export KUBECONFIG=/etc/rancher/k3s/k3s.yaml` first. On the server,
   write `k3s kubectl` for `kubectl`.

## Existing cluster

The cluster needs Kubernetes 1.30 or later, an Ingress controller that is the default IngressClass
(such as the Traefik in K3s and RKE2), and ports 80 and 443 open to the internet. The computer
needs `kubectl`, Helm 4 and `zeabur-identityctl`. Use the person's context: add
`--kube-context <context>` to each `helm` command and `--context <context>` to each `kubectl`
command, and set `KUBECONFIG` for `zeabur-identityctl` when the context is not the current one.

1. Choose the domain as "Domain" below shows.
2. Let the cluster trust sign-in. On K3s, this prints the configuration and where to put it:

   ```sh
   zeabur-identityctl kube-config --issuer "https://identity.$DOMAIN" --distro k3s --discovery public
   ```

   On RKE2, use `--distro rke2`. After the person's yes, follow the printed steps on each server
   node. The cluster accepts the tokens once Zeabur Identity is up.
3. Install as "Helm install" below shows.

## Domain

Zeabur OSS opens at `zeabur.<domain>`, and Zeabur Identity at `identity.<domain>`. Without a
domain of their own, use the server's public IP address with sslip.io, which needs no DNS record:

```sh
DOMAIN=203.0.113.10.sslip.io
```

With their own domain, such as `example.com`, the person points `zeabur.example.com` and
`identity.example.com`, or `*.example.com`, at the Ingress controller. Then `DOMAIN=example.com`.

## Helm install

```sh
helm install zeabur oci://ghcr.io/zeabur-oss/charts/zeabur \
  --version <version> \
  --namespace zeabur --create-namespace \
  --set global.domain="$DOMAIN"
```

On clusters other than K3s and RKE2 (such as KubeSolo, EKS, GKE, AKS and kind), add
`--set helmController.enabled=true`. Don't set it on K3s or RKE2.

The chart installs Zeabur OSS in `zeabur`, Zeabur Identity in `zeabur-identity`, and cert-manager
with the ClusterIssuer `letsencrypt`. A Job installs cert-manager after `helm install` returns; it
takes a few minutes.

`helm install` prints the link that makes the first admin account. It works once and expires in
24 hours. Give the person the link and Zeabur OSS's address, `https://zeabur.<domain>`. If the
browser warns about the certificate, wait a minute and reload. If the link expired, `helm install`
also printed the command that makes a new one.

## If something goes wrong

| What you see | What to check |
|---|---|
| Zeabur OSS does not open | `kubectl -n zeabur rollout status deployment/zeabur`, then DNS, the Ingress class, and ports 80 and 443 |
| The certificate stays not ready | `kubectl get certificate -A`. Let's Encrypt cannot reach port 80, or the sslip.io address is not the public IP address |
| `kubectl -n zeabur get job zeabur-components` shows `Failed` | `kubectl -n zeabur logs job/zeabur-components --all-containers`. Fix the cause, then `helm uninstall zeabur -n zeabur` and `helm install` again |
| That Job stays `Running`, and `kubectl -n kube-system get jobs` shows no `helm-install-cert-manager` | No helm-controller runs. `helm uninstall zeabur -n zeabur`, then `helm install` again with `--set helmController.enabled=true` |
| The cluster already had cert-manager | The install leaves it as it is. It needs a ClusterIssuer named `letsencrypt`, or set `ingress.clusterIssuer`, `identity.ingress.clusterIssuer` and `domains.clusterIssuer` to the person's issuer |
| Every page says the person is not signed in to the cluster | kube-apiserver does not accept the tokens yet. Check "Let the cluster trust sign-in" |

## Next

`zeaburctl guide check` checks the new cluster. `zeaburctl guide deploy` deploys into it. To
install other components: `zeaburctl guide components`.
