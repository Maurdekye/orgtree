# Orgtree 4.15.0

## Messages can go through several mail hubs

When an organization and its contact share more than one mail hub, a message can now go through several of them, so
it still arrives if one is down. The contact sees it once and the agent is woken once.

- **On by default,** also after an update. Every hub involved needs it on, and a hub elsewhere needs Mail hub 2.12.0.
- **To turn it off:** clear App settings > Mail hub > **Deliver through several hubs**. The switch is saved at once,
  without **Save hosting settings**, and only that hub restarts. A hub elsewhere takes `HUB_MULTIHUB=0`.
- **Who can see your messages:** if you and a contact share a private hub and a public one, new messages can go through
  both, and whoever runs the public hub can see them. To keep an organization's mail on your own hub, remove its
  connection to the public one.
- Orgtree uses as few hubs as reach all of the contact's devices, so most messages still take one. A device that is
  closed counts too, if it was used on that hub in the last 30 days.
- Orgtree remembers, also after a restart, which hubs a contact's devices use.
- Mail goes out faster: a slow hub or status report no longer holds it up.
- **Update Hubchat on every device** to 1.10.0. An older Hubchat that is connected to several hubs may show some messages
  twice.
- Files go the same way. If one hub can't deliver a file, it's fetched from another that has it.
- If a hub is down, the message goes through the others at once. If a hub doesn't answer, a text goes through another one
  after 10 seconds. A copy that was already on its way to the stopped hub is sent when that hub is back, for up to
  seven days.
- An organization remembers each hub's signing key when it first connects. A key that changes without the old key's
  signature is not accepted, and that hub is then used as a single hub. Removing the hub and adding it again forgets
  the key.

### Known limits

- New threads go on every shared hub that has this on. A thread you already had goes on the others when somebody in the
  organization next writes in it; its older messages stay on the hub they are on.
- A message with files waits for its hub if that hub is running but doesn't answer.
- A hub that's connected but doesn't answer can delay messages to other people by about 10 seconds.
- Unsending while a shared hub is off: an agent that hasn't read the message yet can still get it, if the sender's app is
  closed when that hub comes back.
- Right after updating from 4.14.4, messages that were still waiting go through one hub only, so they can miss a device
  that's only on another hub.
- A message with a file, or one in a thread, can still get stuck on a hub its contact isn't on.
- Reading a message on one device clears it on another only when the two share a hub.
- A device whose only hub is down gets what was sent meanwhile when that hub is back, for up to seven days.
- If a hub refuses a copy and takes the message as an ordinary one, another hub still gets its copy, so someone who uses
  Orgtree on both may see that message twice.
- Turning a tool on for an agent gives it to the superiors too. An agent in the same team that had the tool set but
  without effect can then use it as well, and Orgtree doesn't say so.
- If every shared hub is down, a message waits and goes out within about 30 seconds of the first one coming back.

## Mail hub switches save themselves

In App settings > Mail hub, the switches for delivery through several hubs, the relay-only door and translation are saved
as soon as you flip them. Text fields, lists and the API key still wait for **Save hosting settings**. Flipping any
switch there, **Require access tokens** included, keeps what you typed elsewhere and didn't save yet.

## The mail hub's database is saved before its upgrade

This version includes Mail hub 2.12.0, which upgrades the hub's database at its first start. An earlier Orgtree cannot
run its mail hub on the upgraded database. Before that first start, Orgtree saves the database in the `mailhub-backups`
folder of its data folder. If it cannot, for example because the disk is full, the hub is not started, nothing is
changed, and the Mail hub settings say why.

**Going back to an earlier Orgtree:** install it, start it, and run `restore-mail-hub.ps1` from `mailhub-backups`. Then
restart Orgtree. Mail that arrived after the copy was made is not in it.
The script also keeps the hub's signing key, so contacts notice nothing when you update again later. If it can't, it
says so: after that update, others use the hub as a single hub until they remove its connection and add it again. Copies
are never deleted for you.

## Add models and versions yourself

When a provider releases a new model or version, you can add it without waiting for an Orgtree update: put a
`model-catalog.json` file in Orgtree's data folder and restart Orgtree. The format, with an example, is under
**Customize model tiers and versions** in [Providers and tools](providers-and-tools.md).

- The file adds to the models that come with Orgtree. Those can't be removed.
- If the file has a mistake, Orgtree keeps using the last version that worked and shows what is wrong in **App settings >
  Providers**.
- If you remove a version that an agent is set to, the agent runs the latest one and says so. Its choice applies again
  when the version is back.
- If you remove a model you added, agents on it can't start until you put it back or move them to another model.

## Gemini Hydrogen is a legacy model

Gemini Helium takes Hydrogen's place at the same seat cost and price. Hydrogen is left out of the model choices unless
**App settings > Runtime > Show legacy models** is on.

- Agents already on Hydrogen keep running.
- The built-in Antigravity team and its Quick chat use Helium where they used Hydrogen. Copies of that team you haven't
  edited follow along.
- Helium is offered only when your Google login's own model list includes it. If it doesn't, those seats wait until you
  pick another model.
- If a Google account lists none of the current Gemini models, none are offered for hiring until **Show legacy models**
  is turned on.

## Voice notes and other files received through a mail hub

- Voice notes, other audio and video received through a mail hub play in Orgtree. They showed "Preview unavailable".
  Files you already received play too.
- Pictures received this way go straight into the agent's context at the start of a turn, as pictures attached in
  Orgtree do. The agent used to get only the file.
- SVG pictures received this way show, and every received file downloads under its own name.

## Agents can hear voice notes

- Agents on Astra 6.3 and on every Gemini model are given voice notes and other recordings as sound, in chats and
  threads, also while they are working. It works for M4A, MP3, WAV and Ogg up to 5 MB and 10 minutes.
- In the Docker image with the agent programs (`-agents`), Gemini agents get recordings and pictures only as
  files, because the Antigravity in that image is too old. This will be fixed in the next version.
- The same goes for recordings and pictures that one agent attaches for another, if the recipient may read the file.
- Other models can't hear them through Orgtree yet. Those agents get the file and are told that it is a recording, so
  they can transcribe it with something they already have, or say that they can't listen to it. Orgtree makes no
  transcripts itself.
- The transcript shows what an agent was given as sound.
- If the provider refuses a recording, the agent goes on and gets the message again with the file.
- Pictures sent to a working agent go straight into its context on Codex and on Antigravity's Gemini models. They used
  to wait as files.

## Tools can be granted past the superior

- In an agent's settings and in a new hire's draft, you can turn on a tool, Orgtree tool group or MCP server that the
  agent's superior doesn't have. The superiors get it too, as with folders, and Orgtree shows which ones before you save
  or hire.
- Saving another setting no longer passes up folders, tools or access levels that were stored on the agent without
  having any effect.
