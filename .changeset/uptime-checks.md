---
default: minor
---

# See whether a domain keeps answering

**Regular check** on a domain's page has the cluster open the domain every minute. It shows whether the domain answers now and the share of checks answered over 7 days, draws the response times of 24 hours or 7 days, and lists each outage with its start, length and reason. A project's notification channels can receive **Domain down**. It needs the Prometheus Blackbox Exporter component.
