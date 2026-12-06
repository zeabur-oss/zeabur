---
default: patch
---

# Zeabur Desktop's text reads like a desktop app in all three languages

- Progress, error and status lines in Zeabur Desktop use the phrasing of desktop apps in each language. In Traditional Chinese, 「正在找 aws…」 now reads 「正在尋找 aws…」.
- When Zeabur can't find the exec plugin a context names, the context says "Can't find aws" instead of "aws isn't installed": the plugin may be installed where Zeabur does not look.
- The shell notice says that reading the shell's environment variables failed or took more than 10 seconds.
- Errors no longer start with the app's name: "Couldn't open dev" instead of "Zeabur can't open dev".
- In Chinese, a context, cluster or file name written in Chinese no longer gets a space before it.
- Simplified Chinese uses “重试” for "Try again", as macOS does.
