# Orgtree 4.15.1

## Docker image with the agent programs

- **Gemini agents in the `-agents` image can hear voice notes and see pictures.** The image installed Antigravity
  1.5.9, which is too old for that, so recordings and pictures came only as files, and compacting a conversation was
  refused. It now installs 1.6.1. The first start of the new image downloads it once (about 130 MB) and leaves your
  Antigravity sign-in as it is.
