#!/usr/bin/env bash
# Renders the chart corpus in fixtures/charts/ from Zeabur Catalog at the commit in flake.lock
# (ZEABUR_CATALOG, set by the dev shell): every component, rendered by the
# catalogue's own `zeabur-catalog render` (helm template with the release values, CI
# test inputs and contributions; `urls` releases downloaded, `manifests` releases as written), for
# the newest Kubernetes version in its config/kubernetes.yaml. CustomResourceDefinitions and empty
# documents are removed; everything else is kept verbatim. The CustomResourceDefinitions of the
# kinds Zeabur reads or writes through its own types (crd_names below) go verbatim into CRD_DIR.
#
# Needs network access to the chart registries. OUT_DIR defaults to fixtures/charts and CRD_DIR to
# fixtures/crds next to this script. The catalogue is rendered twice and the script fails if the
# two renders differ, so the corpus contains no random values. A run that fails leaves the corpus as
# it was.
#
#   nix develop -c scripts/render-chart-corpus.sh [OUT_DIR [CRD_DIR]]
set -euo pipefail

: "${ZEABUR_CATALOG:?run inside nix develop}"
script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
commit=$(jq -r .nodes.catalog.locked.rev "$script_dir/../flake.lock")
final_out_dir=${1:-$script_dir/../fixtures/charts}
final_crd_dir=${2:-$script_dir/../fixtures/crds}

work=$(mktemp -d)
out_dir=$work/charts crd_dir=$work/crds
trap 'rm -rf "$work"' EXIT

src=$work/catalog
cp -R "$ZEABUR_CATALOG" "$src"
chmod -R u+w "$src"

# zeabur-catalog render: every component, every Kubernetes version, twice. Its exit
# status also covers kubeconform, which is not this corpus's concern, so it is reported and
# missing files are caught below instead.
for run in 1 2; do
  if ! (cd "$src" && nix develop -c cargo run --locked -p zeabur-catalog -- render --out "$work/render-$run") \
    >"$work/render-$run.log" 2>&1; then
    echo "warning: zeabur-catalog render run $run exited non-zero; see the tail of its log:" >&2
    tail -n 20 "$work/render-$run.log" >&2
  fi
done

yq() { (cd "$src" && nix develop -c yq "$@"); }
kube_version=$(yq -r '.versions[-1]' config/kubernetes.yaml)

for run in 1 2; do
  if [[ ! -d $work/render-$run/$kube_version/components ]]; then
    echo "error: zeabur-catalog render wrote no $kube_version/components; its log ends:" >&2
    tail -n 20 "$work/render-$run.log" >&2
    exit 1
  fi
done
if ! diff -r "$work/render-1/$kube_version/components" "$work/render-2/$kube_version/components" >&2; then
  echo "error: two renders differ; the output contains random or time-dependent values" >&2
  exit 1
fi

# Prints documents of the files verbatim, each after a `---` line. With `-` as the first argument:
# every document but CustomResourceDefinitions and documents with nothing but blank lines and
# comments. Otherwise: only the CustomResourceDefinitions the first argument names, separated by
# spaces. Of two with one name the first is kept: Helm does not replace a CustomResourceDefinition
# that an earlier release installed.
filter() {
  local want=$1 file line doc="" crd=0 json=0 content=0 name=""
  shift
  # Some charts write a CustomResourceDefinition as a JSON document, or its metadata as a JSON
  # object on one line; the second pattern covers a name in either.
  local json_kind='^[[:blank:]]*"kind":[[:blank:]]*"CustomResourceDefinition",?[[:blank:]]*$'
  local json_named='^(metadata:.*)?[[:blank:]]*"name":[[:blank:]]*"([^"]+)"'
  local separator='^---([[:blank:]].*)?$' kind='^kind:[[:blank:]]*"?CustomResourceDefinition"?[[:blank:]]*$' blank='^[[:blank:]]*(#.*)?$'
  local named='^  name:[[:blank:]]*"?([^"[:blank:]]+)"?[[:blank:]]*$'
  flush() {
    if [[ $want == - ]]; then
      if [[ -n $doc && $crd == 0 && $content == 1 ]]; then printf -- '---\n%s' "$doc"; fi
    elif [[ $crd == 1 || $json == 1 ]] && [[ " $want " == *" $name "* ]]; then
      printf -- '---\n%s' "$doc"
      want=" $want "
      want=${want/" $name "/ }
    fi
    doc="" crd=0 json=0 content=0 name=""
  }
  # A new input file starts a new document, even if the previous file did not end with `---`.
  for file in "$@"; do
    while IFS= read -r line || [[ -n $line ]]; do
      if [[ $line =~ $separator ]]; then
        flush
        continue
      fi
      doc+=$line$'\n'
      if [[ $line =~ $kind ]]; then crd=1; fi
      if [[ $line =~ $json_kind ]]; then json=1; fi
      if [[ -z $name && $line =~ $named ]]; then name=${BASH_REMATCH[1]}; fi
      if [[ -z $name && $line =~ $json_named ]]; then name=${BASH_REMATCH[2]}; fi
      if [[ ! $line =~ $blank ]]; then content=1; fi
    done <"$file"
    flush
  done
}

# The CustomResourceDefinitions of each component whose kinds Zeabur reads or writes through its
# own types; tests check the types against them.
crd_names() {
  case $1 in
  k8up) echo "backups.k8up.io podconfigs.k8up.io restores.k8up.io schedules.k8up.io snapshots.k8up.io" ;;
  keda) echo "scaledobjects.keda.sh" ;;
  longhorn) echo "replicas.longhorn.io volumes.longhorn.io" ;;
  seaweedfs-operator) echo "buckets.seaweed.seaweedfs.com s3credentials.seaweed.seaweedfs.com s3identities.seaweed.seaweedfs.com s3policies.seaweed.seaweedfs.com s3policybindings.seaweed.seaweedfs.com seaweeds.seaweed.seaweedfs.com" ;;
  system-upgrade-controller) echo "plans.upgrade.cattle.io" ;;
  falco) echo "policyreports.wgpolicyk8s.io clusterpolicyreports.wgpolicyk8s.io" ;;
  victoria-metrics-operator) echo "vmalertmanagerconfigs.operator.victoriametrics.com vmprobes.operator.victoriametrics.com" ;;
  zeabur-builder) echo "builds.builder.zeabur.com buildruns.builder.zeabur.com clusterbuilders.builder.zeabur.com" ;;
  velero) echo "backups.velero.io backupstoragelocations.velero.io downloadrequests.velero.io podvolumebackups.velero.io restores.velero.io schedules.velero.io" ;;
  percona-mongodb) echo "perconaservermongodbbackups.psmdb.percona.com perconaservermongodbrestores.psmdb.percona.com perconaservermongodbs.psmdb.percona.com" ;;
  dragonfly-operator) echo "dragonflies.dragonflydb.io" ;;
  cloudnative-pg) echo "backups.postgresql.cnpg.io clusters.postgresql.cnpg.io clusterimagecatalogs.postgresql.cnpg.io scheduledbackups.postgresql.cnpg.io objectstores.barmancloud.cnpg.io" ;;
  mariadb-operator) echo "backups.k8s.mariadb.com mariadbs.k8s.mariadb.com restores.k8s.mariadb.com sqljobs.k8s.mariadb.com" ;;
  moco) echo "backuppolicies.moco.cybozu.com mysqlclusters.moco.cybozu.com" ;;
  cert-manager) echo "clusterissuers.cert-manager.io" ;;
  traefik) echo "gatewayclasses.gateway.networking.k8s.io gateways.gateway.networking.k8s.io httproutes.gateway.networking.k8s.io" ;;
  vertical-pod-autoscaler) echo "verticalpodautoscalers.autoscaling.k8s.io" ;;
  trivy-operator) echo "exposedsecretreports.aquasecurity.github.io vulnerabilityreports.aquasecurity.github.io" ;;
  esac
}

# The kinds of a product that the catalogue does not install, which Zeabur still reads: its CRD at
# the release the module follows, downloaded as it is. One line per file: the component, the
# release, the CRD's name and its address.
outside_crds() {
  local raw=https://raw.githubusercontent.com
  echo "mongodb-kubernetes 1.16.0 mongodbcommunity.mongodbcommunity.mongodb.com $raw/mongodb/mongodb-kubernetes/1.16.0/config/crd/bases/mongodbcommunity.mongodb.com_mongodbcommunity.yaml"
}

# The licence of each component's sources, as read in its chart's or manifests' repository (the
# LICENSE file GitHub reports for it). A component without an entry fails the run, so a new one
# is looked up before it joins the corpus. Releases written inline in the catalogue are the
# catalogue's (Apache-2.0).
licence() {
  local gh=https://github.com catalog="[Apache-2.0](https://github.com/zeabur-oss/catalog/blob/main/LICENSE) (catalogue)"
  case $1 in
  zeabur-builder)
    echo "tls: $catalog; zot: [Apache-2.0]($gh/project-zot/helm-charts/blob/main/LICENSE); builder: [Apache-2.0]($gh/zeabur-oss/builder/blob/main/LICENSE)"
    ;;
  cert-manager) echo "[Apache-2.0]($gh/cert-manager/cert-manager/blob/master/LICENSE)" ;;
  reloader) echo "[Apache-2.0]($gh/stakater/Reloader/blob/master/LICENSE)" ;;
  cloudnative-pg) echo "[Apache-2.0]($gh/cloudnative-pg/charts/blob/main/LICENSE)" ;;
  dragonfly-operator)
    echo "[Apache-2.0]($gh/dragonflydb/dragonfly-operator/blob/main/LICENSE)"
    ;;
  mariadb-operator)
    echo "[MIT]($gh/mariadb-operator/mariadb-operator/blob/main/LICENSE), notice in \`LICENSE-mariadb-operator.txt\`"
    ;;
  moco) echo "[Apache-2.0]($gh/cybozu-go/moco/blob/main/LICENSE)" ;;
  percona-mongodb) echo "[Apache-2.0]($gh/percona/percona-helm-charts/blob/main/LICENSE)" ;;
  keda | keda-http-add-on)
    echo "[Apache-2.0]($gh/kedacore/charts/blob/main/LICENSE)"
    ;;
  external-secrets) echo "[Apache-2.0]($gh/external-secrets/external-secrets/blob/main/LICENSE)" ;;
  keel) echo "[MPL-2.0]($gh/keel-hq/keel/blob/master/LICENSE)" ;;
  traefik)
    echo "gateway-api-crds: [Apache-2.0]($gh/kubernetes-sigs/gateway-api/blob/main/LICENSE); traefik: [Apache-2.0]($gh/traefik/traefik-helm-chart/blob/master/LICENSE)"
    ;;
  crowdsec)
    echo "crowdsec: [MIT]($gh/crowdsecurity/helm-charts/blob/main/LICENSE), notice in \`LICENSE-crowdsec-helm-charts.txt\`; bouncer-middleware: $catalog"
    ;;
  request-metrics | victoria-logs) echo "$catalog" ;;
  local-path-provisioner) echo "[Apache-2.0]($gh/rancher/local-path-provisioner/blob/master/LICENSE)" ;;
  metrics-server) echo "[Apache-2.0]($gh/kubernetes-sigs/metrics-server/blob/master/LICENSE)" ;;
  victoria-metrics | victoria-metrics-operator)
    echo "[Apache-2.0]($gh/VictoriaMetrics/helm-charts/blob/master/LICENSE)"
    ;;
  system-upgrade-controller)
    echo "[Apache-2.0]($gh/rancher/system-upgrade-controller/blob/master/LICENSE)"
    ;;
  seaweedfs-operator)
    echo "[Apache-2.0]($gh/seaweedfs/seaweedfs-operator/blob/master/LICENSE)"
    ;;
  tailscale-operator) echo "[BSD-3-Clause]($gh/tailscale/tailscale/blob/main/LICENSE)" ;;
  longhorn)
    echo "longhorn: [Apache-2.0]($gh/longhorn/charts/blob/v1.13.x/LICENSE); ui-policy: $catalog"
    ;;
  vertical-pod-autoscaler)
    echo "[Apache-2.0]($gh/kubernetes/autoscaler/blob/master/LICENSE)"
    ;;
  falco) echo "[Apache-2.0]($gh/falcosecurity/charts/blob/master/LICENSE)" ;;
  blackbox-exporter)
    echo "[Apache-2.0]($gh/prometheus-community/helm-charts/blob/main/LICENSE)"
    ;;
  k8up) echo "[Apache-2.0]($gh/k8up-io/k8up/blob/master/LICENSE)" ;;
  mongodb-kubernetes)
    echo "[Apache-2.0]($gh/mongodb/mongodb-kubernetes/blob/1.16.0/LICENSE-MCK) (to manage MongoDB Community clusters)"
    ;;
  velero) echo "[Apache-2.0]($gh/vmware-tanzu/helm-charts/blob/main/LICENSE)" ;;
  trivy-operator)
    echo "[Apache-2.0]($gh/aquasecurity/trivy-operator/blob/main/LICENSE), NOTICE in \`LICENSE-trivy-operator-NOTICE.txt\`"
    ;;
  *) return 1 ;;
  esac
}

mkdir -p "$out_dir" "$crd_dir"
rows=$work/rows crd_rows=$work/crd-rows
failed=()
: >"$rows"
: >"$crd_rows"
for path in "$src"/components/*/component.yaml; do
  component=$(basename "$(dirname "$path")")
  rel=components/$component/component.yaml
  file=$component.yaml
  rendered=()
  missing=0
  while IFS= read -r release; do
    f=$work/render-1/$kube_version/components/$component/$release.yaml
    if [[ -f $f ]]; then rendered+=("$f"); else missing=1; fi
  done < <(yq -r '.releases[].name' "$rel")
  if ((missing)); then
    failed+=("$component")
    continue
  fi
  if ! licence_cell=$(licence "$component"); then
    failed+=("$component (no licence entry)")
    continue
  fi
  filter - "${rendered[@]}" >"$out_dir/$file"
  versions=$(yq -r '[.releases[] | .name + "@" + (.version // "inline")] | join(", ")' "$rel")
  names=$(crd_names "$component")
  if [[ -n $names ]]; then
    filter "$names" "${rendered[@]}" >"$crd_dir/$file"
    found=$(rg -c '^---$' "$crd_dir/$file" || echo 0)
    if ((found != $(wc -w <<<"$names"))); then
      failed+=("$component (found $found of the CRDs $names)")
    fi
    read -ra crds <<<"$names"
    crd_cell=$(printf "\`%s\`, " "${crds[@]}")
    printf '| %s | %s | %s | %s | %s |\n' "$component" "\`$file\`" "$versions" \
      "${crd_cell%, }" "$licence_cell" >>"$crd_rows"
  fi
  docs=$(rg -c '^---$' "$out_dir/$file" || echo 0)
  bytes=$(wc -c <"$out_dir/$file")
  printf '| %s | %s | %s | %s | %s | %s |\n' "$component" "\`$file\`" \
    "$versions" "$licence_cell" "$docs" "$bytes" >>"$rows"
done

while read -r component release name url; do
  if ! licence_cell=$(licence "$component"); then
    failed+=("$component (no licence entry)")
    continue
  fi
  curl --max-time 60 -fsSL "$url" >"$crd_dir/$component.yaml"
  if ! rg -q "^  name: $name\$" "$crd_dir/$component.yaml"; then
    failed+=("$component (no CRD $name at $url)")
  fi
  printf '| %s | %s | %s | %s | %s |\n' "$component" "\`$component.yaml\`" "$component@$release" \
    "\`$name\`" "$licence_cell" >>"$crd_rows"
done < <(outside_crds)

total=$(cat "$out_dir"/*.yaml | wc -c)
{
  cat <<EOF
# Chart corpus

Rendered Kubernetes manifests of real Helm charts, used to measure how much of real-world
input the projection covers. One file per component of the
[Zeabur Catalog](https://github.com/zeabur-oss/catalog), named
\`<component>.yaml\`, each holding every release of the component in install
order as one multi-document YAML stream.

- Source: \`zeabur-oss/catalog\` at commit \`$commit\`.
- Kubernetes version \`$kube_version\` (the newest in its
  \`config/kubernetes.yaml\`).
- Rendered by the catalogue's own \`zeabur-catalog render\`: \`helm template --include-crds\`
  with the release's values, the components' CI test inputs (\`testValue\`/\`default\`) and
  values contributed by other components (CrowdSec's Traefik middleware). \`urls\` releases are
  the downloaded upstream manifests; \`manifests\` releases are the inline objects.
- CustomResourceDefinition documents and empty documents are removed. Everything else is
  verbatim, including Helm's \`# Source:\` comments.
- Deterministic: the catalogue is rendered twice and the script fails if the renders differ.
  The catalogue forbids generated secrets and certificates in charts (\`zeabur-catalog render\` checks
  it too), so no value had to be replaced.

Each file keeps the licence of the chart or manifests it was rendered from, named in the table
with the licence file of their repository. The MIT notices of CrowdSec's charts and the MariaDB
operator are in \`LICENSE-crowdsec-helm-charts.txt\` and \`LICENSE-mariadb-operator.txt\`,
Trivy Operator's NOTICE (Apache-2.0, section 4(d)) in \`LICENSE-trivy-operator-NOTICE.txt\`;
the Apache-2.0 text is in the \`LICENSE\` at the root.

Regenerate with network access to the chart registries:

\`\`\`sh
nix develop -c scripts/render-chart-corpus.sh
\`\`\`

| Component | File | Releases (name@version) | Licence | Documents | Bytes |
| --- | --- | --- | --- | --- | --- |
EOF
  cat "$rows"
  echo
  echo "Total: $total bytes."
} >"$out_dir/README.md"

{
  cat <<EOF
# CRD corpus

The CustomResourceDefinitions of the third-party kinds Zeabur reads or writes through its own
types, one file per component of the [Zeabur Catalog](https://github.com/zeabur-oss/catalog).
Tests check each type against the \`openAPIV3Schema\` here, so a type follows the chart release
the catalogue installs.

- Source: \`zeabur-oss/catalog\` at commit \`$commit\`,
  Kubernetes version \`$kube_version\`, rendered as \`../charts\` is (see its README).
- Only the CRDs that \`crd_names\` in \`scripts/render-chart-corpus.sh\` lists, verbatim. A product the
  catalogue does not install has its CRD from the release the module follows (\`outside_crds\`).

Regenerate with network access to the chart registries:

\`\`\`sh
nix develop -c scripts/render-chart-corpus.sh
\`\`\`

| Component | File | Releases (name@version) | CRDs | Licence |
| --- | --- | --- | --- | --- |
EOF
  cat "$crd_rows"
} >"$crd_dir/README.md"

if ((${#failed[@]})); then
  echo "error: no output for: ${failed[*]}" >&2
  exit 1
fi
# Keeps the licence notices (LICENSE-*.txt), which are written by hand, not rendered.
mkdir -p "$final_out_dir" "$final_crd_dir"
rm -f "$final_out_dir"/*.yaml "$final_crd_dir"/*.yaml
cp "$out_dir"/* "$final_out_dir"
cp "$crd_dir"/* "$final_crd_dir"
echo "rendered $(wc -l <"$rows") components into $final_out_dir ($total bytes)"
