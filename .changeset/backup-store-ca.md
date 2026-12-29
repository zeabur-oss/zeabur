---
default: patch
---

# Restore from a storage location with a private CA

Zeabur OSS now trusts the CA certificate of the backup location when it reads a backup. Before, Velero could make backups with a CA certificate you entered on the Backups page, but restoring from them there failed with `invalid peer certificate: UnknownIssuer`.
