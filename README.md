<p align="center">
  <img src="docs/images/logo.png" width="112" alt="Hush logo">
</p>

<h1 align="center">Hush</h1>

<p align="center">
  <b>Clean up your real microphone in Windows. No virtual mic or cloud processing.</b>
</p>

<p align="center">
  <a href="../../releases/latest"><b>Download for Windows</b></a> ·
  <a href="#what-it-does">Features</a> ·
  <a href="#tested-properly">Testing</a> ·
  <a href="docs/technical.md">Technical details</a>
</p>

<p align="center">
  <img alt="Windows 10/11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0e7490">
  <img alt="Runs locally" src="https://img.shields.io/badge/runs-100%25%20locally-14b8c4">
  <img alt="No driver" src="https://img.shields.io/badge/driver-none-14b8c4">
  <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-0e7490">
</p>

<p align="center">
  <img src="docs/images/noise-gate.png" width="760" alt="Hush's Noise & Gate page: your raw mic level, what others hear, and the noise controls">
</p>

---

Your microphone hears everything: the fan, the keyboard, the mouse, the room.
**Hush reduces background noise in the Windows audio engine** on the
microphone you already use. Apps such as Discord, games, OBS, and Teams get
the processed signal when they use that mic with audio enhancements enabled.
Apps that request raw capture can bypass the effect.

There's nothing to switch to and nothing to route. You don't create an
account and nothing goes to a server. Hush sits in your tray and keeps
your mic clean.

## Why Hush

**It works on your physical microphone.**
Keep selecting your usual microphone in each app. Hush attaches its effect
to the selected Windows capture endpoint.

**Everything runs on your PC.**
Noise removal uses DeepFilterNet 3, an open-source neural model, on your
CPU. No GPU is needed. Your voice never leaves your PC, and Hush makes no
network calls unless you click **Check for updates**.

**It's light.**
Audio processing uses about 3% to 5% of one CPU core in the developer's measurements. There's no driver, so it works with Secure
Boot on. Close the window and Hush keeps working from the tray in about 3 MB
of memory.

**It keeps itself working.**
If you unplug and replug your mic and Windows drops noise removal, Hush notices
and attempts to put it back if automatic repair is enabled. Notifications can report the result.

## What it does

| | |
| --- | --- |
| **Background noise reduced** | A neural model built for speech reduces steady noise such as fans and room hum. |
| **Quieter pauses** | A voice gate fades your mic down when you stop talking. It looks for sustained speech to open and uses look-ahead to preserve the onset. |
| **Click ducking** | Detectable sharp transients can trigger brief high-frequency ducking. Quieter keyboard clicks under speech can remain audible. |
| **An even, steady voice** | Auto level and a vocal compressor keep you at a comfortable volume whether you lean in or sit back. |
| **Voice that sounds like you, only better** | Natural, Warm and Broadcast presets, plus Bass, Clarity and Air, a de-esser and a pop filter. |
| **Desk-mic mode** | Tell Hush the mic sits on your desk, and it boosts more and protects softer word endings. |
| **Mic Test** | Monitor the selected Windows capture endpoint, hold to compare with reduced processing, and record a 10-second take. |
| **Hotkeys** | Optional. One key mutes your mic in every app, another turns noise removal on and off for a quick before and after. The tray shows the state. |
| **Level warnings** | Hush tells you when your mic is clipping or too quiet to clean well. |
| **Microphone health watch** | Notices a disconnected mic, or noise removal going missing after a replug, and repairs it without an administrator prompt. |
| **Your settings, portable** | Save and restore a snapshot of your tuning, or export and import it as a file. |

<table>
  <tr>
    <td><img src="docs/images/microphone.png" alt="Microphone page"></td>
    <td><img src="docs/images/voice.png" alt="Voice page"></td>
    <td><img src="docs/images/settings.png" alt="Settings page"></td>
  </tr>
  <tr>
    <td align="center">Pick your mic</td>
    <td align="center">Shape your voice</td>
    <td align="center">Set it and forget it</td>
  </tr>
</table>

## Get started

1. **Download** `Hush-Setup-<version>.exe` from [Releases](../../releases/latest).
2. **Run it** and accept the administrator prompt. Choose your microphone and
   whether it's near your mouth or on the desk.
3. **Done.** Windows audio restarts for a moment, then Hush opens. Use your
   microphone in any app as usual.

Then, in Discord and games, select your **physical microphone** (for example
`Microphone (fifine SC3)`), not another product's virtual mic. Turn off
Discord's own noise suppression so your voice isn't cleaned twice.

> [!NOTE]
> The installer isn't code-signed yet, so Windows SmartScreen may warn about
> an unrecognised app. Choose **More info → Run anyway** only if you
> downloaded it from this repository's Releases page.

**Check it's working:** start a call or press **Start test** on the Mic
Test page. The microphone status at the top shows **Active** or **Talking**, and the
Noise & Gate page shows *Your mic (raw)* next to *What others hear*.

**Upgrading** is just running a newer installer. Your settings are kept.
**Uninstalling** is in Windows **Settings → Apps → Installed apps → Hush**.
That removes the plugin, the app, shared tuning, and the current user's preferences.

## Tested properly

Hush wasn't thrown together. Every release went through the same process:

- **Judged by ear, backed by measurements.** Every change to the sound was
  compared level-matched against the version before it, and measured
  offline for speech dips, leftover noise and flutter. A change ships only if
  it sounds better. Several ideas that looked good on paper didn't make the
  cut, and their write-ups are in the repo.
- **Many approaches tried.** Several models and processing approaches were
  evaluated, including neural noise removal, speech detection, voice
  protection, click guards and dereverb. Only the combination that sounded
  best made it into Hush.
- **No accidental changes.** Unchanged settings must reproduce the previous
  release's sound byte for byte, so a code change can't quietly change how
  you sound.
- **Automated Windows tests** cover the COM lifecycle, setup and repair
  decisions, and PCM regression fixtures. Injected Rust panics exercise the
  APO's buffer restoration and passthrough recovery.
- **Used daily on real PCs** in Discord calls and games.

Read the full write-up in **[How Hush was tested](docs/testing.md)**. Running
it on a different mic or PC? [Tell us how it went](../../issues/new/choose).

## Good to know

- **Requirements:** Windows 10 or 11 (64-bit), administrator rights to
  install, and **Audio enhancements** turned on for your mic (**Settings →
  System → Sound → your mic**). Windows skips effect plugins when they're
  off.
- **Not a copy of NVIDIA Broadcast or SteelSeries Sonar,** and it doesn't
  claim to sound like them. It doesn't remove room echo or other people's
  voices yet.
- **Privacy:** Mic Test captures audio when you start a test, and writes a
  local recording when you save a take. **Check for updates** is the
  only network call, and it runs only when you click it.

<details>
<summary><b>Troubleshooting</b></summary>

| Symptom | Try |
| --- | --- |
| Badge stays *Ready (mic idle)* during a call | The app is using a different microphone, or **Audio enhancements** are off for this one. |
| Hush says *Not processing* after you replug a USB mic | Hush repairs this by itself within a few seconds. If it doesn't, click **Fix now** on the Microphone page. |
| Hush says *Audio enhancements are off* | Windows skips every audio effect on that mic. Click **Sound settings**, open the microphone's properties and turn **Audio enhancements** on. |
| Hush says an app is recording without noise removal | That app is asking Windows for raw audio. Turn off its "exclusive" or "raw" mic mode. |
| Voice sounds processed twice or robotic | Turn off Discord's noise suppression, and Sonar ClearCast or NVIDIA Broadcast on the same mic. |
| Soft words get cut | Raise gate **Sensitivity**, or set **Mic position** to **On the desk**. |
| Noise still opens the gate | Lower **Sensitivity**. |
| Hush warns that your mic is clipping or too quiet | Change the mic's input level in Windows Sound settings. |
| Setup says another effect is already attached | Another product owns that mic's effect slot. Hush won't replace it, so remove the other product's mic effect first. |

</details>

## Found a problem?

[Open an issue](../../issues/new/choose) with your Windows version,
microphone model, the app you were using, and the output of **Copy
diagnostics** (Settings → Support).

> [!WARNING]
> Don't attach recordings of your voice to a public issue unless you're
> happy for anyone to hear them.

## Under the hood

Hush is written in Rust. It installs an audio processing object (APO) on
your microphone, which the Windows audio engine runs on capture streams that
use the endpoint effect:

```text
mic → rumble filter → DeepFilterNet 3 + voice gate → click ducking → pop guard
    → voice EQ → auto level + compressor → saturation → de-esser → limiter
```

- [Technical details](docs/technical.md): requirements, cost, files,
  microphone repair, debugging and building from source.
- [Architecture](docs/architecture.md): the full signal chain and design
  decisions.
- [How Hush was tested](docs/testing.md): methods, evaluations and known
  gaps.
- [Changelog](CHANGELOG.md)

## License

MIT, see [LICENSE](LICENSE). Hush bundles DeepFilterNet 3 (MIT/Apache-2.0)
and RNNoise model weights (BSD-3-Clause), among other components. See
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt). Hush was called
SteelMixer before 0.4.0, and its installer migrates that older install.
