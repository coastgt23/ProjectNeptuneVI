# Keyboard and mouse prompt icons

- `gfx_input_icons.py`: builds a keyboard/mouse replacement for the title's
  controller-icon movie from **your own** `data.rpf`. Standard library only:

  ```powershell
  python -I tools/gfx_input_icons.py <your data.rpf> C:\mods\input_icons_kbm.gfx --font <BarlowCondensed-SemiBold.ttf>
  ```

  Then name it to the runtime, and the game draws the keycaps itself:

  ```powershell
  $env:VICTORY_REPLACE_STREAMS = 'data.rpf@293433344=C:\mods\input_icons_kbm.gfx'
  ```

  The output is a file derived from your copy (it keeps the movie's own
  bytecode): it never goes into this repository, and neither does the font
  (Barlow Condensed, SIL Open Font License; bring your own copy).
