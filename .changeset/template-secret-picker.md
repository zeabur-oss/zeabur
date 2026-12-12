---
default: minor
---

# Keep a template's API key as a secret in the project

A template field that takes a secret, such as the provider API key of Hermes Agent, LobeChat, LibreChat and OpenClaw, the storage keys of Dify or the SMTP login of Ghost, now lists the project's secrets that hold the keys the template reads. Choose one, or choose **New secret**, keep the offered name and paste each value into a password field. A new deployment creates the secret in the same plan. The secret carries the template's labels. Its values stay out of the review and deployment inputs. An upgrade starts with the secret the deployment uses. If you choose a new secret during an upgrade, review and create it separately first. It stays in the project if you cancel the upgrade.
