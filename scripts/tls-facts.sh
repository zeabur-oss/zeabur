#!/usr/bin/env bash
# What TLS servers agree on, for the TLS section of the crypto inventory
# (https://github.com/zeabur-oss/zeabur/wiki/Crypto-inventory#tls).
#
#   scripts/tls-facts.sh NAME=HOST:PORT[,SERVERNAME] ...
#   scripts/tls-facts.sh --capture FILE.pcap
#
# Each server meets four clients: one that offers the post-quantum hybrid group first, one with
# classical groups only, one with TLS 1.2 only, and one with TLS 1.1 only. The last must be refused.
# Then the certificates that the server sends. Needs OpenSSL 3.5 or later.
#
# With --capture, what the real clients offered and what each server chose, from a recording such as
# `tcpdump -i any -s 0 -w FILE.pcap 'tcp port 443 or tcp port 6443'` while the programs start. Needs
# tshark. Both print Markdown.
set -euo pipefail

usage() {
  sed -n '2,15s/^# \{0,1\}//p' "$0" >&2
  exit 2
}
[ $# -gt 0 ] || usage

# handshakes FILE: one row for each client, server and result. Group and suite numbers are IANA's.
handshakes() {
  echo "| Client | Server | Name asked for | Groups offered, first to last | Keys sent for | Agreed |"
  echo "|---|---|---|---|---|---|"
  tshark -r "$1" -Y 'tls.handshake.type == 1 or tls.handshake.type == 2' -T fields -E separator='|' \
    -e tcp.stream -e tls.handshake.type -e ip.src -e ip.dst -e tcp.dstport \
    -e tls.handshake.extensions_server_name -e tls.handshake.extensions_supported_group \
    -e tls.handshake.extensions_key_share_group -e tls.handshake.extensions.supported_version \
    -e tls.handshake.ciphersuite |
    awk -F'|' '
      function names(list,   n, i, parts, out) {
        n = split(list, parts, ",")
        for (i = 1; i <= n; i++) out = out (i > 1 ? ", " : "") (parts[i] in group ? group[parts[i]] : parts[i])
        return out
      }
      BEGIN {
        group["0x11ec"] = group["4588"] = "X25519MLKEM768"
        group["0x11eb"] = group["4587"] = "SecP256r1MLKEM768"
        group["0x11ed"] = group["4589"] = "SecP384r1MLKEM1024"
        group["0x001d"] = group["29"] = "X25519"; group["0x001e"] = group["30"] = "X448"
        group["0x0017"] = group["23"] = "P-256"; group["0x0018"] = group["24"] = "P-384"
        group["0x0019"] = group["25"] = "P-521"
      }
      $2 ~ /^1/ { hello[$1] = $3 " | " $4 ":" $5 " | " $6 " | " names($7) " | " names($8) }
      $2 ~ /^2/ && $1 in hello {
        version = $9 ~ /0x0304/ ? "TLS 1.3" : "TLS 1.2 or older"
        print "| " hello[$1] " | " version ", suite " $10 ", " ($8 == "" ? "group not in this message" : names($8)) " |"
      }' | sort -u
}
if [ "$1" = --capture ]; then
  [ $# -eq 2 ] || usage
  handshakes "$2"
  exit
fi

hybrid=X25519MLKEM768
if ! openssl list -kem-algorithms 2>/dev/null | grep -q "$hybrid"; then
  echo "$(openssl version) does not have $hybrid: use OpenSSL 3.5 or later" >&2
  exit 1
fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# hello FILE ADDRESS SERVERNAME OPTION...: one handshake, its report in FILE.
hello() {
  local out=$1 address=$2 name=$3
  shift 3
  timeout 15 openssl s_client -connect "$address" -servername "$name" "$@" \
    </dev/null >"$out" 2>&1 || [ $? -ne 124 ] || echo "error: timed out" >>"$out"
}

# agreed FILE: "TLS version, cipher suite, group", or why there is none.
agreed() {
  local version cipher group
  read -r version cipher < <(sed -nE 's/^New, (TLSv[0-9.]+), Cipher is (.+)$/\1 \2/p' "$1") || true
  if [ -z "${cipher:-}" ] || [ "$cipher" = "(NONE)" ]; then
    if grep -qE 'alert (protocol version|handshake failure)' "$1"; then
      echo refused
    else
      echo "no answer: $(grep -m1 'error:' "$1" | sed -E 's/.*error:[0-9A-F]*:?//; s/:[^:]*\.c:.*//' | tr '|' '/')"
    fi
    return
  fi
  group=$(sed -nE 's/^Negotiated TLS1\.3 group: (.+)$/\1/p; s/^(Peer|Server) Temp Key: (ECDH, )?([^,]+).*$/\3/p' "$1" | head -1)
  # `New,` names the version that brought the suite, which for an ECDHE suite of TLS 1.2 can differ.
  version=$(sed -nE 's/^ *Protocol *: (TLSv[0-9.]+)$/\1/p' "$1" | head -1 | grep . || echo "$version")
  echo "$version, $cipher, ${group:-no group reported}"
}

# chain FILE: each certificate that the server sent, its key and the signature on it.
chain() {
  awk -v dir="$work" '/BEGIN CERTIFICATE/{n++} n{print > (dir "/cert" n ".pem")} /END CERTIFICATE/{close(dir "/cert" n ".pem")}' \
    <(sed -n '/BEGIN CERTIFICATE/,/END CERTIFICATE/p' "$1")
  local cert text subject
  for cert in "$work"/cert*.pem; do
    [ -e "$cert" ] || return 0
    text=$(openssl x509 -in "$cert" -noout -text)
    # A certificate without a subject names its server in the alternative names only.
    subject=$(openssl x509 -in "$cert" -noout -subject -nameopt RFC2253 | sed 's/^subject= *//')
    [ -n "$subject" ] || subject=$(openssl x509 -in "$cert" -noout -ext subjectAltName | sed -n '2s/^ *//p' | cut -d, -f1)
    printf '  - %s: %s, signed with %s, until %s\n' \
      "$subject" \
      "$(sed -nE 's/^ *Public-Key: \(([0-9]+) bit.*$/\1-bit/p' <<<"$text" | head -1) $(sed -nE 's/^ *Public Key Algorithm: (.+)$/\1/p' <<<"$text" | head -1)" \
      "$(sed -nE 's/^ *Signature Algorithm: (.+)$/\1/p' <<<"$text" | head -1)" \
      "$(openssl x509 -in "$cert" -noout -enddate -dateopt iso_8601 | sed 's/^notAfter=//')"
    rm "$cert"
  done
}

echo "Measured $(date -u +%Y-%m-%dT%H:%MZ) with $(openssl version | cut -d' ' -f1,2)."
echo
echo "| Server | Hybrid client | Classical client | TLS 1.2 client | TLS 1.1 client |"
echo "|---|---|---|---|---|"
chains=""
for server in "$@"; do
  [[ $server == *=*:* ]] || usage
  label=${server%%=*}
  rest=${server#*=}
  address=${rest%%,*}
  name=${rest#*,}
  [ "$name" != "$rest" ] || name=${address%:*}
  hello "$work/hybrid" "$address" "$name" -groups "$hybrid:X25519:P-256" -showcerts &
  hello "$work/classical" "$address" "$name" -groups X25519:P-256 &
  hello "$work/tls12" "$address" "$name" -tls1_2 &
  # OpenSSL allows TLS 1.1 only at security level 0; without it the client refuses, not the server.
  hello "$work/tls11" "$address" "$name" -tls1_1 -cipher 'ALL:@SECLEVEL=0' &
  wait
  echo "| $label | $(agreed "$work/hybrid") | $(agreed "$work/classical") | $(agreed "$work/tls12") | $(agreed "$work/tls11") |"
  chains+="- $label"$'\n'"$(chain "$work/hybrid")"$'\n'
done
echo
echo "Certificates:"
echo
printf '%s' "$chains"
