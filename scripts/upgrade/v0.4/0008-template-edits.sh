#!/usr/bin/env bash
# Keeps the YAML edits people made when deploying a template. v0.3 saved them in the template's
# deployment history, which v0.4.0 no longer has. This marks the edited fields on the objects
# themselves, as an edit after the deploy does, and then deletes the history. No value changes.
# Without an argument, it only reports. `apply` makes the change.
set -euo pipefail
[[ "${1-apply}" == apply ]] || { echo "Usage: $0 [apply]" >&2; exit 2; }
command -v jq >/dev/null || { echo "Template edits: install jq, then run this again." >&2; exit 1; }
program="$(cd "$(dirname "$0")" && pwd)/template-edits.jq"
label=templates.zeabur.com/release-index

# The history of each template: an index and a Secret for each version. Each line: project, index.
histories=$(kubectl get configmaps,secrets -A -l "$label" -o go-template='
{{- range .items}}{{.metadata.namespace}} {{index .metadata.labels "templates.zeabur.com/release-index"}}{{"\n"}}{{end}}' | sort -u)
if [[ -z "$histories" ]]; then
  echo "Template edits: nothing to do."
  exit
fi

# load <project> <index>: the last version's record, the template's objects and the edits.
load() {
  local number
  record='' live='' edits='[]'
  number=$(kubectl -n "$1" get configmap "$2" --ignore-not-found -o go-template='{{.data.index}}' | jq -r .active) || return
  if [[ "${number:-0}" == 0 ]]; then
    number=$(kubectl -n "$1" get secrets -l "$label=$2" -o name | sed 's/.*\.v//' | sort -n | tail -1) || return
  fi
  # A deploy that stopped before its first version made nothing.
  [[ -n "$number" ]] || return 0
  record=$(kubectl -n "$1" get secret "$2.v$number" -o go-template='{{.data.release}}' | base64 --decode | gzip -dc) || return
  live=$(jq --arg namespace "$1" '{apiVersion: "v1", kind: "List", items: [.base.objects[]
    | {apiVersion, kind, metadata: {name: .metadata.name, namespace: $namespace}}]}' <<<"$record" |
    kubectl get -f - --ignore-not-found --show-managed-fields -o json) || return
  edits=$(jq -s --arg namespace "$1" -f "$program" <<<"$record $live") || return
}

# describe: the template's name and the objects with edits. An edit of a deleted object has no place
# to be marked.
describe() {
  local name objects gone=''
  name=$(jq -r '.id.instance' <<<"${record:-"{\"id\":{\"instance\":\"a deploy that stopped\"}}"}")
  objects=$(jq -r 'map("\(.body.kind) \(.body.metadata.name)") | join(", ")' <<<"$edits")
  [[ -z "$record" ]] || gone=$(jq -rs '(.[1] | [(.items? // [.])[] | "\(.kind) \(.metadata.name)"]) as $there
    | .[0] | [.base.objects[.overlay | keys[]] | "\(.kind) \(.metadata.name)"] - $there | join(", ")' <<<"$record $live")
  [[ -z "$gone" ]] || gone=" (can't keep the edits of $gone, which no longer exists)"
  echo "$name: ${objects:-no edits}$gone"
}

# move <project> <index>: marks the edits, checks them, and only then deletes the history.
move() {
  local refusal marked
  load "$1" "$2" || return
  if [[ "$edits" != '[]' ]]; then
    # Each body holds only the edited fields, which kubectl's own validation refuses. The cluster's
    # answer can quote a value, so only its start is shown.
    refusal=$(jq '{apiVersion: "v1", kind: "List", items: map(.body)}' <<<"$edits" |
      kubectl apply --server-side --validate=ignore --field-manager=zeabur -f - 2>&1 >/dev/null) ||
      { refusal=${refusal#error: }; echo "${refusal%%:*}" >&2; return 1; }
    load "$1" "$2" || return
    jq -e 'all(.[]; .held)' <<<"$edits" >/dev/null || return
  fi
  marked=$(jq -c '{apiVersion: "v1", kind: "List", items: [(.items? // [.])[]
    | select(.metadata.annotations["templates.zeabur.com/release"]?)]} | select(.items != [])' <<<"$live") || return
  if [[ -n "$marked" ]]; then
    kubectl annotate -f - templates.zeabur.com/release- templates.zeabur.com/release-digest- <<<"$marked" >/dev/null || return
  fi
  kubectl -n "$1" delete configmap "$2" --ignore-not-found >/dev/null || return
  kubectl -n "$1" delete secrets -l "$label=$2" >/dev/null || return
}

echo "Template edits: these templates have a deployment history (project, template, objects with edits):"
while read -r project index; do
  if load "$project" "$index"; then echo "$project $(describe)"; else echo "$project $index: couldn't read it"; fi
done <<<"$histories"
echo "This keeps the edits when you upgrade the template, and deletes the history."
if [[ $# -eq 0 ]]; then
  echo "To change it, run: bash $0 apply"
  exit
fi
read -r -p "Keep the edits and delete the history? [y/N] " answer
[[ "$answer" == [yY]* ]] || { echo "Nothing changed."; exit; }
failed=
while read -r project index; do
  if move "$project" "$index"; then
    echo "$project $(describe). The history is deleted."
  else
    failed=yes
    echo "$project $index: couldn't keep the edits, so its history stays." >&2
  fi
done <<<"$histories"
[[ -z "$failed" ]] || { echo "Fix what the errors above say, then run this again." >&2; exit 1; }
