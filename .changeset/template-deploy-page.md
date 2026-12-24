---
default: minor
---

# Deploy an app template from one page, with one click

An app template now opens as a page. The name and the domain come first, then only what the template can't run without. Beside the form, **Will be created** lists the services, databases, domain and resources. **Deploy** deploys at once, without a review, and opens the new service's page. When the cluster refuses the deployment, the form says why; when something needs your decision, you see the changes and confirm them first.

- The name you give the app shows everywhere, and an upgrade keeps it.
- The service's **Overview** shows the account and the initial password that the template created. The password stays hidden until you reveal it.
- When the project already has the template and can't hold a second one, the page says so and offers the upgrade. Upgrades and restores are still reviewed first.

In the API, a `template` change takes `displayName`, a template names its main service in `main`, and a deployed template has `main` and `signIn`.
