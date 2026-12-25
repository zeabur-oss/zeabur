---
default: patch
---

# After you apply changes, Zeabur OSS keeps what you typed and says what it doesn't know

- **Undo** after scaling goes back to the number of replicas the review showed, also when someone else scaled the service while your page was open.
- If the connection drops while changes are applied, Zeabur OSS says that they may or may not be applied and reads the project again. **Review what is left** shows what is still missing.
- Settings you change while other changes are applied stay in the list of pending changes.
- If you leave the upload form before its review opens, your files are uploaded once you confirm the review.
