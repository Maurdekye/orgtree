# Orgtree 4.15.2

## Fixed

- **A window opens after a slow update on Windows.** If an update took longer than 3 minutes, only the tray icon
  appeared and no window could be opened until Orgtree's engine was restarted. The window now opens however long the
  update takes, and if the engine turns the window away at the start, Orgtree tries again when you open it.
- **Faster start.** Orgtree searched its complete transcript history before the first window opened, which could take up
  to two minutes. It now opens without waiting for that search.
