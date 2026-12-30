#!/usr/bin/env bash
# Deploy from Git as an agent does, with kubectl and the person's kubeconfig only, as
# "Use Zeabur OSS with kubectl" teaches (docs/deploy/kubectl.mdx): push a commit to
# the branch a `Build` follows, wait for the `BuildRun` of that commit, then for the image and the
# rollout, then read the URL from the Ingress and check that it serves the commit. Then a broken
# commit while that release is healthy: the run fails, and its failed step and build pod logs are
# found. The old replica still serves and `rollout status` still passes, so only the run tells.
#
# The admin's KUBECONFIG makes a Git server reached over SSH in its own namespace. Everything in the
# project goes through the person's kubeconfig, a Developer there. Called by scripts/e2e.sh on the
# full profile, which has Zeabur Builder, zot and Keel:
#   scripts/e2e-git.sh <project> <person's kubeconfig>
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
source "$root/scripts/wait.sh"
project=$1
person=$2
service=git-push
# The dev cluster allows Zeabur Builder this host (xtask/src/dev_cluster/full.rs).
git_namespace=zeabur-e2e-git
git_host="git.$git_namespace.svc.cluster.local"
work=$(mktemp -d)
forward=

k() { KUBECONFIG="$person" kubectl -n "$project" "$@"; }

cleanup() {
  [[ -z "$forward" ]] || { kill "$forward" 2>/dev/null; wait "$forward" 2>/dev/null; } || true
  k delete deployment/$service service/$service ingress/$service secret/$service-git \
    builds.builder.zeabur.com/$service --ignore-not-found --timeout=180s >/dev/null || true
  kubectl delete namespace "$git_namespace" --ignore-not-found --timeout=180s >/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

# --- A Git server over SSH, made by the admin -------------------------------------------------------
ssh-keygen -q -t ed25519 -N '' -C git-server -f "$work/host"
ssh-keygen -q -t ed25519 -N '' -C deploy-key -f "$work/key"
kubectl create namespace "$git_namespace" >/dev/null
kubectl -n "$git_namespace" create secret generic keys --from-file=host="$work/host" \
  --from-file=authorized_keys="$work/key.pub" >/dev/null
kubectl apply -f - >/dev/null <<YAML
apiVersion: apps/v1
kind: Deployment
metadata: {name: git, namespace: $git_namespace}
spec:
  selector: {matchLabels: {app: git}}
  template:
    metadata: {labels: {app: git}}
    spec:
      containers:
        - name: git
          image: docker.io/library/alpine:3.22
          command:
            - sh
            - -ec
            - |
              apk add --no-cache git openssh-server >/dev/null
              adduser -D -s /bin/sh git
              sed -i 's/^git:!/git:*/' /etc/shadow
              install -d -o git -g git -m 700 /home/git/.ssh
              install -o git -g git -m 600 /keys/authorized_keys /home/git/.ssh/authorized_keys
              install -m 600 /keys/host /etc/ssh/ssh_host_ed25519_key
              git init -q --bare -b main /srv/site.git
              chown -R git:git /srv/site.git
              exec /usr/sbin/sshd -D -e -o HostKey=/etc/ssh/ssh_host_ed25519_key -o PasswordAuthentication=no
          ports: [{containerPort: 22}]
          readinessProbe: {tcpSocket: {port: 22}, periodSeconds: 2}
          volumeMounts: [{name: keys, mountPath: /keys}]
      volumes: [{name: keys, secret: {secretName: keys}}]
---
apiVersion: v1
kind: Service
metadata: {name: git, namespace: $git_namespace}
spec:
  selector: {app: git}
  ports: [{port: 22}]
YAML
wait_for "$git_namespace" kubectl -n "$git_namespace" rollout status deployment/git --timeout=300s
kubectl -n "$git_namespace" port-forward svc/git 2222:22 >"$work/forward.log" 2>&1 &
forward=$!
host_key=$(cut -d' ' -f1,2 "$work/host.pub")
echo "[127.0.0.1]:2222 $host_key" >"$work/known_hosts"
export GIT_SSH_COMMAND="ssh -i $work/key -o IdentitiesOnly=yes -o UserKnownHostsFile=$work/known_hosts -p 2222"
git init -q -b main "$work/site"
git -C "$work/site" remote add origin ssh://git@127.0.0.1/srv/site.git

# Commits $1 as the Dockerfile and pushes it to main; prints the commit.
push() {
  local site=$work/site
  printf '%s\n' "$1" >"$site/Dockerfile"
  git -C "$site" add -A
  git -C "$site" -c user.name=e2e -c user.email=e2e@zeabur.localhost commit -q -m "$2"
  for _ in $(seq 30); do
    git -C "$site" push -q origin main 2>"$work/push.log" && break
    sleep 1
  done
  git -C "$site" ls-remote origin refs/heads/main | cut -f1
}

dockerfile() { # $1 = the text the site serves
  cat <<DOCKERFILE
FROM docker.io/library/busybox:1.37
RUN mkdir /www && echo '$1' >/www/index.html
USER 65534
EXPOSE 8080
CMD ["httpd", "-f", "-p", "8080", "-h", "/www"]
DOCKERFILE
}

first=$(push "$(dockerfile "zeabur-e2e-git revision one")" "Serve revision one")
[[ -n "$first" ]] || { cat "$work/push.log" >&2; echo "error: the push did not reach the Git server" >&2; exit 1; }

# --- The service, applied by the person ----------------------------------------------------------
# As Zeabur makes a service from Git (crates/zeabur-plan/src/built_service.rs): a deploy key, a
# `Build` that tells Keel of each image, and a Deployment Keel moves to it.
repository="zot.zot.svc:5000/$project/$service"
k apply -f - >/dev/null <<YAML
apiVersion: v1
kind: Secret
metadata:
  name: $service-git
  labels: {builder.zeabur.com/git-credentials: "true", zeabur.com/service: $service}
type: kubernetes.io/ssh-auth
stringData:
  ssh-privatekey: |
$(sed 's/^/    /' "$work/key")
  known_hosts: "$git_host $host_key"
---
apiVersion: builder.zeabur.com/v1alpha1
kind: Build
metadata:
  name: $service
  labels: {zeabur.com/service: $service}
spec:
  builderRef: dockerfile
  source:
    type: git
    git: {url: "ssh://git@$git_host/srv/site.git", ref: main, credentialsRef: {name: $service-git}}
  output: {image: $repository}
  triggers: {pollInterval: 10s}
  notify: [{type: keel, url: "http://keel.keel.svc.cluster.local:9300/v1/webhooks/native"}]
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: $service
  labels: {zeabur.com/service: $service}
  annotations: {keel.sh/policy: force}
spec:
  selector: {matchLabels: {zeabur.com/service: $service}}
  template:
    metadata: {labels: {zeabur.com/service: $service}}
    spec:
      containers:
        - name: $service
          image: $repository:pending
          ports: [{containerPort: 8080}]
          readinessProbe: {httpGet: {path: /, port: 8080}, periodSeconds: 2}
---
apiVersion: v1
kind: Service
metadata:
  name: $service
  labels: {zeabur.com/service: $service}
spec:
  selector: {zeabur.com/service: $service}
  ports: [{port: 80, targetPort: 8080}]
---
apiVersion: networking.k8s.io/v1
kind: Ingress
metadata:
  name: $service
  labels: {zeabur.com/service: $service}
spec:
  rules:
    - host: $service.localhost
      http:
        paths: [{path: /, pathType: Prefix, backend: {service: {name: $service, port: {number: 80}}}}]
YAML

# --- The page's steps, with the person's kubeconfig only -------------------------------------------
# Waits for the `BuildRun` of commit $1 to end ("Wait for a build"); prints its name and phase.
build_of() {
  wait_for "$project" k wait "build/$service" --for=jsonpath='{.status.lastRun.revision}'="$1" --timeout=300s
  local run
  run=$(k get build "$service" -o jsonpath='{.status.lastRun.name}')
  [[ "$(k get buildrun "$run" -o jsonpath='{.status.source.revision}')" == "$1" ]] ||
    { echo "error: buildrun/$run is not the run of $1" >&2; exit 1; }
  wait_for "$project" k wait "buildrun/$run" --for=jsonpath='{.status.completionTime}' --timeout=900s
  echo "$run $(k get buildrun "$run" -o jsonpath='{.status.phase}')"
}

# Checks that the service runs the image of run $1 ("Wait until the new build runs") and that
# its URL serves $2.
serves() {
  local image host
  image=$(k get buildrun "$1" -o jsonpath='{.status.image}:{.status.tags[0]}')
  wait_for "$project" k wait "deployment/$service" \
    --for=jsonpath="{.spec.template.spec.containers[?(@.name==\"$service\")].image}=$image" --timeout=300s
  wait_for "$project" k rollout status "deployment/$service" --timeout=600s
  host=$(k get ingress "$service" -o jsonpath='{.spec.rules[0].host}')
  # The dev cluster's Traefik has no certificate for the host: -k.
  for _ in $(seq 30); do
    curl --max-time 10 -fsSk "https://$host/" 2>/dev/null | rg -qxF "$2" && return 0
    sleep 1
  done
  echo "error: https://$host/ does not serve '$2': $(curl --max-time 10 -sSk "https://$host/" 2>&1)" >&2
  exit 1
}

out=$(build_of "$first")
read -r run phase <<<"$out"
[[ "$phase" == Succeeded ]] || { echo "error: buildrun/$run of $first: $phase" >&2; exit 1; }
serves "$run" "zeabur-e2e-git revision one"
image=$(k get deployment "$service" -o jsonpath='{.spec.template.spec.containers[0].image}')
echo "git: $first built by buildrun/$run, $image serves it"

# --- A broken commit while revision one is healthy -------------------------------------------------
broken=$(push "$(printf '%s\n' 'FROM docker.io/library/busybox:1.37' \
  'RUN echo zeabur-e2e-broken-build && exit 1')" "Break the build")
out=$(build_of "$broken")
read -r failed phase <<<"$out"
[[ "$failed" != "$run" ]] || { echo "error: no new run for $broken" >&2; exit 1; }
[[ "$phase" == Failed ]] || { echo "error: buildrun/$failed of $broken: $phase" >&2; exit 1; }
step=$(k get buildrun "$failed" -o jsonpath='{.status.failedStep.name}')
[[ "$step" == *"RUN echo zeabur-e2e-broken-build"* ]] ||
  { echo "error: buildrun/$failed names the failed step '$step'" >&2; exit 1; }
k logs --selector "builder.zeabur.com/buildrun=$failed" --all-containers --tail=-1 >"$work/build.log"
rg -q zeabur-e2e-broken-build "$work/build.log" ||
  { cat "$work/build.log" >&2; echo "error: the build pod's logs lack the failed command" >&2; exit 1; }
# What the run's failure stops: the old replica is healthy and still serves revision one, so a
# check of the rollout or the URL alone would pass.
[[ "$(k get deployment "$service" -o jsonpath='{.spec.template.spec.containers[0].image}')" == "$image" ]] ||
  { echo "error: the image moved after a failed build" >&2; exit 1; }
k rollout status "deployment/$service" --timeout=10s >/dev/null
curl --max-time 10 -fsSk "https://$service.localhost/" | rg -qxF "zeabur-e2e-git revision one" ||
  { echo "error: revision one is not served after the failed build" >&2; exit 1; }
echo "git: $broken failed in buildrun/$failed at '$step', with its logs; revision one still serves"
