# Orgtree 4.11.0: app topics

- **App events are now topics.** An app can declare a topic filter, such as `sensors/#`,
  and fire any name it matches (`sensors/kitchen/temp`) without listing each one.
  Agents listen to one exact event as before, or to a topic filter or regular
  expression, optionally only for data matching a pattern. A fire can be retained:
  the panel keeps that name's last data, and a new listener that asks for it gets it
  once. Event and topic names can now be up to 2048 characters.
- **Everything you already have works unchanged:** existing apps and their declared
  events, fire calls, agents' listeners, permissions, History and the Fire event tab.
- **Update computers you share an organization with.** An older Orgtree hosting a
  newer computer's app panel lists a topic filter as if it were an event (firing it
  is refused), can't keep a retained value, and shows a topic listener without its
  name.
- **Downgrading** to an earlier Orgtree leaves agents' topic listeners in place but
  silent; event listeners keep working.
- **A busy topic fills History sooner.** A panel's History keeps its newest 256 rows,
  so a frequently fired topic pushes older fires and start/stop rows out faster. Its
  name filter still finds one name's fires.
