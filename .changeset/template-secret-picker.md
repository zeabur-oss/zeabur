---
default: minor
---

# Keep a template's API key as a secret in the project

A template field that takes a secret, such as the provider API key of Hermes Agent, LobeChat, LibreChat and OpenClaw, the storage keys of Dify or the SMTP login of Ghost, now lists the project's secrets that hold the keys the template reads. Choose one, or choose **New secret**, keep the offered name and paste each value into a password field. The new secret is created in the same review, carries the template's labels, and its values never show in the review or in the deployment's inputs. An upgrade starts with the secret the deployment uses.
