#!/usr/bin/env bash
# Lists the GitHub accounts whose projects must be saved once more. v0.4.0 gives access to a project
# by its UID, and until then its builds from private repositories stop. It changes nothing.
set -euo pipefail

map() {
  kubectl -n builder-system get configmap github-app-installations --ignore-not-found -o go-template="$1"
}

# shellcheck disable=SC2016 # Go templates have variables of their own.
ids=$(map '{{range $id, $projects := .data}}{{$id}} {{end}}')
living=$(kubectl get namespaces -o name)
found=
for id in $ids; do
  old=
  projects=$(map "{{index .data \"$id\"}}" | tr ',*' '  ')
  for project in $projects; do
    [[ "$project" == */* ]] && continue
    ! grep -qxF "namespace/$project" <<<"$living" || old="$old $project"
  done
  [[ -n "$old" ]] || continue
  [[ -n "$found" ]] || echo "GitHub projects: save these once more (GitHub installation, projects):"
  found=yes
  echo "$id:$old"
done
if [[ -z "$found" ]]; then
  echo "GitHub projects: nothing to do."
  exit
fi
echo "1. Update Zeabur OSS and Zeabur Builder."
echo "2. Open Cluster > Settings > Deploy from GitHub. For each account that says"
echo "   \"Check the list and save once\", select Choose projects, check the list and apply it."
