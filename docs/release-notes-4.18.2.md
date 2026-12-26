# Orgtree 4.18.2

## Less lag with many chats open

- **Open desks no longer redraw for every change elsewhere in the organization.** Each one also asks the engine far less
  often. In a test organization with 37 chats open in the switchboard, 20,000 mails and changes arriving all the time,
  the window was blocked 75 to 79% of the time with 4.18.1; with this version it's 25 to 33%. How much you notice
  depends on how many chats you keep open and how busy your agents are.
- **The switchboard opens with a much shorter pause:** about 0.1 to 0.2 seconds instead of 0.4 to 0.5 in the same test.
  The chats on screen appear first, and the others follow within a few seconds.

## Known

- When one of a desk's tabs gets its first content, the desk can show that up to two seconds later than before.
- The first time something new is drawn, the graphics card can still make the window pause, in our records for up to
  about two seconds.
