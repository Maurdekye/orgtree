# Orgtree 4.20.0

## Invite files, full access, and keys for scripts

- **Invite files connect another computer to your Orgtree.** Create one, send it, and the other person opens it, sees what it gives, and connects with one button. There are two kinds:
  - **Org access** (`.org-invite`): only the organizations you choose, and no app settings.
  - **Full access** (`.orgtree-invite`): all your organizations, now and later, and your app settings with the provider sign-ins. Give it only to yourself or to someone you trust with your whole computer.
- **Where to create them:** both kinds in **Org settings > Connections**, full access also in **App settings > Remote access**. A file works once, for one computer, for 1 hour, 1 day, or 7 days. You can take it back until it's used. Treat it like a password.
- **In the desktop app, someone with full access can't pass it on.** They can't invite others, create keys, or change remote access. You can change or end their access at any time.
- **It also works with an Orgtree engine without a desktop:** `orgtree-engine invite create`. There, full access includes making invites and keys for others.
- **Keys for scripts.** Under **App settings > Remote access > Full access**, choose **Create key for a script...** to let a cron job or scheduled task change settings, for example **Agents at once** at night. The key is shown once and works until you revoke it. (GitHub #13)
- **Fixed:** two computers whose data folders have the same path are no longer taken for one.

Both computers need Orgtree 4.20.0 for invite files. With an older version on either side, connect by hand as before. If an invite only has an `http` address on your private network, open it only on that same network.

## Readable names for mail hubs

- **Feed mentions show the mail hub's name,** for example `@feed:star-hub/shop-app` instead of `@feed:c4d1e2f3/shop-app`. If two of your hubs have the same name, a few characters are added to tell them apart. Older mentions keep working.
- **Hubs older than Mail hub 2.14.0 keep the old form** until they're updated.
- **The hub that Orgtree hosts gets a Short name field** under **App settings > Mail hub > Hosting**. If you haven't named it, it uses your computer's name.
- **Orgtree now comes with Mail hub 2.14.0.** If you run a mail hub on its own, give it a name (`HUB_NAME`) and take the new `compose.yaml` before you update it. Without a name, it won't start.

## Fixes

- **"Agents at once" also counts for agents that are already waiting.** A higher number starts them right away. After you lower it, running agents finish first.
- **Without a graphics card, Orgtree's window uses much less processor time** while an agent works. Spinners and arriving text then move in small steps. (GitHub #15)
- **Spinners in a popped-out window keep turning** while the main window is minimized.
- **OpenCode no longer counts as "not installed" after a slow start.** Its agents keep their mail, show **Waiting for OpenCode**, and start once it answers. If OpenCode really doesn't work, Orgtree shows the reason.
- **Muse agents wait too** when Muse is slow to answer, instead of failing.
- **OpenCode no longer leaves temporary folders behind.**
- **The note about a changed thinking level says "off"** instead of "none", like the control.
