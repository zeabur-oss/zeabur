---
default: minor
---

# New Dragonfly databases follow the operator's image

**New → Database** creates Dragonfly from the catalog template. When you upgrade Dragonfly Operator, the plan lists the databases that move to a new image. A database with one member stops serving requests briefly during the restart. Databases with an explicit image keep it.
