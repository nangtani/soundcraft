# Audio host tests

Tests for programs that load CLAP and VST3 audio effects ("hosts"). The test is itself a plug-in whose output is known
exactly, so a pass or fail is arithmetic, not listening. It is built as both formats from one source.

This is not part of FilmCraft or SoundCraft.

## Results

29 December 2026, Windows, command-line export. SoundCraft at commit `56fa2da`; FilmCraft with
[pull request 7198](https://github.com/storytold/filmcraft/pull/7198) at commit `97f27c091`. CLAP and VST3 gave the same
result for every rule.

| Rule | What it checks | SoundCraft | FilmCraft |
|---|---|---|---|
| `plain` | audio arrives and leaves unchanged, left and right in place | pass | pass |
| `exact` | nothing quietly changes the level | pass | pass |
| `delay-64` to `delay-456000` | a reported delay is corrected to the sample (up to 9.5 s at 48 kHz) | pass | pass |
| `past-limit` | a delay too long to correct (30 s) is bypassed with a warning | **fail** | pass |
| `end` | the last of a delayed clip is not lost | pass | pass |
| `rate-44100`, `rate-96000` | delay is right at other sample rates | pass | pass |
| `setting` | a setting arrives exactly, from the first sample | pass | pass |
| `change`, `change-delayed` | a setting changed during the clip changes there, with and without a delay | pass, 256 samples late | pass |
| `reopen` | a setting survives save and reopen | pass | pass |
| `missing` | without the plug-in audio passes through, and the setting is kept | pass | pass |
| `calls` | sample rate, block size and call order are what the plug-in was told | pass | pass |

`past-limit`: SoundCraft exports silence for the 4 second test clip, and its command line gives no warning. It corrects at
most 1,048,576 samples (21.8 s at 48 kHz) and plays
anything later than that limit late, and the 4 second clip is shorter than what is left over
([storytold/soundcraft#4352](https://github.com/storytold/soundcraft/issues/4352)).

FilmCraft feeds a plug-in silence before a clip's first sound (64 samples to about half a second, depending on the delay).
That is allowed, and the output stays in time, but a plug-in that analyses audio in fixed frames, as
a loudness normalizer does, will not give the same samples as in a host that does not. This is why the probe's output does
not depend on how the audio is cut into blocks or frames.

## Running

You need Python 3.10 or later, Rust, and the command-line program of each host.

    python build.py
    python run.py --soundcraft C:\path\to\soundcraft-cli.exe --filmcraft C:\path\to\filmcraft-cli.exe

`--rule NAME`, `--format clap|vst3`, `--no-faults` and `--jobs N` narrow or speed up a run. A full run takes about two
minutes. Nothing is installed: each job gets its own settings folder and reads only the probe's folder (FilmCraft is told
which folder to scan; SoundCraft is told not to look in the system's). Audio, host scripts and the probe's log stay in the
work folder printed at the end.

## How to trust a pass

Each rule is run a second time with the probe broken on purpose, and has to fail then:

| Fault | What the broken probe does | Caught by |
|---|---|---|
| `swap` | swaps left and right | `plain` |
| `lossy` | loses 0.1 % of the level | `exact` |
| `late` | is one sample later than it says | the delay and sample rate rules |
| `unreported` | delays without saying so | `past-limit` |
| `cut-tail` | drops what is still inside it when the clip ends | `end` |
| `deaf` | ignores its setting | the setting, reopen and missing rules |
| `wrong-rate` | records a different sample rate from the one it was told | `calls` |

`run.py` prints `caught` or `NOT CAUGHT` beside each pass. On the results above every passing rule's fault was caught.
The faults show that each rule can fail; they don't show that it catches every way a host can go wrong.

## The probe

`out[n] = gain[n - delay] * in[n - delay]`, each channel on its own. A setting goes with the sound it arrived with. Six
effects with fixed delays (0, 64, 4096, 48000, 456000 and 1440000 samples) and one setting, Gain, from 0 to 1. A new host
needs one file in `hosts/` with a `render` function.

## Not covered

- Live playback, the apps' windows and a plug-in's own editor.
- Linux and macOS. `build.py` lays out a Linux bundle, but nothing has been run there.
- Mono and surround, instruments, delay that changes while running, smooth (ramped) automation.
- A plug-in that crashes or hangs.
