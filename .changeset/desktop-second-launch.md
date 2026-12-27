---
default: patch
---

# Zeabur Desktop on Linux no longer uses a library with a known flaw

Zeabur Desktop on Linux no longer includes `zbus` 5, which has a known flaw ([RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724)) and no fixed version. If you open the app a second time, it still shows the window that is already open.
