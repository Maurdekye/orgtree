# Orgtree 4.11.0

## App topics

- Apps can declare a topic filter such as `sensors/#` and fire matching names without declaring each one. Agents can listen to exact names, topic filters, or regular expressions, and can also match the payload. A panel can retain the last value for a topic and deliver it once to a new listener that requests it. Event and topic names can be up to 2,048 characters.
- Existing app events, listeners, permissions, and Fire event controls continue to work. Update the computers that share your organizations before relying on filters or retained values. Downgrading leaves topic listeners in place but silent. Frequent fires can fill a panel’s 256-row History sooner.
- An app can make up to 3,600 engine actions per minute. App events are delivered in batches that drain faster under load and preserve order for each listener. The outbox still caps pending fires at 128 and pending recipient deliveries at 8,192 per app.

## Astra 6.3 and Persistent effort

- Astra 6.3 is now the latest Astra version. Unpinned Astra seats switch to it once, and the first turn costs more because it starts with a fresh prompt cache. Astra 6.3 requires Codex CLI 0.177.1 or newer. Pin Astra 6.2 until you update the CLI.
- Persistent appears after Max on the effort picker for models that offer it. It lets Astra 6.3 work on a task for up to 24 hours. Effort pickers follow the selected model version. If a seat has Persistent saved and the selected model does not offer it, or Orgtree cannot confirm its capabilities, the turn uses Max. Persistent is available through the picker. Agents cannot set it through tools in this release.

## Fixes and improvements

- Windows can display country and UK subdivision flag emoji offline in the reaction picker and message surfaces.
- Links in a project’s Mail and Ack tabs open the right message when object mentions wrap.
- Popped-out custom app panels show window controls in the header. Closing the panel from the header hides it.
- The engine keeps responding while it bundles large HTML presentations. Diagnostics record sizes without logging presentation content.
