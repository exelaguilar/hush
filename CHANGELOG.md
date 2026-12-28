# Changelog

## 1.3.2

**Fixes**
- Noise removal can now be set up on microphones whose driver has no audio
  effects entry in Windows, such as some basic USB microphones. Setup used to
  stop with *The system cannot find the file specified (os error 2)*.

**A tidier window**
- The sidebar button sits next to the Hush name in the sidebar.
- Main buttons are dark on light and light on dark, so your accent color
  marks what is selected or in focus.

## 1.3.1

**Fixes**
- Reinstalling or uninstalling Hush no longer fails with *Could not stop
  the installed Hush process* while the Hush window is open. Setup now
  closes every Hush process directly, ignores ones that have already
  exited, and waits until they are gone before replacing files.

## 1.3.0

**Fixes**
- Installing, switching microphones and repairs no longer fail with *os
  error 1051* when another service that uses Windows audio is running,
  such as the Windows MIDI Service. Setup stops those services first and
  starts them again afterwards.
- Automatic repair tasks get three minutes, enough to wait for another
  setup and restart Windows audio. A repair that cannot start no longer
  overwrites the result of the last one.
- The installer creates the Start menu shortcut without PowerShell, always
  writes `install.log`, and can't be closed halfway through installing.

**A cleaner window**
- *Clean Mic* is now called **Noise removal** everywhere: the header
  switch, tray menu, notifications and installer.
- The live status (*Ready*, *Talking · Discord*, warnings) sits in a card at
  the bottom of the sidebar. The header is one row: your microphone and the
  Noise removal switch.
- **Settings** is split into General, Shortcuts, Tuning and Support tabs.
  Choose System, Dark or Light, and pick an accent colour (with a hex box).
- The sidebar can collapse to icons. Settings tabs, the theme picker and
  voice presets share one segmented control.
- **About** shows the full-size logo, the version and build date, and what
  Hush does. Its actions sit on the right of each row.
- Confirmations open in a dialog and messages appear as toasts in the
  bottom-right corner. Windows 11 uses Segoe UI Variable.

The sound is unchanged from 1.2.0.

## 1.2.1

**Fixes**
- The status badge shows the apps using your microphone again, for
  example *Active · Apex Legends, Discord*. Hover it to see every app.
- Text in the Hush window can be selected and copied with Ctrl+C.
- *Hold to hear original* no longer rewrites your settings file. It goes
  back to normal by itself if the window stops responding.
- Changing a setting from the tray or a hotkey while the window is saving
  no longer fails with *Could not change Clean Mic*.
- **About → Status** shows Clean Mic's CPU load averaged over the last
  10 seconds, so it no longer jumps between readings.
- *Mic Test* and the mute hotkey use the exact microphone you picked, even
  when two microphones have the same name. Stopping a test keeps your
  last take and releases the microphone.
- Automatic repair waits for another Hush setup or repair to finish
  instead of failing after two minutes with *The repair did not finish in
  time*.
- The tray app no longer quits silently if it restarts right after closing.
- The header shows *Processing degraded* when Clean Mic had to fall back to
  your unprocessed microphone, and the health watch waits again after
  sleep.

**Safer setup**
- The install record and repair results live in a protected machine
  location, and the repair tasks check where they run from.
- Installs and upgrades put back the previous program files if copying
  fails, and the installer writes a log to `%ProgramFiles%\Hush\install.log`.
- Uninstalling from *Installed apps* waits for removal and shows the
  result. Setup attempts to remove its lock file during uninstall.

**Behind the scenes**
- Releases check the sound byte for byte against 1.2.0, verify that the
  installer contains the exact binaries just built, and can safely be
  re-run.

The sound is unchanged from 1.2.0.

## 1.2.0

**New**
- Clean Mic reports its own CPU use. *About → Status* and *Copy
  diagnostics* show it, for example *Clean Mic's CPU use: 2.4% of one core*,
  measured inside the audio engine over the last second. On the developer's
  PC it reads 0.8% to 3.4% during a Discord call.
- Optional *Clean Mic on/off hotkey* (Settings), off by default. It flips
  Clean Mic from anywhere for a quick before and after in a call or game.

**Fixes**
- Apps using your microphone show their real names, such as *Apex Legends*
  instead of *R5apex_dx12*. Hush uses the program's description, else its
  window title, else its file name. This also applies to the "another
  microphone" hint.
- Uninstalling now also removes the notification identity and the `hush:`
  link that opens Hush from a notification.
- *Mic Test* only opens your speakers when you turn on *Hear myself* or
  play back a recording.

**Lighter**
- The window draws live meters at 20 frames a second instead of 30, and
  only on the pages that show meters (Noise & Gate, a running Mic Test).
  Other pages update four times a second.
- The plugin's helper thread inside the audio engine wakes 4 times a second
  instead of 20 when no audio is flowing.

**Behind the scenes**
- The release workflow builds, tests and publishes in parallel jobs.

## 1.1.0

**Much lighter in the tray**
- Hush now runs as two processes. The tray part (tray icon, microphone
  health watch, repairs, mute hotkey and notifications) never loads graphics.
  It uses about 3 MB of memory instead of 75 to 250 MB, with 7 threads
  instead of 48, and a fraction of the idle CPU time.
- The window is its own process, started when you open Hush and gone when you
  close it, so the graphics driver's memory is only used while you look at it.
- The microphone health check caches the device list and audio sessions
  between checks and only rescans when Windows reports a device change.

**New**
- The status badge shows which apps are using your microphone, for example
  *Active · Discord*.
- The window reopens where you left it, unless that spot is no longer on a
  screen.
- A dot next to *Microphone* in the sidebar shows when your mic needs
  attention.

**Fixes**
- The installer now creates the two repair tasks. Since 1.0.0 it ran the
  setup step from a staging folder, which the tasks refuse to point at, so
  automatic repair after a replug could not run without an administrator
  prompt. Install 1.1.0 once to get them.
- The setup hint no longer assumes you use SteelSeries Sonar: it warns about
  any other app's virtual microphone.
- Closing the window while *Hold to hear original* is pressed no longer
  leaves Clean Mic bypassed.

**Behind the scenes**
- CI runs the release build and the tests in parallel and keeps its cache.
  1.0.1's CI was cancelled by its time limit even though every test passed.
- Clippy warnings fail the build now that there are none.

## 1.0.1

**Fixes**
- If *Audio enhancements* are switched off for your microphone, Windows skips
  Clean Mic entirely. Hush now says so, with a *Sound settings* button, instead
  of restarting Windows audio and blaming an app.
- The mute hotkey no longer falls back to another microphone when yours is not
  plugged in. It says *Microphone not found.* instead.
- The live meters recover when Clean Mic is reinstalled while Hush is running.
- Mic Test: the level card is now *What others hear* and shows *Silent* in a
  quiet room instead of -100 dB.
- Light theme: clearer switches, slider rails, badges and warning text.

**Notifications**
- Clicking a notification opens Hush.

**Lighter on your PC**
- The mute state updates from Windows' own change notifications instead of
  polling every second, the tray tooltip is only refreshed when it changes, and
  Hush reads the install status less often.

**Behind the scenes**
- One shared microphone lookup, the window code split into smaller files, and
  the screenshot and theme developer switches exist only in debug builds.

## 1.0.0

**Clean Mic stays on**
- Hush watches your microphone. If it is unplugged, you get a notification,
  and when it comes back without Clean Mic (Windows dropped the effect, or the
  mic reappeared on another USB port), Hush puts Clean Mic back by itself.
- If an app is recording from your mic but Clean Mic is not processing it,
  Hush restarts Windows audio once to reload it, then tells you if an app is
  still bypassing it.
- Repairs run through two on-demand scheduled tasks created by Setup, so they
  need no administrator prompt. Automatic repairs never show one; *Fix now*
  may, on installs without the tasks.
- New settings: *Repair Clean Mic automatically* and *Notifications*.
- The device list refreshes when microphones are plugged in or removed, and
  has a *Refresh* button.

**App**
- New logo.
- Warning on the Microphone page when your mic clips or is too quiet.
- *Mute hotkey* (off by default): mutes your microphone in every app, with the
  state shown in the tray.
- *Copy diagnostics* on Settings and About, replacing the terminal commands
  for bug reports.
- *Save tuning* / *Restore tuning*, and *Export* / *Import* of mic settings.
- *Open recordings folder* on Mic Test, and *Mic Test* in the tray menu.
- *Check for updates* on About, only when clicked.
- Copy buttons work (they silently did nothing before).
- Tidier layout: logo in the sidebar, aligned slider values, more spacing.

## 0.4.8 (first public beta)

**Sound**
- No more fast-forward blip when an app opens the mic. Audio that piled up
  while the noise model loaded was played back at double speed, about 0.2 s
  at the start of every call or Mic Test. That audio is now dropped, and the
  stream starts cleanly once the model is ready.
- Noise removal itself is unchanged from 0.4.7. Offline renders match it
  byte for byte.

**Reliability**
- If Clean Mic's DSP raises a Rust panic, the APO restores the current
  buffer and switches the stream to passthrough. The settings watcher
  attempts to log the fault to the Application event log.
- If Setup cannot attach Clean Mic to the chosen microphone, Hush still
  installs, appears in *Installed apps*, and explains how to turn Clean Mic on
  from the app. Before, a failure here left files behind with no uninstall
  entry.
- Mic Test recordings are saved to your real Documents folder, including
  when it is redirected to OneDrive.
- Setup switches Hush to the selected microphone on upgrade. Endpoint
  changes roll back if attachment or record writing fails.

**App**
- *Mic position* options are now *Near my mouth* and *On the desk*.
- *Reset to defaults* asks for a second click before discarding your
  settings.
- Switches show a focus ring for keyboard users, and screen readers
  receive the switch name and on/off state.
- The welcome card asks where you normally speak into the microphone.
- The tone labels no longer overlap: *Bass* is "body and fullness", and the
  *Warmth* slider is now *Saturation*.
- About has a *Licenses* button.

**Project**
- MIT license, third-party notices (also installed next to the app), issue
  templates, and a rewritten README.
- Offline tools: a room-reverb experiment, controlled late-reverb probes, and
  an aligned flutter metric. See `docs/room-reverb-experiment.md`.
