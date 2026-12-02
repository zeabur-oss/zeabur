---
default: patch
---

# cert-manager, Falco and system-upgrade-controller objects read through the fields Zeabur uses

Zeabur now reads cert-manager issuers, Falco's policy reports and system-upgrade-controller plans through the fields it uses. A newer operator that adds a field or a value no longer makes the issuers, alerts or upgrades page fail. A field of another shape leaves out only what needs it, such as whether an issuer can issue wildcard certificates, and the response lists the field.
