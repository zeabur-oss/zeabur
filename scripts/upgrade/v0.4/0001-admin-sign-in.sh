#!/usr/bin/env bash
# Keeps "Security keys only" for admins. Zeabur Identity reads it from `admin-sign-in` and no longer
# from `admin-aal3`. Without an argument, it only reports. `apply` makes the change.
set -euo pipefail
[[ "${1-apply}" == apply ]] || { echo "Usage: $0 [apply]" >&2; exit 2; }

setting() {
  kubectl -n zeabur-identity get configmap zeabur-identity-settings --ignore-not-found \
    -o jsonpath="{.data.$1}"
}

old=$(setting admin-aal3)
new=$(setting admin-sign-in)
if [[ "$old" != true || -n "$new" ]]; then
  echo "Admin sign-in: nothing to do."
  exit
fi

echo "Admin sign-in: admins may use security keys only, but the setting has its old name."
echo "This sets admin-sign-in to device-bound-passkey and removes admin-aal3."
if [[ $# -eq 0 ]]; then
  echo "To change it, run: bash $0 apply"
  exit
fi
echo "An admin without a security key or a passkey stored on a single device can't sign in after this."
read -r -p "Does every admin have one? [y/N] " answer
[[ "$answer" == [yY]* ]] || { echo "Nothing changed."; exit; }
kubectl -n zeabur-identity patch configmap zeabur-identity-settings --type=merge \
  -p '{"data":{"admin-sign-in":"device-bound-passkey","admin-aal3":null}}'
