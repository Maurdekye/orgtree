# Orgtree 4.18.3

## OpenCode on Linux

- **Orgtree now finds OpenCode when it was installed from OpenCode's Linux package (`.deb`).** That package puts
  OpenCode's desktop app at `/usr/bin/opencode` and its command-line program at `/usr/share/opencode/opencode-cli`.
  Orgtree used to try `/usr/bin/opencode`, so OpenCode didn't appear under **App settings > Harnesses**. Orgtree now
  uses `opencode-cli` directly and never starts the desktop app.
- **Other installs work as before.** A command-line `opencode` earlier on `PATH`, or installed outside that package
  layout, still wins. Windows is unchanged.
