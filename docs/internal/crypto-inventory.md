# Crypto inventory

Where Zeabur OSS uses cryptography, for the crypto-agility plan in #1375. One section per surface.
Each entry records:

- **Operation**: what is protected or verified.
- **Algorithm**: configured, or observed in a negotiation.
- **Implementation**: the library or program and its version.
- **When**: when the operation runs.
- **Keys**: where the key or trust root is, and who rotates it.
- **Peers**: the other side and the versions it supports.
- **Open**: questions not yet answered.

Each value is marked **configured** (set by our code or config), **observed** (seen on a running
system) or **upstream** (decided by a dependency or the operator's system, not by us). Links point
to code at a fixed commit.

## Identity, OIDC and JWT

Filled by zeabur-oss/identity#286.

## Kubernetes authentication

Filled by #1385.

## TLS

Filled by #1386.

## SSH

Builder's paths are filled by zeabur-oss/builder#306.

### Zeatend: operator to server

Zeatend has no SSH client or server of its own: it has no SSH dependency, and the operator runs
it as root on each server ([commands](https://github.com/zeabur-oss/zeatend/blob/e0c61c34c5f40291e14d051562a672c94dcf03cc/docs/reference/commands.mdx#L6)).
The SSH session that reaches the server is the operator's OpenSSH client and the server's sshd.

| Field | Value |
|---|---|
| Operation | The operator's shell on the server, from which `zeatend` runs. |
| Algorithm | KEX `ecdh-sha2-nistp256` with the client's defaults; `mlkem768x25519-sha256` when the client asks for it with `-o KexAlgorithms=mlkem768x25519-sha256`. Host key `ssh-ed25519`, cipher `aes128-gcm@openssh.com`, user key Ed25519 from the agent. **Observed** 2026-12-06. |
| Implementation | Client OpenSSH_10.5p1 with LibreSSL 3.3.6 (macOS). Server OpenSSH_10.2p1 Ubuntu-2ubuntu3.8 with OpenSSL 3.5.5 (Ubuntu 26.04.1 LTS), whose KEX list starts with `mlkem768x25519-sha256`. **Upstream**. |
| When | Every time the operator logs in to install, join, upgrade, check or uninstall. |
| Keys | Host keys in `/etc/ssh/ssh_host_*_key`, made by the distribution's openssh-server package; the operator's keys and `known_hosts` on their computer. The operator or the distribution rotates them; Zeatend reads, writes and checks none of them. **Upstream**. |
| Peers | Any SSH client the operator uses. The macOS client offered `ecdh-sha2-nistp256` before `mlkem768x25519-sha256`, so the session ran without a post-quantum KEX although both sides support one. **Observed**. |
| Open | Whether the docs should tell operators to prefer `mlkem768x25519-sha256` in their `ssh_config`. Zeatend's README still says it manages hosts "over SSH"; it runs on the host. |

## Secrets and backups

The other install types are filled by #1387.

### Zeatend: Secrets at rest on K3s

| Field | Value |
|---|---|
| Operation | kube-apiserver encrypts Secrets before it writes them to the datastore (SQLite, or embedded etcd with `clusterInit`). |
| Algorithm | `aescbc`, first provider for `secrets`, then `identity` to read old plaintext. **Configured**: Zeatend sets `secrets-encryption: true` on every K3s server ([k3s.rs](https://github.com/zeabur-oss/zeatend/blob/e0c61c34c5f40291e14d051562a672c94dcf03cc/crates/zeatend-plan/src/k3s.rs#L152-L156)); K3s chooses the provider (**upstream**). `zeatend doctor` reports the provider that writes Secrets ([doctor.rs](https://github.com/zeabur-oss/zeatend/blob/e0c61c34c5f40291e14d051562a672c94dcf03cc/crates/zeatend/src/doctor.rs#L398-L413)). |
| Implementation | K3s v1.37.2+k3s1 (**observed**), the version Zeatend pins. |
| When | Every write of a Secret; reads decrypt with the provider whose key name matches. |
| Keys | `/var/lib/rancher/k3s/server/cred/encryption-config.json` on each server, readable by root (**observed**). Root on the servers holds the key. The operator rotates it with K3s's command; Zeatend doesn't rotate it. |
| Peers | kube-apiserver of each K3s server; all servers must hold the same configuration. |
| Open | RKE2 servers use the same mechanism with RKE2's paths; not rehearsed. |

#### Rotation, rehearsed

On a three-server K3s v1.37.2+k3s1 cluster on embedded etcd, installed by Zeatend, 2026-12-06:

1. `sudo k3s secrets-encrypt rotate-keys` on the first server printed that the keys rotated and
   re-encryption finished. The new key was named `aescbckey-2026-12-06T21:51:36+08:00`; the
   providers became `aescbc` with the new key, then `identity`.
2. `sudo k3s secrets-encrypt status` reported that the server hashes did not match until each
   other server ran `sudo systemctl restart k3s`, one at a time. It then reported
   `All hashes match`. The hash is on each node as the annotation
   `k3s.io/encryption-config-hash`.
3. Secrets written before the rotation still read back. `zeatend doctor` reported `aescbc`.

#### Recovery

A server that lost its key reads no Secret. Restore the datastore from a backup with its own
token, `/var/lib/rancher/k3s/server/token`:

- On etcd: an etcd snapshot from `/var/lib/rancher/k3s/server/db/snapshots/`, with
  `k3s server --cluster-reset --cluster-reset-restore-path=<snapshot>` on one server.
- On SQLite (one server): stop K3s and put back the folder `/var/lib/rancher/k3s/server/db/`.

Zeatend's
docs say a backup without its token can't be restored
([maintain.mdx](https://github.com/zeabur-oss/zeatend/blob/e0c61c34c5f40291e14d051562a672c94dcf03cc/docs/operations/maintain.mdx#L110-L121)).
This path is documented here, not rehearsed.

## Signing and provenance

Filled by #1388.

## Dependencies

Filled by #1384.
