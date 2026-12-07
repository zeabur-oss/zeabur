---
default: patch
---

# A component plan shows field conflicts and can take the fields over

- When kubectl or another tool changed a field that Zeabur OSS writes, the install plan lists the field, the tool that set it, the value now and the value Zeabur OSS writes, before anything is written. The install stops at that step until you choose **Take over fields**, and the write then replaces those values.
- When Flux or Argo CD owns the field, the plan warns that it will write the field back.
- This replaces the two kubectl commands the plan showed for an edited HelmChart.
- `POST /api/v1/cluster/components/{id}/plan` and `apply` take `takeOver`. Each write in the plan has `conflicts` and `takeOver`, and the `edited` warning is gone.
