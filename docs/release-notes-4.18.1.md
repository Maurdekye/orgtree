# Orgtree 4.18.1

## Less lag on the canvas

- **Zooming and opening panels stutter much less while your agents are busy.** After every change in an organization,
  such as a new mail or an updated ticket, each open desk used to redraw all of its messages, and the window stopped
  responding while it did. Now desks redraw only what changed. In a test organization with 44 active agents, tickets and
  mail arriving all the time and two long desks open, the window was blocked 68% of the time while zooming; with this
  version it's 2 to 3%. How much you notice depends on how many long desks you keep open and how busy your agents are.
- **Windows in the background keep up better (Windows).** While the computer was busy, a minimized, hidden or covered
  Orgtree window got almost no computing time, so it could hang for seconds when you came back to it. It now runs just
  below normal priority. Games and other programs at normal priority still go first.

## Known

- The first time something new is drawn, the graphics card can still make the window pause, in our records for up to
  about two seconds.
- Opening the switchboard with many conversations can still take a moment.

## Diagnostics

- When the window stalls, the local stall log now also records what was going on: zooming, which kind of panel or desk
  was opening, and which kinds of change arrived. It holds only fixed words, times and counts, never names or texts, and
  it stays on your computer.
