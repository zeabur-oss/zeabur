---
default: patch
---

# Member changes, template upgrades, builds and kubectl terminals

- If you close the page while creating an API token, Zeabur OSS finishes issuing it. If you missed the token, select **Issue new token**.
- Sending a new invitation ends the older links even if you close the page. Resetting an account always makes the new setup link.
- Deleting a project removes your kubectl terminals for that project even if you leave the page.
- After a template upgrade stops, the list of versions to restore leaves out the version still running.
- You can add build variables again after removing the last one, even when another build still uses the same Secret.
- An earlier folder upload can no longer replace a newer one for the same build.
- If you reopen a kubectl terminal on the same server, closing the previous one no longer signs you out or closes the new terminal.
