---
default: patch
---

# Pages act only on what you chose

- Deleting a service no longer deletes the build of another service that uses the same image repository. The review lists the service's own build, so you can keep it.
- When a replica, a bucket or a backup you opened is gone, the page says so and you choose again. It used to open another one.
- Removing a hostname that two routes use now removes it from each route you chose.
- Ticking every server one by one no longer means **All servers**, which also includes servers that join later.
- Saving the address for kubectl no longer writes the DNS records again, and the other way around.
- Changing a field while **Deploy** waits for the image or repository to be read cancels the click. It used to deploy what you typed afterwards.
