# Crypto inventory

This page lists every place where Zeabur OSS depends on cryptography: what each place protects,
which algorithm it uses today, who holds the keys, and who can change them. We need this list
before we can move any of these places to post-quantum algorithms (the plan is in #1375). A
change to one algorithm often breaks a peer that nobody remembered, so the list also names the
other side of each connection and the versions it supports.

## How to read an entry

Each entry starts with a short summary: what happens, whether it is already post-quantum safe,
and what someone must do about it. The details follow, and answer the same questions every time:

- **What it protects**: the data or the action that the cryptography keeps safe.
- **Algorithm**: the algorithm in use. For a connection, this is what the two sides agreed on.
- **Software**: the program or library that does the work, with its version.
- **When it runs**: at install, on every request, once a day, and so on.
- **Keys**: where the key or the trusted certificate is stored, and who replaces it.
- **Other side**: the clients or servers it talks to, and what they support.
- **Open questions**: what we do not know yet.

A value can come from three places, and the entry says which, because it decides who can change
it:

- **We set it**: our code or configuration chooses it, so we can change it in a release.
- **We saw it**: we read it on a running system. It can change when an upstream version changes.
- **Upstream sets it**: a dependency or the operator's own system chooses it. We can only
  document it or ask upstream.

Links to code point to a fixed commit, so they still show the same lines after the code changes.

## Identity, OIDC and JWT

Not written yet: zeabur-oss/identity#286.

## Kubernetes authentication

Not written yet: #1385.

## TLS

Not written yet: #1386.

## SSH

Builder's SSH connections are not written yet: zeabur-oss/builder#306.

### Zeatend: the operator's SSH session to a server

**In short.** Zeatend does not use SSH itself. The operator logs in to each server with their
own SSH client and runs `zeatend` there as root. So the SSH session belongs to the operator's
computer and the server's operating system, not to Zeatend. Both sides that we tested support
the post-quantum key exchange `mlkem768x25519-sha256`, but the macOS client prefers a classical
one, so the session is classical unless the operator asks for the post-quantum one. Zeatend
cannot change this; its docs could tell operators how.

Zeatend has no SSH library among its dependencies, and its docs tell the operator to run it as
root on each server
([commands](https://github.com/zeabur-oss/zeatend/blob/e0c61c34c5f40291e14d051562a672c94dcf03cc/docs/reference/commands.mdx#L6)).

**What it protects.** The operator's shell on the server, from which they install, join,
upgrade, check or uninstall with `zeatend`.

**Algorithm** (we saw it, 2026-12-06). With the client's default settings, the key exchange was
`ecdh-sha2-nistp256`, which is not post-quantum. With
`ssh -o KexAlgorithms=mlkem768x25519-sha256`, the same two machines agreed on the post-quantum
hybrid instead. In both cases the server proved its identity with an `ssh-ed25519` host key, the
data was encrypted with `aes128-gcm@openssh.com`, and the operator signed in with an Ed25519 key
from their SSH agent. A post-quantum key exchange protects recorded traffic from later
decryption; it does not make the Ed25519 signatures post-quantum.

**Software** (upstream sets it).

- Client: OpenSSH_10.5p1 with LibreSSL 3.3.6, as shipped with macOS.
- Server: OpenSSH_10.2p1 Ubuntu-2ubuntu3.8 with OpenSSL 3.5.5, on Ubuntu 26.04.1 LTS. The
  server lists `mlkem768x25519-sha256` first among its key exchanges.

**When it runs.** Each time the operator logs in to a server.

**Keys** (upstream sets it). The server's host keys are in `/etc/ssh/ssh_host_*_key`; the
distribution's `openssh-server` package creates them. The operator's own keys and their
`known_hosts` file are on the operator's computer. The operator or the distribution replaces
these keys. Zeatend does not read, write or check any of them.

**Other side.** Any SSH client the operator chooses. We tested the macOS client only. It offers
`ecdh-sha2-nistp256` before `mlkem768x25519-sha256`, which is why the default session was
classical even though both sides support the hybrid.

**Open questions.**

- Should Zeatend's docs tell operators to put
  `KexAlgorithms mlkem768x25519-sha256` first in their `ssh_config`?
- Zeatend's README still says it manages hosts "over SSH". It runs on the host, so the README
  should say that instead.

## Secrets and backups

The other install types (not Zeatend) are not written yet: #1387.

### Zeatend: Kubernetes Secrets stored on K3s servers

**In short.** On a cluster that Zeatend installs, K3s encrypts every Kubernetes Secret with
AES-CBC before it writes the Secret to disk. Zeatend turns this on; K3s picks the algorithm and
creates the key. The key sits in a file on each server, readable by root. The operator replaces
it with one K3s command and a restart of the other servers; we rehearsed this on a three-server
cluster and it worked. If the key is lost, the Secrets can only come back from a backup that was
taken together with the cluster's token.

**What it protects.** Kubernetes Secrets in the cluster's database: SQLite on a single server,
or etcd when the cluster has several servers. kube-apiserver encrypts each Secret before it
writes it.

**Algorithm.** `aescbc`. K3s writes new Secrets with `aescbc` and can still read Secrets that
were stored unencrypted before encryption was turned on (the `identity` provider).

- We set it: Zeatend sets `secrets-encryption: true` on every K3s server
  ([k3s.rs](https://github.com/zeabur-oss/zeatend/blob/e0c61c34c5f40291e14d051562a672c94dcf03cc/crates/zeatend-plan/src/k3s.rs#L152-L156)).
- Upstream sets it: K3s chooses `aescbc`. AES-CBC is a symmetric cipher, so a quantum computer
  does not break it the way it breaks public-key algorithms, but it is not the AES-256-GCM that
  #1375 asks for.
- `zeatend doctor` shows which algorithm currently encrypts new Secrets
  ([doctor.rs](https://github.com/zeabur-oss/zeatend/blob/e0c61c34c5f40291e14d051562a672c94dcf03cc/crates/zeatend/src/doctor.rs#L398-L413)).

**Software** (we saw it). K3s v1.37.2+k3s1, the version that Zeatend installs.

**When it runs.** Every time a Secret is written. When a Secret is read, K3s decrypts it with the
key whose name is stored with it, so Secrets written with an older key still read back.

**Keys** (we saw it). The key is in `/var/lib/rancher/k3s/server/cred/encryption-config.json` on
each server, readable by root only. Anyone with root on a server can read every Secret. The
operator replaces the key with K3s's own command (below); Zeatend never replaces it.

**Other side.** The kube-apiserver of each K3s server. All servers must have the same key file,
or a server cannot read Secrets that another server wrote.

**Open questions.** RKE2 uses the same mechanism with its own paths. We have not rehearsed it on
RKE2.

#### Replacing the key: what we did and what happened

On 2026-12-06 we replaced the key on a cluster of three Ubuntu 26.04 servers, running K3s
v1.37.2+k3s1 on etcd, installed by Zeatend (zeabur-oss/zeatend#184):

1. On the first server, `sudo k3s secrets-encrypt rotate-keys` said that the keys were rotated
   and that every Secret was encrypted again. The new key was named
   `aescbckey-2026-12-06T21:51:36+08:00` and was put first, before the `identity` provider.
2. `sudo k3s secrets-encrypt status` then said the servers' key files did not match. We
   restarted K3s on each of the other servers, one at a time, with `sudo systemctl restart k3s`.
   After that, the command said `All hashes match`. (Each node keeps the hash of its key file in
   the annotation `k3s.io/encryption-config-hash`.)
3. Secrets that were written before the change still read back, and `zeatend doctor` still
   showed `aescbc`.

#### If a server loses its key

A server without its key cannot read any Secret. The only way back is to restore the cluster's
database from a backup. A backup is useless without the cluster's token,
`/var/lib/rancher/k3s/server/token`, from the same time; Zeatend's docs already say this
([maintain.mdx](https://github.com/zeabur-oss/zeatend/blob/e0c61c34c5f40291e14d051562a672c94dcf03cc/docs/operations/maintain.mdx#L110-L121)).

- With etcd: take a snapshot from `/var/lib/rancher/k3s/server/db/snapshots/` and run
  `k3s server --cluster-reset --cluster-reset-restore-path=<snapshot>` on one server.
- With SQLite (one server): stop K3s and put back the folder `/var/lib/rancher/k3s/server/db/`.

We have not rehearsed these steps.

## Signing and provenance

Not written yet: #1388.

## Dependencies

Not written yet: #1384.
