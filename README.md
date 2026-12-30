# EngineHook RR

An **unofficial** NVIDIA build of [EngineHook 3.2](README-ENGINEHOOK.md) with DLSS Ray
Reconstruction, Max Ray Tracing and the PS5's R2 speed limiter for the DualSense.

It is not made or endorsed by EngineHook's authors, by Rockstar Games or by NVIDIA. Please report
problems of this build here and not to them.

You need your own original copy of the game. **There are no game files here**, and none of NVIDIA's
or Intel's files.

## What it adds to EngineHook

| | |
|---|---|
| **DLSS Ray Reconstruction** | Takes the noise out of ray-traced light and reflections. Models D, E and F, switched while you play |
| **Max Ray Tracing** ("Beer RR") | Hands every reflected ray to Ray Reconstruction unsmoothed. Off by default, needs DLSS and Ray Reconstruction, costs frames |
| **R2 speed limiter** (DualSense) | R2 gets a notch in a car. Held there, the car keeps to the road's speed; pulled through, it is full gas. On the PS5 the game has this itself, the Xbox version does not |
| **A plain mods folder** | What lies in `mods` beside the exe runs, through ViceHook |
| **truekeys works again** | The keyboard and mouse mod truekeys comes into the game as `amd_fidelityfx_loader_xbox.dll`. 3.2 no longer loaded that file; here it does. truekeys itself is not included |
| **More room for shaders in the driver** | The launcher offers once to raise NVIDIA's shader heap for `enginehook.exe` from 512 to 2048 MiB (1024 on 8 GB cards). Other projects report crashes when it is full |
| **Less load after the start** | NVIDIA's driver is asked not to compile pipelines anew beside the game |

DLSS, frame generation, Reflex and the support for the mod loader VISE were already in the version this
one is built on ([NOTICE](NOTICE)).

## Install

**You do not build anything.** Get `EngineHook-RR-V1.0.zip` from the
[releases](https://github.com/nevardasilva/EngineHook-RR/releases), not the green *Code* button.

1. Unpack the whole ZIP into a new, empty folder, not into the game's folder.
2. Double-click `GET-FILES.cmd`. It downloads what may not lie here from Microsoft, AMD and NVIDIA (Direct3D 12 runtime,
   DirectStorage, FidelityFX, Streamline with DLSS and Ray Reconstruction, about 350 MB) and checks every file. On an RTX 50
   answer its question with **N**.
3. Start `enginehook.exe`, choose the folder of your game and press **Play**.

The first start prepares the game: 45 minutes or more, and about 190 GB of disk space. You need Windows 11, an NVIDIA RTX
card with Resizable BAR on and 32 GB of RAM. If you have EngineHook 3.2 for NVIDIA already, put the files over it; keep your
own `mods` folder.

## Mods

Put a mod into the folder `mods` beside `enginehook.exe` and start the game. No loader DLL beside the exe is
needed: EngineHook loads `mods\ViceHook.dll` itself.

| What you have | Where it goes |
|---|---|
| `.asi` plugin, for ViceHook, VISE or ScriptHook VI | `mods\` |
| Lua mod (a folder with `main.lua`) or VISE script (`.luau`) | `mods\scripts\` |
| Texture (`.dgtex`) | `mods\textures\` |

The released package has [ViceHook](https://github.com/0x000NULL/vicehook) (0x000NULL, MIT) and the menu
[Kerosene](https://github.com/ACDevkit/Kerosene) (ACDevkit, MIT) in that folder. **F4** opens the menu. Mods that
change car models or maps in the game's archives need more than this; see ViceHook's guide.

- Start without mods: `enginehook.exe --no-mods`, or `PLAY-WITHOUT-MODS.cmd`. ViceHook alone stays out
  with `ENGINEHOOK_VICEHOOK=0`.
- Not every VISE plugin or script runs on ViceHook. EngineHook can still run VISE itself from a folder `vise`, but do
  not use both at once.
- A plugin is a program. Use only those of people you trust. Mods are for the offline story mode.

## State

Tested by one person on one PC: RTX 5070 Ti, Core Ultra 7 265F, Windows 11, 4K. Other cards may
behave differently. The game's build has to be 1.0.2.1 (Xbox Series).

Known:

- Some glossy floors and walls show frayed bright patches in daylight. On the test PC they were there
  with plain DLSS, with the game's own upscaler and in other projects too.
- The trigger effects of minigames such as the gym come from the game itself and are only passed on.
- The fine haptics of the PS5 version (engine, road) are missing: the grips have normal rumble.

## Settings

All in the F10 menu:

- **Display:** Ray Reconstruction, Max Ray Tracing (from the next start)
- **Game:** R2 speed limiter (DualSense)

To undo the shader heap, run `UNDO-SHADER-HEAP.cmd`. If you said no and
want to be asked again, delete `shader-heap-declined.txt` in the data folder.

DLSS and Ray Reconstruction need NVIDIA's own files in the folder `streamline`. `GET-FILES.cmd` puts them there.

## Building (only for developers)

On Windows, as [docs/building.md](docs/building.md) says:

```powershell
cargo build --release --features nvidia
```

The released program was cross-built on Linux for `x86_64-pc-windows-gnu`. That needs
[tools/gnu-build.patch](tools/gnu-build.patch) (`patch -p0`), the libraries in `vendor/`, and
`python3 tools/gnu-finish.py` on the finished exe.

## Credits and licence

This is a change of other people's work, and most of it is theirs: EngineHook and the authors of its
NVIDIA build, [Tequila](https://github.com/recompdev/tequila) and larp-more-better (Ray
Reconstruction, Max Ray Tracing), [Darner](https://github.com/darner-desktop/darner) (speed limiter,
shader heap),
[StuartVoid](https://github.com/StuartVoid/dualsense-ps5-compatibility) and Chris346logo (the PS5's
driving code). [NOTICE](NOTICE) says what came from whom, file by file. The changes of this
repository were written with Claude.

GPL-3.0-or-later, except for the parts that [NOTICE](NOTICE) and
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) name: [LICENSE](LICENSE).
