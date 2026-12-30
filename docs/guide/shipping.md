# Package and ship a game

For a [generated game](game-loop.md), ship the release binary with its assets, data and licences.
The first launch writes packed models under `target/paks/` beside the executable.

## Make a release folder

From the generated project, using `night_shift` as the binary name and a fresh destination:

~~~sh
cargo build --release
mkdir ../night_shift_release
cp target/release/night_shift ../night_shift_release/
cp -R assets data licenses ../night_shift_release/
cd ../night_shift_release
./night_shift --headless --frames 2 --screenshot first.png
~~~

Check the picture and the new package cache. The program prefers the folder beside the
executable when it contains `data/`. Otherwise it tries the original project.
Test offline on a machine without the source tree. Launch twice, play every ending,
check credits, change settings, restart and load a checkpoint.

The repository's test world uses a different layout. Its binary is `test-dunyasi`, with
`game/assets/` and `game/data/` beside it. It prefers the build checkout when available.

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
| Old content in the release | old packages in `target/paks` | delete them before copying |
