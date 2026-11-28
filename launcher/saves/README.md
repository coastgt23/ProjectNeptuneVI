# Starter saves

Each `.zip` here is a game save a player made and shared, in the layout the launcher's own Share
writes or its Import accepts (any zip with a game save folder in it: the folder that holds a
16-hex-digit user folder such as `0009000000000001`). The launcher build copies them into a
`saves` folder beside its exe. On start, the save manager takes each one it has not taken before
(by file name and size, remembered in `shipped-saves.txt` in its profile folder, so a save the
player deleted does not come back) into the kept saves, named after the zip, with the note
"Shipped with Project Neptune VI". Nothing is loaded: the player presses Load.

To add one: drop the zip here, named as it should show in the Saves list.

- `Mandy Save.zip`: a player's save shared with the team (2026-11-25). Its own `Readme.txt` gives
  only the folder layout and where the save goes (`%LOCALAPPDATA%\victory`); it names no author
  and no place in the game.
- `Jasons House.zip`: a player's save shared with the team; the name is the one the team gave it
  (its own top folder is called "Manual Save"). Its `Readme.txt` likewise gives only the folder
  layout and names no author.

Both are in the repository as exceptions to the asset policy by the branch owner's
decision (2026-11-27): see `docs/asset-policy.md`, "Starter saves on this branch".
