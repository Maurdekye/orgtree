# In-chat media cards

USER 2026-10-25 21:45:44Z approved the proposed defaults for 4.5.0
(m50c447216390, relayed through the coordinator; implementation GO m04eef5bbee29).

Video and audio attachments and delivered files use one shared card in every
chat transcript placement: desk, floating/pinned chat and pop-out. Existing
images retain their inline thumbnail, lightbox and download behavior. Composer
staging and the separate Files list keep their compact previews/rows.

Audio works like video (USER 2026-11-10 m3ef1104c77c6, "audio downloads should have
the audio player already visible, there shouldnt be a button to press to reveal it";
this replaces the 4.5.0 **Play audio** button): its player shows on render with
`preload="metadata"`, no autoplay and no button; audio uses one control row. A video opens when its card is
rendered and on screen (USER 2026-10-30 m478dfd75cf44, "inline videos should open
automatically, just not play until clicked"; this replaces the 4.5.0 "after
Play" for video only): the player and its first frame show, loaded with
`preload="metadata"` through the same authorized route, with no autoplay and no
separate Play button. Its own native controls start it. Video fits the card width
and stays at most 320 px high. Both release their source when the card scrolls
offscreen, its document hides, it unmounts or its file/chat/org identity changes;
a released video reopens paused when it is back on screen, and nothing ever
resumes playing automatically. A video that is the document's fullscreen element
is never released because its card reports offscreen. Controls own their normal
clicks and keyboard input; middle-button canvas pan keeps its existing behavior.

## Voice notes

USER 2026-12-31 (me3c9dead366f): a voice note is Hubchat's player alone, everywhere a file is shown: play, a waveform to
seek on, the times. No card, name or size. What a voice note is goes by its name (`canvas/voicenote.ts`), so one recorded
as WebM is sound, not a video. Any other sound file keeps its card.

- **Download** comes first in the menu of whatever it is in (`voiceNoteAt` in `contextmenu.tsx`): a chat bubble, a desk
  row, or none (`ObjectMenuBoundary`).
- The line that says how an agent got it, and a delivery's note, stay under the player. So does an upload's progress.
- The card is back, with the reason, when it can't be played.
- List rows and quotes without text say "Voice note" (`filesLine` in `attachonly.ts`). The Files tab keeps the file names.
- A finger that rests on the waveform opens the menu and moves nothing. One voice note sounds at a time.
- `voiceplayer.tsx` is Hubchat's `VoicePlayer.tsx`: change both. Tests: `tests/voicenotes.test.tsx`.

## Maximize (fullscreen), USER 2026-10-30

The native fullscreen button calls `element.requestFullscreen()`. Electron asks the
session's permission handler for `fullscreen` before it lets the window go
fullscreen, and `configureEngineSession` (`apps/desktop/main/windows.ts`) used to
grant only `clipboard-sanitized-write`. A denied request never settles (measured:
still pending after 8 s, no rejection), so the button simply did nothing
(USER md731a537e304, "i cant maximize inline videos"). The handler now grants
`fullscreen` on the same terms as the copy gesture: the main frame of a trusted
app document, or of a registered pop-out. Subframes, unregistered windows and
artifact windows stay denied, as do clipboard reads and every other permission.
Anything new that needs an Electron permission needs its grant there too.
Measured at the same time: the card's `IntersectionObserver` did not report the
card offscreen while its video was fullscreen, so the release guard above is
defensive, not the cause.

The playback ceiling is 256 MiB (268,435,456 bytes), enforced on the opened file
by the engine even when displayed size metadata is missing or outdated. Larger
files remain downloadable. MP4/WebM video and MP3/WAV/Ogg/M4A/AAC/FLAC audio are
offered where Chromium supports them. Container support does not promise every
codec. Unsupported, missing, changed or corrupt media keeps the filename, size
and Download fallback. There is no transcoding or codec installation.

## File and sandbox boundary

Players accept only the app's relative `/api/orgs/.../nodes/.../file?path=...`
URLs. The optional `media=true` query is a read-only playback representation.
The existing org/node resolution, folder scope, inbox-enabled check and explicitly
named mail/delivery file checks run before the media branch. There is no new
filesystem bridge, direct `file://` access, remote media URL or permission grant.
Electron sandbox, context isolation and no-Node settings remain in force.

A file received through a mail hub is `uploads/<org>/@org-inbox/<incoming id>/<n>.part` on disk, so its own
path has no format. The route takes the name it was sent under from the engine's records (`http/received_file.rs`:
the arrival's `ot.net_downloads` row, else the org's own mail that names the file), after the same access checks.
The name comes from the sender, so it only picks from the fixed lists: a media type for playback, a picture type for
an ordinary read. Every other received file is `application/octet-stream`, with its own name for the download, and an
SVG carries a sandboxing `Content-Security-Policy`. The page can't name a format. Rig proof:
`tools/rig/proofs/received-media.mjs`.

The ordinary Download path is otherwise unchanged. Playback refuses nonregular files,
unknown extensions and files over the ceiling, then streams from one opened
handle in at most 64 KiB chunks with a size snapshot/take bound. Full reads return
200; one bounded/open-ended/suffix byte range returns 206. Invalid, multipart or
unsatisfiable ranges return 416 with `Content-Range: bytes */size`. Responses
use a fixed allowlisted media type, `nosniff` and `no-store`. Media files are
decoded as media, never executed as HTML. The private headers/path and stream
body use `#[nolog]`; the existing outer file-route body suppression is retained, and the normal wire log
shows the route with its parameter names only (`...file?path=****&media=****`), since the `path` value is a
private file path; verbose logs keep the whole query.

Files can still change after admission. Growth cannot extend the response past
its captured size; truncation or replacement can make playback fail. This route
retains the existing canonical-path authorization and its local-disk race model;
it does not establish a new sandbox against a process that can rewrite those
authorized files.

## Tool parity and verification

Play, pause, seek and volume are local presentation controls with no durable
write. Agents still deliver/list the same files with the existing message,
file-delivery and `orgtree_files` tools within their ordinary authority. The
downloaded file is available to existing authorized file/shell/computer-use
workflows; there is no new tool granting file access or controlling a user's
audio output.

Focused mounted tests cover both delivery and message cards, no eager audio
source, a video opening on render and only while on screen, explicit audio Play,
source/offscreen/unmount cleanup, no release while fullscreen, control-key
ownership and fallbacks. `tests/video-fullscreen-native.probe.ts` (run by
`tests/video-fullscreen-native.run.mjs`, Session 0, muted) runs the real
`configureEngineSession` in Electron: a video in the trusted window and in a
registered pop-out maximizes, a subframe and an unregistered window do not. Native tests exercise the actual streaming module's ranges, exact
bodies, headers, cap and file-growth bound; the whole engine compile validates
its route integration. The isolated renderer capture generates synthetic WebM,
WAV and PNG files and exercises Chromium playback. It does not use live data,
an actual hub or the installed app. Full placement and platform hands-on checks
remain phase-2 release work.

## Pictures in an agent's turn

`runtime/attached_image.rs` decides which attachments every program is shown as pictures: PNG, JPEG, GIF and WebP by
the file's extension, and for a file received through a mail hub (`@org-inbox/<incoming id>/<n>.part`) by the name it
was sent under, when the file's first bytes agree. The bytes give the type. A file that only claims to be a picture
stays a file. The 5 MiB limit is the same for both. The agent's `[ATTACHED FILE: ...]` line names what a received file
was sent as. Whether a picture joins a running turn, and recordings as sound: [recordings and pictures in an agent's
context](voice-attachments.md). Where it can't, the line says so, and for a received one also to copy it to a name with
the picture's extension, because tools that open pictures go by it.
