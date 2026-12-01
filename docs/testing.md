# How Hush was tested

Hush's sound was tuned by ear in level-matched A/B comparisons and backed
by offline measurements. Its code has automated regression tests, and its failure
paths were tested by deliberately breaking them. It runs daily on real PCs
in Discord calls and games.

## Where it runs

| | |
| --- | --- |
| PCs | The developer's PC and a second user's PC |
| Microphone | fifine SC3 USB mic on a desk |
| Apps | Discord, games, and alongside SteelSeries Sonar |
| Rooms | Ordinary rooms with room tone, keyboard and mouse |

## How sound changes are decided

Changes to the sound are not shipped on numbers alone.

1. **Offline renders.** Every candidate change is rendered from the same
   10-second, 48 kHz recording of real speech at a desk. The recording is
   not published, because it is a real voice. `examples/render.rs` produces
   the renders, and `examples/analyze.rs` measures them against the raw
   input, aligned for delay:
   - speech dips, which catch over-suppressed syllables;
   - level in pauses, which shows how much noise is left;
   - frame-to-frame flutter;
   - word tails;
   - delay.
2. **Regression check.** Unchanged settings must reproduce the previous
   release's output byte for byte. That proves a refactor didn't quietly
   change the sound.
3. **Level-matched listening.** The candidate and the current version are
   adjusted to the same loudness and compared by ear. Louder almost always
   sounds better, so matching the levels keeps the comparison fair. Only a
   change that sounds better ships.

Several models and approaches were evaluated along the way, including
neural noise removal, speech detection, speech protection, click guards and
dereverb. Ideas that looked good on paper but lost by ear were rejected.
Their reports stay in the repo so they are not retried without new
evidence:

- [0.4.6 denoiser evaluation](denoiser-evaluation-0.4.6.md): speech
  protection, which stops quiet syllables from fluttering.
- [0.4.7 evaluation](denoiser-evaluation-0.4.7.md): cleaning the noise that
  speech protection mixes back in.
- [Room sound experiment](room-reverb-experiment.md): what is left after
  noise removal. Room reverb measured as the biggest remaining factor, and a
  simple dereverb brought flutter back, so it did not ship.
- [Clicks and ambience under speech (0.4.10)](click-ambience-evaluation-0.4.10.md):
  two prototypes, a click guard and a zero-latency room filter. Both
  measured well on some metrics and sounded clearly worse, so both were
  removed.

Measurements guide the work, but the final decision is always made by ear.

## Automated tests

CI runs `cargo test --workspace --exclude hush-installer --all-targets`
and checks the installer separately on GitHub-hosted Windows machines.
The release gate also compares synthetic
PCM from the candidate and the 1.2.0 APO on the same machine using
`tools/check-pcm.ps1`.

| Area | Tests | Examples |
| --- | --- | --- |
| Audio plugin | 51 active, 1 ignored | Noise and click removal; a single click never opens the gate; soft word endings keep it open; limiter never exceeds its ceiling; other sample rates; real-time worker pacing; stream start without a fast-forward; watchdog and panic fallback; settings that survive garbage and read failures; concurrent settings edits wait instead of failing; the CPU figure averages 10 s and forgets pauses |
| COM integration | 3 | Recreates how Windows' audio engine creates and aggregates the plugin |
| App | 46 active, 2 ignored | Health watch decisions and rate limits; agent state file; window position; app display names; level warnings; diagnostics; settings import validation; version comparison; notification XML; setup lock and named events wait out a previous holder |
| Setup tool | 10 | Repair planning: an unplugged mic, a mic back under a new ID, two mics with the same name; install record and repair task XML |
| Installer | 7 | Payload codec and exact binary match, native shortcut creation in a temporary directory, and shared setup helpers |

## Failure testing

When something breaks, your mic should keep working and Windows audio should
not go down with it.

- **Processing crash.** A panic is injected mid-buffer, including after
  in-place writes. The test checks that the original audio is restored and
  that the stream then passes audio through unprocessed. This exercises a
  Rust unwind. The panic hook runs before the fallback and can still block.
- **Model worker failure.** An injected worker panic falls back to the
  denoiser input while downstream processing continues. A watchdog does the
  same after 400 ms of continuous underruns. Both have tests.
- **Setup.** Switching microphones attaches the new one before releasing the
  old one. Setup checks slot ownership before writing and attempts to roll
  back its endpoint writes if attachment or record saving fails.
- **Byte-for-byte audits.** The [0.4.8 beta audit](beta-audit-0.4.8.md)
  re-checked start-up, recovery and setup, and confirmed the sound matched
  0.4.7 exactly.

## Debug UI screenshots

Build the app with `cargo build --offline --locked --bin hush`. For a static
layout check, set `HUSH_SHOT` to a writable PNG path, `HUSH_PAGE` to
`microphone`, `noise`, `voice`, `test`, `settings` or `about`, and
`HUSH_THEME` to `light` or `dark`, then run `target\debug\hush.exe` for each
page and theme. The window renders off-screen, without focus or a taskbar
button, at your saved window size (1080×720 if none). `HUSH_SHOT_SIZE=WxH`
picks another size, `HUSH_SETTINGS_TAB` a Settings tab, and
`HUSH_SIDEBAR=collapsed` the collapsed sidebar. Leave `HUSH_SHOT_TEST` unset
to avoid opening the microphone.

## Tried it on your setup?

[Open an issue](../../../issues/new/choose) whether it works or not, and
paste the output of **Copy diagnostics** (Settings). A short "works on a
Blue Yeti with Windows 10" helps too.
