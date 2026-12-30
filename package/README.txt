EngineHook RR V1.0
==================
Unofficial NVIDIA build of EngineHook 3.2. Not made or endorsed by EngineHook's authors, Rockstar Games or NVIDIA.
There are no game files in here.

YOU NEED
- your own copy of the game, Xbox Series version 1.0.2.1 (the folder with game_scarlett_master.exe)
- an NVIDIA RTX card (RTX 30 or newer) with Resizable BAR on, Windows 11 and a recent driver
- 32 GB of RAM and about 190 GB free on an SSD for the converted game data

NEW INSTALL
1. Unpack the whole ZIP into a new, empty folder. Not into the game's folder.
2. Double-click GET-FILES.cmd. It downloads the rest from Microsoft, AMD and NVIDIA (about 350 MB) and checks it.
   It asks one question. RTX 50: press N.
3. Start enginehook.exe, choose the game's folder and press Play.
   Windows asks once for administrator rights: more room for shaders in NVIDIA's driver. You can say no.
4. The first start prepares the game. That takes 45 minutes or more. Later starts are quick.

YOU HAVE ENGINEHOOK 3.2 FOR NVIDIA ALREADY
1. Close the game and the launcher. Rename your enginehook.exe to enginehook-old.exe.
2. Put the files of this ZIP into your folder. Do you have a folder "mods" with ViceHook? Then leave out the ZIP's.
3. Double-click GET-FILES.cmd. What is there already is not downloaded again.

IN THE GAME
- F10 > Display: Upscaler NVIDIA DLSS, Ray Reconstruction, Max Ray Tracing (next start), Frame generation
- F10 > Game: R2 speed limiter (DualSense)
- F4: the Kerosene menu

MODS
- .asi files                                   mods\
- Lua mods (a folder) and .luau scripts        mods\scripts\
- textures (.dgtex)                            mods\textures\
- without mods: PLAY-WITHOUT-MODS.cmd
- A plugin is a program: use only those of people you trust. Offline story mode only.

GOOD TO KNOW
- Tested on one PC: RTX 5070 Ti, Windows 11, 4K. Other cards may behave differently.
- UNDO-SHADER-HEAP.cmd takes the change in NVIDIA's driver back.
- Logs are in data\logs and mods\ViceHook.log. Look through them before you post them.

Licence: GNU GPL version 3 or later (LICENSE, NOTICE). Source: https://github.com/nevardasilva/EngineHook-RR
What GET-FILES.cmd downloads belongs to its makers and has licences of its own. ViceHook and Kerosene: MIT.
