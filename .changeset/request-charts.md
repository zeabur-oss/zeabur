---
default: minor
---

# Usage shows a service's requests, error rate and response time

A service's **Usage** tab has three more charts: how many requests reach it through its domains, the share answered with a 5xx, and the time within which 95% and half of them were answered. They follow the tab's time range, and pointing at one chart shows the same time in all of them. The error rate marks restarts.

The numbers come from the Request metrics component. Without it, the tab offers to install it, and counting starts from then. A service without a domain, a range without requests and counting that stopped each have their own message.

The same numbers are at `GET /api/v1/projects/{project}/services/{kind}/{name}/requests`.
