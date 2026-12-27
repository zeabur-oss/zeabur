---
default: minor
---

# Apply service changes from the bar

Select **Apply** in Networking, Variables or Settings to save pending edits together. The bar names scratch paths that will be emptied, such as `/tmp`. Zeabur OSS checks the changes first and asks for confirmation if they could interrupt the service, erase other data or have effects the bar did not show. **Details** opens the diff and YAML.

The bar shows how many new replicas are ready, explains a stalled rollout and offers **Undo** after scaling. You can leave while replicas are replaced.
