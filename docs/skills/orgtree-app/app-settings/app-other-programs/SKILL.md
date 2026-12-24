---
name: orgtree-app-other-programs
description: "Explain App settings > Other programs: letting Claude Code or another program on this computer control Orgtree over MCP, its key, port and limits."
---

Up: [orgtree-app-settings](../SKILL.md)

# Other programs

App settings > **Other programs** lets a program on the same computer, such as Claude Code, act as the user: create organizations, hire agents, write to them and answer their questions, without Orgtree's window. It is off until the user turns it on. No agent tool turns it on or makes a key: agents explain these controls and the user operates them. The page exists on a desktop's own engine only; a standalone engine serves the same tools on its own address (`orgtree-standalone-engine`, orgtree-working › runtime).

## Turn it on

1. Turn on **Let other programs control Orgtree**. The first time, a dialog shows the key, and it is shown only then.
2. For Claude Code, copy the ready line, run it in a terminal and start a new Claude Code session. If an earlier connection exists, `claude mcp remove --scope user orgtree` takes it out first.
3. For another program, add an MCP server of type HTTP with the address (`http://127.0.0.1:7432/orgtree/mcp`) and send the key as `Authorization: Bearer <key>`.

It works whenever Orgtree is running, also with no window open, and the switch and the key survive restarts and updates.

## Controls

| Control | What it does |
| --- | --- |
| **Now** | On, off, or that another program has the port, with the address to copy. |
| **New key...** | Makes a new key after a confirmation. The old one stops working at once. |
| **Port** | 7432 unless changed. After a change, programs need the new address. A port that is taken is said on the page and tried again by itself. |

## What a program can do

Whoever has the key can do nearly everything the user can, including hiring agents that run commands on this computer. The tools are the user tools of the standalone engine's MCP endpoint; a tool that works in an organization takes its slug as `org`. It cannot make keys, turn this switch on or off, or change [remote access](../app-remote-access/SKILL.md). What it does is recorded as the user's, through "Another program on this computer".

Only programs on this computer can connect; web pages are refused.

## Not for agents

An agent uses its own `orgtree_*` tools, under its own name and rights. Orgtree leaves this connection out of the MCP servers it offers agents, under whatever name the user saved it, and on Windows refuses it to programs an agent started. Do not look for the key or use it.
