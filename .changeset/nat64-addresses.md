---
default: patch
---

# Zeabur OSS checks the IPv4 address behind a NAT64 address

If your cluster reaches IPv4 through NAT64, Zeabur OSS refuses to connect to addresses in `64:ff9b::/96` that lead to its own machine or to your cloud's metadata service, as it already does over IPv4. This covers image registries, storage and the other addresses you enter. It doesn't recognize a NAT64 prefix of your own.
