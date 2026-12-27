---
default: minor
---

# One Security page for each service, and one for the cluster

A service's **Security** page puts what Falco and Trivy Operator found in one place: suspicious actions in plain words with the command, passwords and keys left in the image, and known vulnerabilities with the version that fixes each. It says what to do first. **Overview** and **Needs attention** lead there. **Cluster** → **Security** lists the services with findings, the most serious first, and offers the checks that aren't installed.
