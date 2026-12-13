# Orgtree 4.11.1

## Headless mode

- Existing and new organizations on standalone engines use headless mode by default. Organizations on standalone engines switch to headless mode on upgrade unless they have an explicit setting. While headless mode is on, Orgtree refuses questions and presentations addressed to the user. Turn it off for an organization in **Settings > Autonomy > Headless mode**.

## Fixes and improvements

- The Astra effort picker stays usable when the local Codex CLI does not list Astra 6.3.
- Agents can select Persistent through the hire, rehire, retool, and staff tools for models that support it. The list-tiers tool reports each tier's effort levels and per-version levels for multi-version Codex tiers.
- Each custom app panel can store up to 2,147,483,647 file references.
- A popped-out custom app panel opens as a native window only on the device that popped it out.
