-- Agents on a model of the user's own server can now pick a thinking level, and only a picked one is sent (user
-- 2026-12-27 mc50afa1b4a2a). A level such an agent still carries is left over from an earlier model and was never
-- sent, so it is cleared once. A retired agent keeps its model for a rehire, so it is included.
UPDATE ot.agents SET scope = scope - 'effort', row_version = row_version + 1 WHERE tier LIKE 'ls-%' AND scope ? 'effort';
