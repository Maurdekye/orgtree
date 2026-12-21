# Claude Opus 5.6 and Sonnet 5.6

Claude Opus 5.6 (`claude-opus-5-6`) and Claude Sonnet 5.6 (`claude-sonnet-5-6`) are now the latest Opus and Sonnet
models. Opus and Sonnet agents set to "latest" (the default) move to 5.6 at their next start. Version 5.5 stays in
each tier's version list, so an agent can be pinned to it.

Both models have a 1M-token context window, the same efforts and the same prices as 5.5 ($4 / $20 and $2 / $10 per
million tokens), so seat costs are unchanged. Haiku stays at 5.5 and Fable at 5.2. Antigravity's Claude tiers stay
at 5.5.

Measured 2026-12-21: both ids answered a turn through Claude Code 2.1.330, which logs `unrecognized_model` for them
and completes the turn. Fast mode for Opus 5.6 is offered as for the rest of the Opus 5 family (inferred, not yet
measured).
