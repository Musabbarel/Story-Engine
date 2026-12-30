# Package and ship a game

A shipped game is the release binary, its `game/assets` and `game/data` folders and a writable folder for the
packed models. There is no packaging command. Linux is the only platform that has been run; Windows is not
proven.

## Where it lives

| What | File |
|---|---|
| Release settings | `[profile.dist]` in `Cargo.toml` (slow to build, full optimisation) |
| Notices | [licence](license.md), `LICENSE`, `licenses/`, `engine/src/ui/LICENSE` (font) |
| Game data | `game/assets/`, `game/data/` |

## Make a release folder

1. Build.

~~~sh
cargo build --profile dist -p story-engine-game
~~~

The binary is `target/dist/test-dunyasi` (`.exe` on Windows).

2. Create the folder outside the checkout and copy.

~~~text
release/
  test-dunyasi
  game/assets/       all seven .glb files and their pictures
  game/data/         the whole tree
  target/test-dunyasi/   empty, writable: packed models are made here
  CREDITS.txt        controls, requirements, notices
~~~

The program looks for `game/` next to itself only when the build folder does not exist on the machine.

3. **Test on a machine without the source tree**, or rename the checkout for the test. Otherwise the game
   silently reads files from the checkout and hides a missing file.
4. Unpack to a writable directory and start offline. The first start packs and bakes. Start a second time.
5. Play every ending, read the credits, change settings, restart, load a checkpoint, try a new user profile.

## Check before you give it to anyone

| Check | How |
|---|---|
| "Made with Story Engine" at the end and in the credits | see [licence](license.md) |
| Font licence text included | copy `engine/src/ui/LICENSE` |
| Your own art, sound and font licences | written in `CREDITS.txt` |
| Third-party Rust libraries | their licences apply; Symphonia is MPL-2.0 |
| Engine changes | if you changed the engine, publish those changes in a public GitHub fork ([licence](license.md)) |
| System requirements | Vulkan 1.3 driver |

Do not publish anything outside your machine without the owner's permission.

## What goes wrong

| Symptom | Cause | Fix |
|---|---|---|
| Works on your machine only | it read the checkout | test without the source tree |
| Fails to start in a read-only folder | the package cache cannot be written | install to a writable folder |
| No picture | missing Vulkan 1.3 driver | update the driver ([install](install.md)) |
| Old content in the release | old packages in `target/test-dunyasi` | delete them before copying |
