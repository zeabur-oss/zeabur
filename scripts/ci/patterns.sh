#!/usr/bin/env bash
# Fails on patterns this repository replaced. Each rule has a violating example, which must match
# its regex, and a reason that names the right way. Use this table only for what types and clippy
# (clippy.toml) cannot catch.
set -euo pipefail
cd "$(dirname "$0")/../.."

failures=0

# $1 = id, $2 = rg globs (space-separated), $3 = regex, $4 = a violating line, $5 = the right way
rule() {
  local id=$1 regex=$3 example=$4 reason=$5 globs=() glob list
  read -r -a list <<<"$2"
  for glob in "${list[@]}"; do globs+=(-g "$glob"); done
  if ! rg -q -e "$regex" <<<"$example"; then
    echo "patterns.sh: rule $id does not match its own example" >&2
    failures=$((failures + 1))
  fi
  if rg -n -e "$regex" "${globs[@]}" -g '!scripts/ci/patterns.sh' .; then
    echo "^ $id: $reason" >&2
    failures=$((failures + 1))
  fi
}

rule upload-secret-ca 'crates/zeabur-api/src/**' '\.get\("ca\.crt"\)' \
  '    values.get("ca.crt").cloned()' \
  "an upload Secret holds credentials only; read the build registry's CA that the catalog component names in provides.registry.ca (images.rs)"

registry="k3d 5.9.0 can report success for an import that never ran; push the image to the dev cluster's registry (xtask/src/dev_cluster/images.rs)"
rule image-import-script 'scripts/** .github/**' '^[^#]*(k3d image import|ctr[^|]*images? import)' \
  'k3d image import zeabur:dev -c zeabur-dev' "$registry"
rule image-import-xtask 'xtask/**/*.rs' '"images?",\s*"import"|"ctr"' \
  '.args(["image", "import"])' "$registry"

embedded="Zeabur reads the catalog only from its API (crates/zeabur-catalog/src/api.rs); tests read fixtures in crates/zeabur-catalog/tests"
rule catalog-embed 'crates/**/*.rs' 'include_(str|bytes)!\(concat!\(env!\("(OUT_DIR|ZEABUR_CATALOG)|^\s*(pub(\(crate\))? )?mod bundle\b' \
  'mod bundle {' "$embedded"
# shellcheck disable=SC2016 # the example is Nix text, not a shell expansion
rule catalog-release 'crates/** flake.nix' 'ZEABUR_CATALOG_(RELEASE|COMMIT)' \
  'ZEABUR_CATALOG_RELEASE = "${inputs.catalog.packages.${system}.release}";' "$embedded"

rule cluster-test-sleep 'crates/*/tests/kubernetes.rs crates/*/tests/kubernetes/*.rs' '\btime::sleep\(' \
  'tokio::time::sleep(Duration::from_millis(500)).await;' \
  "wait with zeabur_test_support::wait::until, which has a limit and says what was last seen"

# Demo data assigns this field. Reject reads, including equality checks and split lines.
owners='\.\s*owner_references\b(?!\s*=(?!=))'
# Destructuring binds the field without a dot. Match pattern positions; struct literals
# that populate owner_references are still needed when creating Kubernetes objects.
owners+='|\b(?:ObjectMeta|WorkloadSummary)\s*\{[^{};]*\bowner_references\b[^{};]*(?:\.\.\s*\}|\}\s*(?:=(?!=)|:|in\b|if\b))'
if ! rg -U -P -q "$owners" <<< 'meta.owner_references == expected' ||
  ! rg -U -P -q "$owners" <<< 'let ObjectMeta { owner_references, .. } = &pod.metadata;' ||
  ! rg -U -P -q "$owners" <<< 'let ObjectMeta { owner_references: refs, .. } = meta;' ||
  ! rg -U -P -q "$owners" <<< 'matches!(meta, ObjectMeta { owner_references: Some(_), .. })' ||
  ! rg -U -P -q "$owners" <<< 'let Pod { metadata: ObjectMeta { owner_references, .. }, .. } = pod;' ||
  ! rg -U -P -q "$owners" <<< 'pods.map(|ObjectMeta { owner_references, .. }| owner_references)' ||
  rg -U -P -q "$owners" <<< 'ObjectMeta { owner_references: refs, ..ObjectMeta::default() } == expected' ||
  rg -U -P -q "$owners" <<< 'let meta = ObjectMeta { owner_references: refs, ..ObjectMeta::default() };' ||
  rg -U -P -q "$owners" <<< 'pod.metadata.owner_references = Some(owners)' ||
  rg -U -P -n "$owners" -g '*.rs' -g '!crates/zeabur-{graph,kube}/**' crates; then
  echo '^ owner-references: use zeabur_graph::OwnerGraph or controller_of' >&2
  failures=$((failures + 1))
fi

if ((failures > 0)); then
  exit 1
fi
