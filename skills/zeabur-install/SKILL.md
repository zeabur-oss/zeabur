---
name: zeabur-install
description: Install Zeabur OSS on the person's server or existing Kubernetes cluster by following its docs. Use when the person asks to install or set up Zeabur OSS.
---

# Install Zeabur OSS

Follow the docs; don't rebuild the steps from memory.

- A server without Kubernetes: https://oss.zeabur.com/docs/zeabur/install/one-command.md
- A server or cluster that already runs Kubernetes:
  https://oss.zeabur.com/docs/zeabur/install/existing-cluster.md

## How to work

1. Ask for the server's address and how to reach it over SSH, or for the kubeconfig context.
2. Check the server first and tell the person what you found.
3. Before each change to the server or the cluster, say what you will do and wait for a yes.
4. At the end, give the person Zeabur OSS's address and the link that creates the admin account.
   Don't open that link yourself: the person makes their passkey on their own device.

## What stays with the person

- Getting the server and paying for it.
- DNS records for their own domain.
- Opening the admin link and creating the passkey.

After the install, the `zeabur` skill deploys and changes things in Zeabur OSS.
