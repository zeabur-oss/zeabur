---
default: patch
---

# Configure dashboard sessions

The dashboard keeps its 1-hour idle and 12-hour overall defaults. Set `global.session.idle` and `global.session.absolute` to change them. The bundled issuer also needs a chart supporting these settings to extend sessions. Set `sessionPersistent` to keep cookies across browser restarts only on trusted devices. This affects every user, including administrators.
