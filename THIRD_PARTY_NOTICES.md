# Notices

Orgtree source reused from Maurdekye/claude-orgtree retains its original MIT notice in LICENSE.
Electron, Chromium, Node.js, React, Python and other distributed dependencies retain their own licenses.
Their full license files must accompany packaged distribution; this note does not replace those licenses.

`engine/rs/orgtree-engine/assets/codex-default-instructions.md` is the default prompt of OpenAI's Codex CLI
(https://github.com/openai/codex), as Codex 0.160.0 sends it for a model missing from its catalog,
Copyright OpenAI, licensed under the Apache License, Version 2.0 (https://www.apache.org/licenses/LICENSE-2.0).
Orgtree passes it back to Codex unchanged in the model catalogs it writes for language servers.

The engine's MQTT watchdogs (`docs/rust-engine/mqtt-watchdogs.md`) use rumqttc 0.25.1
(https://github.com/bytebeamio/rumqtt), licensed under the Apache License, Version 2.0. The crates it brings
in are flume, spin, fixedbitset, tokio-stream, rustls-pemfile, rustls-native-certs and rustls-webpki 0.102,
plus schannel, openssl-probe or security-framework/core-foundation on their platforms. Each is under
MIT, Apache-2.0 or ISC terms (license check 2026-10-19).

The backup helper (`engine/rs/orgtree-backup`, `docs/rust-engine/backups.md`) uses rustic_core 0.14.0 and
rustic_backend 0.8.0 (https://github.com/rustic-rs/rustic_core), licensed under Apache-2.0 or MIT. The crates
they bring in are under MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, Zlib, Unlicense, CC0-1.0, Unicode-3.0 and,
for option-ext alone, MPL-2.0 terms (license check 2026-12-29). Its backups use the repository format of restic
(https://github.com/restic/restic); no restic code is included.

The desktop reaction picker's offline emoji table (`apps/desktop/renderer/src/canvas/emojiData.ts`) is
derived from Unicode Emoji 16.0 (`emoji-test.txt`) and Unicode CLDR 46 English annotations
(`common/annotations/en.xml`, `common/annotationsDerived/en.xml`), Copyright © Unicode, Inc., licensed under
the Unicode License v3 (`Unicode-3.0`, https://www.unicode.org/license.txt).

The offline country and subdivision flag emoji font (`apps/desktop/renderer/src/assets/TwemojiCountryFlags.woff2`)
is compiled from Twemoji v17.0.3 graphics (https://github.com/jdecked/twemoji, originally Twitter, Inc. and
other contributors), licensed under Creative Commons Attribution 4.0 International (`CC-BY-4.0`,
https://creativecommons.org/licenses/by/4.0/). Modifications: subset to regional-indicator country/region flags
and UK subdivision tag-sequence flags (England, Scotland, Wales) and packaged as a COLRv0/CPAL WOFF2 font using
`nanoemoji` (Apache-2.0) and `fontTools` (MIT).
