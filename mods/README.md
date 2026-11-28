# mods

Files the game picks up at start from your own copy of it. Everything here but this README stays
out of git: it is derived from the game's data, which never leaves your PC.

## Keyboard and mouse prompt icons

`input_icons_kbm.gfx`: the title's controller-icon movie with keycaps instead, built from **your
own** `data.rpf` (standard-library Python; bring your own Barlow Condensed SemiBold font):

```powershell
python -I tools\gfx_input_icons.py <your dump>\data.rpf mods\input_icons_kbm.gfx --font <BarlowCondensed-SemiBold.ttf>
```

`Start-Neptune.cmd` and the launcher use it when it is here.
