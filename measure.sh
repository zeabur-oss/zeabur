#!/usr/bin/env bash
# Disposable GitHub runner only. Run from the matrix checkout under nix develop.
set -euo pipefail
: "$RUNNER_TEMP" "$RESULTS" "$MEASURE_REF" "$MEASURE_SHA" "$ZEABUR_CATALOG_API"
[[ $GITHUB_ACTIONS == true && $RUNNER_OS == Linux && -n $IN_NIX_SHELL ]]
# shellcheck source=scripts/lib.sh
source scripts/lib.sh
# shellcheck source=scripts/wait.sh
source scripts/wait.sh

work=$(mktemp -d "$RUNNER_TEMP/files.XXXXXXXX")
export work KUBECONFIG="$PWD/target/dev-cluster/kubeconfig" NODE=k3d-zeabur-dev-server-0
export ZEABUR_CATALOG_URL="file://$ZEABUR_CATALOG_API/"
mkdir -p "$RESULTS"
report=$RESULTS/summary.md
route=unknown
files=crates/zeabur-api/src/projects/bucket_files.rs
# main also contains forward_to for local mode. Check which path in-cluster uses.
if grep -q 'let forward = forward_to(' "$files"; then
  route=port-forward
elif grep -q 'Route::Direct => None' "$files" &&
     grep -q 'gateway_route: cluster::s3::Route::Direct' crates/zeabur-api/src/lib.rs; then
  route=Service
fi
printf '### %s · %s · %s\n\n' "$MEASURE_REF" "$MEASURE_SHA" "$route" | tee "$report"
if [[ $MEASURE_REF == main && $route != Service || $MEASURE_REF == fix/upload-target && $route != port-forward ]]; then
  echo '**Warning** The checkout no longer matches the expected transport.' | tee -a "$report"
fi
spec=web/e2e/full/measure-bucket.spec.ts
[[ ! -e $spec && ! -e $KUBECONFIG ]]
if k3d cluster get zeabur-dev >/dev/null 2>&1; then
  echo 'Refusing to reuse zeabur-dev.' >&2
  exit 1
fi

diagnostics() {
  docker logs --tail 80 "$NODE" 2>&1 || :
  [[ -s $KUBECONFIG ]] || return 0
  kubectl --request-timeout=5s get pods -A -o wide || :
  kubectl --request-timeout=5s get events -A --sort-by=.lastTimestamp | tail -40 || :
  for ns in zeabur zeabur-identity seaweedfs-operator files-test; do
    for pod in $(kubectl --request-timeout=5s -n "$ns" get pods -o name); do
      kubectl --request-timeout=5s -n "$ns" logs "$pod" --all-containers --tail=35 --prefix || :
      kubectl --request-timeout=5s -n "$ns" logs "$pod" -p --all-containers --tail=35 --prefix 2>/dev/null || :
    done
  done
}

finish() {
  local status=$?
  set +e
  if ((status != 0)) || [[ -f $RESULTS/warnings ]]; then
    printf '\nExit %s. See runner logs for diagnostics.\n' "$status" >>"$report"
    diagnostics >&2
  fi
  rm -f "$spec" "$work/cookie" "$work/ready-header"
  if [[ -f $work/creating ]]; then
    timeout 80 scripts/dev-cluster.sh down || k3d cluster delete zeabur-dev
  fi
  exit "$status"
}
trap finish EXIT
trap 'exit 130' INT TERM

# Keep xtask's image, registry, ports, chart and Identity setup. Its cluster
# create has no resource options. Interpose only on that command on this runner.
export K3D_BIN
K3D_BIN=$(command -v k3d)
cat >"$work/k3d" <<'K3D'
#!/usr/bin/env bash
set -euo pipefail
if [[ $1 != cluster || $2 != create ]]; then exec "$K3D_BIN" "$@"; fi
[[ $3 == zeabur-dev ]]
touch "${work:?}/creating"
"$K3D_BIN" "$@" --servers 1 --agents 0 --servers-memory 2g
docker update --cpus 2 --memory 2g --memory-swap 2g "$NODE"
docker inspect "$NODE" | jq '.[0] | {image:.Config.Image, id:.Id, pid:.State.Pid,
  limits:(.HostConfig | {NanoCpus,Memory,MemorySwap})}' | tee "$RESULTS/node.json"
jq -e '.limits == {NanoCpus:2000000000,Memory:2147483648,MemorySwap:2147483648}' "$RESULTS/node.json"
K3D
chmod +x "$work/k3d"
# Build only Zeabur, as --zeabur-image lets us leave the optional metrics proxy off.
export BUILDX_NO_DEFAULT_ATTESTATIONS=1
scripts/build-image.sh docker.io/library/zeabur:dev
PATH="$work:$PATH" scripts/dev-cluster.sh up --zeabur-image docker.io/library/zeabur:dev
cat "$RESULTS/node.json"
kubectl get nodes -o json | jq -e --arg node "$NODE" '(.items | length) == 1 and .items[0].metadata.name == $node'
kubectl -n zeabur get deployment zeabur -o json |
  jq -e '.spec.template.spec.containers[] | select(.name=="zeabur") | .resources' | tee "$RESULTS/resources.json"
[[ $(jq -r .limits.memory "$RESULTS/resources.json") == "$(yq '.resources.limits.memory' deploy/chart/zeabur/values.yaml)" ]]

# Same Helm generator and pinned component API as xtask/src/dev_cluster/catalog.rs.
operator=seaweedfs-operator
cargo run -q --locked -p zeabur-catalog --example install -- \
  "$ZEABUR_CATALOG_API/components/$operator.json" >"$work/operator.sh"
(cd "$work" && bash -euo pipefail operator.sh)
kubectl label ns "$operator" zeabur.com/platform=true --overwrite
wait_for "$operator" kubectl -n "$operator" rollout status deployment/seaweedfs-operator --timeout=240s
wait_for "$operator" kubectl wait --for=condition=Established --timeout=90s crd/seaweeds.seaweed.seaweedfs.com
wait_for "$operator" kubectl -n "$operator" wait --for=condition=Ready certificate/seaweedfs-operator-webhook-cert --timeout=120s
for kind in mutating validating; do
  wait_for "$operator" kubectl wait --for=jsonpath='{.webhooks[0].clientConfig.caBundle}' \
    "${kind}webhookconfiguration/seaweedfs-operator-${kind}-webhook-configuration" --timeout=120s
done
kubectl create ns files-test
kubectl label ns files-test zeabur.com/project=true
project() { kubectl -n files-test "$@"; }
# The two generated template inputs from templates/seaweedfs/template.yaml.
project create secret generic seaweedfs-secrets --from-literal=access-key="$(openssl rand -hex 16)" \
  --from-literal=secret-key="$(openssl rand -base64 32 | tr '+/' '-_' | tr -d '=')"
project apply -f "$ZEABUR_CATALOG/templates/seaweedfs/manifests.yaml"
wait_for files-test project wait --for=condition=Ready seaweeds.seaweed.seaweedfs.com/files --timeout=360s
wait_for files-test project rollout status deployment/files-s3 --timeout=180s
# store_user("files") and bucket("files", "uploads") in zeabur-modules.
project apply -f - <<'YAML'
apiVersion: seaweed.seaweedfs.com/v1
kind: S3Identity
metadata: {name: files-app}
spec: {seaweedRef: {name: files}}
---
apiVersion: seaweed.seaweedfs.com/v1
kind: S3Credentials
metadata: {name: files-app}
spec: {seaweedRef: {name: files}, identityRef: {name: files-app}}
---
apiVersion: seaweed.seaweedfs.com/v1
kind: S3Policy
metadata: {name: files-app}
spec:
  seaweedRef: {name: files}
  statements: [{effect: Allow, actions: ["s3:*"], resources: ["*"]}]
---
apiVersion: seaweed.seaweedfs.com/v1
kind: S3PolicyBinding
metadata: {name: files-app}
spec:
  seaweedRef: {name: files}
  policyRef: {name: files-app}
  subjects: [{kind: S3Identity, name: files-app}]
---
apiVersion: seaweed.seaweedfs.com/v1
kind: Bucket
metadata: {name: files-uploads}
spec:
  seaweedRef: {name: files}
  name: uploads
  reclaimPolicy: Delete
  access: [{user: files-app, actions: [Read, Write, List, Tagging]}]
YAML
for obj in s3identities/files-app s3policies/files-app s3policybindings/files-app s3credentials/files-app buckets/files-uploads; do
  wait_for files-test project wait --for=jsonpath='{.status.phase}'=Ready "$obj" --timeout=180s
done
project get deployment files-s3 -o jsonpath='{.spec.template.spec.containers[*].image}' | tee "$RESULTS/gateway-image.txt"

# dev-cluster uses the in-cluster web server. A Kubernetes bearer token by
# itself cannot sign in there. Use the same passkeys and invitation as roles.spec.ts.
cat >"$spec" <<'TS'
import { writeFileSync } from "node:fs"
import { test, expect } from "../fixtures.ts"
import { invite, signInAdmin, member } from "./members.ts"
test("sign in as the Files developer", async ({page, browser}) => {
  test.setTimeout(180_000)
  await signInAdmin(page, process.env.ZEABUR_E2E_ADMIN_LINK!)
  const link = await invite(page, "files-dev", [{project: "files-test", role: "developer"}])
  const dev = await member(browser, link, "files-dev", process.env.ZEABUR_E2E_URL!)
  const base = "/api/v1/projects/files-test/object-storage/files/buckets/uploads"
  await expect.poll(async () => (await dev.request.get(base + "/objects")).status(),
                    {timeout: 60000}).toBe(200)
  const cookies = await dev.context().cookies(process.env.ZEABUR_E2E_URL!)
  const session = cookies.find(c => c.name === "__Host-zeabur")
  if (!session) throw Error("No Developer session")
  writeFileSync(process.env.work + "/cookie", "Cookie: " + session.name + "=" + session.value + "\n",
                {mode: 0o600})
  await dev.context().close()
})
TS
state=$PWD/target/dev-cluster
export ZEABUR_IDENTITY_ISSUER=https://identity.localhost ZEABUR_E2E_URL=https://zeabur.localhost
export NODE_EXTRA_CA_CERTS="$state/tls/ca.crt"
# As in scripts/e2e-browser.sh. Only the admin invites, only the Developer measures.
(
  export ZEABUR_E2E_ADMIN_LINK ZEABUR_E2E_SPKI
  ZEABUR_E2E_ADMIN_LINK=$("$state/identityctl" invite --username files-admin --admin)
  ZEABUR_E2E_SPKI=$(for host in identity.localhost zeabur.localhost; do
    openssl s_client -connect 127.0.0.1:443 -servername "$host" </dev/null 2>/dev/null |
      openssl x509 -pubkey -noout | openssl pkey -pubin -outform der | openssl dgst -sha256 -binary | base64
  done | paste -sd,)
  cd web
  bun run e2e -c playwright.full.config.ts --reporter=line --trace=off --output="$work/browser" measure-bucket.spec.ts
)
# A fresh unprivileged SA for the apiserver's public /readyz. Never pass the
# admin client certificate to a timed request.
project create sa ready-probe
project create token ready-probe --duration=1h | sed 's/^/Authorization: Bearer /' >"$work/ready-header"
kubectl config view --minify --raw -o jsonpath='{.clusters[0].cluster.certificate-authority-data}' |
  base64 -d >"$work/kube-ca"
export KUBE_URL
KUBE_URL=$(kubectl config view --minify -o jsonpath='{.clusters[0].cluster.server}')
docker top "$NODE" -eo pid,comm >"$work/processes" || echo "No k3s process listing" >&2
python3 -u - <<'PY'
"""The measurement client runs outside the constrained node. All clocks are monotonic."""
import concurrent.futures as cf
import hashlib
import json
import math
import os
from pathlib import Path
import random
import subprocess as sp
import threading
import time

out = Path(os.environ["RESULTS"])
tmp = Path(os.environ["work"])
size = 1_000_000_000
clock = time.monotonic
origin = os.environ["ZEABUR_E2E_URL"]
api = origin + "/api/v1/projects/files-test"
bucket = api + "/object-storage/files/buckets/uploads"
http = ["curl", "-sS", "--noproxy", "*", "--connect-timeout", "4", "--http1.1"]
dev = http + ["--resolve", "zeabur.localhost:443:127.0.0.1", "--cacert",
              os.environ["NODE_EXTRA_CA_CERTS"], "-H", "@" + str(tmp/"cookie"),
              "-H", "Origin: " + origin, "-H", "zeabur-request: 1"]
ready = http + ["--cacert", str(tmp/"kube-ca"), "-H", "@" + str(tmp/"ready-header")]
targets = {"readyz": ready + [os.environ["KUBE_URL"] + "/readyz"],
           "namespace": dev + [api + "/namespace"]}
raw = (out/"samples.jsonl").open("w", buffering=1)
rows = (out/"phases.jsonl").open("w", buffering=1)
report = (out/"summary.md").open("a", buffering=1)

def warn(message):
    print(message)
    with (out/"warnings").open("a") as f:
        print(message, file=f)

def pods():
    # Only metadata, counts and IDs leave this function. No pod specs in artifacts.
    data = json.loads(sp.check_output(["kubectl", "--request-timeout=6s", "get", "pods",
                                       "-A", "-o", "json"], timeout=10))
    counts = {}
    zeabur = None
    for p in data["items"]:
        m, s = p["metadata"], p["status"]
        name = m["namespace"] + "/" + m["name"]
        count = sum(c["restartCount"] for group in ("initContainerStatuses", "containerStatuses")
                    for c in s.get(group, []))
        counts[m["uid"]] = (name, count)
        if m["namespace"] == "zeabur" and m.get("labels", {}).get("app.kubernetes.io/name") == "zeabur":
            zeabur = m["uid"]
    return zeabur, counts

limits = json.loads((out/"resources.json").read_text())["limits"]["memory"]
limit = int(limits.removesuffix("Mi"))
node = json.loads((out/"node.json").read_text())
cg = Path("/sys/fs/cgroup")
rel = Path(Path(f"/proc/{node['pid']}/cgroup").read_text().split("0::")[-1].strip().lstrip("/"))
# PID 1 can live in a child cgroup, e.g. init.scope.
root = next((cg/d for d in [rel, *rel.parents] if node["id"] in d.name), None)
def pod_group(pod_uid):
    if root is None:
        return None
    for directory, dirs, _ in os.walk(root):
        for name in dirs:
            if pod_uid in name.replace("_", "-"):
                return Path(directory)/name
    warn(f"No pod cgroup for {pod_uid} below {root}")
    return None

processes = (tmp/"processes").read_text().splitlines()[1:]
k3s = next((Path("/proc")/line.split()[0] for line in processes
            if line.split(maxsplit=1)[1].strip() in ("k3s", "k3s-server", "k3s server")), None)
hz = os.sysconf("SC_CLK_TCK")
page = os.sysconf("SC_PAGE_SIZE")
uid, before = pods()
if not uid:
    raise RuntimeError("Missing Zeabur pod")
pod = pod_group(uid)
(out/"baseline-pods.json").write_text(json.dumps(before))
print(f"node={root} pod={pod} k3s={k3s}")
if not all((root, pod, k3s)):
    warn("Some counters are unavailable. Dashes in the resource columns mean missing data.")
print(f"Node {node['image']}, 2 CPUs, 2 GiB, swap off. Zeabur limit {limits}. "
      f"Initial Zeabur restarts {before[uid][1]}.", file=report)
print("""
CPU in cores and memory in MiB, **peak / mean**. Node and pod use working set, k3s uses RSS.
Latency in ms **p50 / p95 / max** for HTTP 200, then errors / attempts. Decimal MB/s.
Restarts show Zeabur / all pods since the preceding snapshot. SHA-256 compares each GET with its PUT.

| Phase | HTTP | s | MB/s | SHA-256 | Restarts | Samples | Node CPU | Node MiB | k3s CPU | k3s MiB | Pod CPU | Pod MiB | Within limit | /readyz | /namespace |
|---|---|---:|---:|---|---|---:|---|---|---|---|---|---|---|---|---|""", file=report)

def cgroup(d):
    cpu = dict(line.split() for line in (d/"cpu.stat").read_text().splitlines())
    mem = dict(line.split() for line in (d/"memory.stat").read_text().splitlines())
    usage = int((d/"memory.current").read_text())
    return int(cpu["usage_usec"])/1e6, max(0, usage-int(mem["inactive_file"]))

def process_usage(d):
    # Skip the parenthesized comm field. utime, stime and rss are fields 14, 15 and 24.
    stat = (d/"stat").read_text().rsplit(")", 1)[1].split()
    return (int(stat[11])+int(stat[12]))/hz, int(stat[21])*page

def resource_sample(previous):
    stamp = clock()
    sample = {"t": stamp}
    for name, d, read in (("node", root, cgroup), ("k3s", k3s, process_usage), ("pod", pod, cgroup)):
        if d is None:
            continue
        try:
            cpu, mem = read(d)
        except (OSError, ValueError, KeyError, IndexError) as exc:
            warn(f"{phase} {name}: {exc}")
            continue
        sample[name + "_MiB"] = mem/2**20
        if name in previous:
            start, base = previous[name]
            sample[name + "_cores"] = (cpu-base)/(stamp-start)
            sample[name + "_interval"] = stamp-start
        previous[name] = (stamp, cpu)
    return sample

def probe(name, args, due):
    start = clock()
    result = sp.run(args + ["-m", "5", "-o", os.devnull, "-w", "%{http_code} %{time_total}"],
                    capture_output=True, text=True)
    status, _, seconds = result.stdout.partition(" ")
    return {"t": start, "probe": name, "late_ms": (start-due)*1000,
            "ms": float(seconds or 0)*1000, "http": status, "curl": result.returncode}

def latency(samples):
    times = sorted(s["ms"] for s in samples if s["http"] == "200" and s["curl"] == 0)
    n = len(times)
    if n != len(samples) or not n:
        warn(f"Probe successes {n}/{len(samples)} in {phase}")
    values = [times[math.ceil(p*n)-1] for p in (.5, .95, 1)] if n else []
    return {"p50_p95_max_ms": values, "errors": len(samples)-n, "attempts": len(samples)}

def summary(entries, key):
    values = [e for e in entries if key in e]
    if not values:
        return []
    weights = [e[key.replace("_cores", "_interval")] if key.endswith("_cores") else 1 for e in values]
    return [max(e[key] for e in values),
            sum(e[key]*w for e,w in zip(values, weights))/sum(weights)]

def display(values):
    return " / ".join(f"{v:.2f}" for v in values) or "—"

def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1024*1024), b""):
            h.update(block)
    return h.hexdigest()

# Identical random-looking input on both runners. No generation or hashing in timed windows.
source = tmp/"source"
rng = random.Random(2381)
with source.open("wb") as f:
    for _ in range(1000):
        f.write(rng.randbytes(1_000_000))
expected = digest(source)
print("Input SHA-256", expected)
print(expected, file=(out/"input.sha256").open("w"))
for name, cmd in targets.items():
    response = probe(name, cmd, clock())
    if response["http"] != "200" or response["curl"]:
        warn(f"Preflight {response}")

failed = bool(before[uid][1])
for phase in ["idle"] + [f"{op}-{i}" for i in range(1,4) for op in ("upload", "download")]:
    upload = phase.startswith("upload")
    dest = tmp/"response"
    dest.unlink(missing_ok=True)
    url = bucket + "/object?key=sample-" + phase[-1] + ".bin"
    args = dev + ["-m", "180", "-o", str(dest), "-w",
                  "%{http_code} %{time_total} %{size_upload} %{size_download}"]
    if upload:
        args += ["-H", "Expect:", "-H", "Content-Type: application/octet-stream", "-T", str(source)]
    print("Starting", phase)
    samples, requests, previous = [], [], {}
    def sample():
        point = resource_sample(previous)
        samples.append(point)
        print(json.dumps(dict(point, phase=phase)), file=raw)

    # Independent deadlines, even when a probe takes longer than its period.
    with cf.ThreadPoolExecutor(max_workers=56) as pool:
        sample()
        start = clock()
        proc = None if phase == "idle" else sp.Popen(args + [url], stdout=sp.PIPE, text=True)
        tick = 0
        while True:
            due = start + tick/5
            if proc:
                try:
                    proc.wait(timeout=max(0, due-clock()))
                    break
                except sp.TimeoutExpired:
                    pass
            else:
                if tick == 75:
                    threading.Event().wait(max(0, due-clock()))
                    break
                threading.Event().wait(max(0, due-clock()))
            if tick and tick % 5 == 0:
                sample()
            requests.extend(pool.submit(probe, name, cmd, due) for name, cmd in targets.items())
            tick += 1
        end = clock()
        if not samples or end-samples[-1]["t"] > .05 or len(samples) == 1:
            sample()
        probes = [r.result() for r in requests]
    for point in probes:
        print(json.dumps(dict(point, phase=phase)), file=raw)
    stats = {name: latency([s for s in probes if s["probe"] == name]) for name in targets}
    metrics = {label: summary(samples, label) for who in ("node", "k3s", "pod")
               for label in (who+"_cores", who+"_MiB")}
    peak = metrics["pod_MiB"]
    within = ("yes" if peak[0] <= limit else "no") if peak else "unknown"
    if not all(metrics.values()):
        warn(f"{phase}: missing samples")
    elapsed, http_code, curl, transferred = end-start, "—", 0, 0
    rate, actual, check = None, None, "—"
    ok = True
    if proc:
        curl = proc.returncode
        fields = proc.stdout.read().split()
        if len(fields) == 4:
            http_code, elapsed, sent, received = fields
            elapsed = float(elapsed)
            transferred = int(sent if upload else received)
        ok = curl == 0 and http_code == ("204" if upload else "200") and transferred == size
        if ok and elapsed:
            rate = transferred/1e6/elapsed
        if not upload:
            actual = digest(dest) if dest.exists() else None
            check = "match" if actual == expected else "FAIL"
            ok = ok and actual == expected
        if not ok:
            warn(f"{phase}: curl={curl} HTTP={http_code} bytes={transferred} sha256={actual}")
            if dest.exists() and dest.stat().st_size < 8192:
                print(dest.read_text(errors="replace")[:1024])
    restarts, delta, replaced = "unknown", {}, False
    try:
        current, after = pods()
        delta = {name: n-before.get(key, ("",0))[1] for key,(name,n) in after.items()
                 if n > before.get(key, ("",0))[1]}
        replaced = current != uid
        z = delta.get(after[current][0], 0) if current else 0
        restarts = f"{z} / {sum(delta.values())}" + (" replaced" if replaced else "")
        if delta or replaced:
            warn(f"{phase}: restarts {delta}, Zeabur UID changed={replaced}")
            failed = True
        before = after
        if replaced and current:
            pod = pod_group(current)
            uid = current
    except (sp.SubprocessError, ValueError) as exc:
        warn(f"{phase}: restart snapshot failed: {exc}")
    failed |= not ok
    row = dict(phase=phase, start=start, end=end, seconds=elapsed, http=http_code, curl=curl,
               bytes=transferred, MB_s=rate, success=ok, sha256=actual, input_sha256=expected,
               restarts=restarts, restarted_pods=delta, zeabur_replaced=replaced,
               samples=len(samples), resources=metrics, within_limit=within,
               latency=stats)
    print(json.dumps(row), file=rows)
    cells = [phase, http_code + ("" if ok else " FAIL"), f"{elapsed:.3f}",
             f"{rate:.2f}" if rate else "—", check, restarts, str(len(samples)),
             *map(display, metrics.values()), within]
    for data in stats.values():
        cells.append(display(data["p50_p95_max_ms"]) + f" ({data['errors']}/{data['attempts']})")
    line = "| " + " | ".join(cells) + " |"
    print(line)
    print(line, file=report)
print(f"\nInput SHA-256: `{expected}`", file=report)
raise SystemExit(int(failed))
PY
