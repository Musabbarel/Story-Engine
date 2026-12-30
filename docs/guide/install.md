# From download to first frame

You need Rust, the shader compiler `glslc` and a graphics driver with Vulkan 1.3. The engine is built from
source; there is no installer. Development and testing happen on Linux. **Windows is not tested**: the
Windows steps below are what is expected to work.

## What you need

| Need | Arch / CachyOS | Ubuntu (package names not tested) |
|---|---|---|
| Rust, stable | `rustup` | from [rustup.rs](https://rustup.rs) |
| Shader compiler | `shaderc` | `glslc` |
| Vulkan 1.3 driver and loader | `vulkan-icd-loader` plus `vulkan-intel`, `vulkan-radeon` or `nvidia-utils` | `libvulkan1`, `mesa-vulkan-drivers` |
| Sound and gamepad headers | `alsa-lib`, `systemd-libs` | `libasound2-dev`, `libudev-dev`, `pkg-config` |
| C linker | `base-devel` | `build-essential` |

A window needs a graphical session. Headless drawing needs only the driver.

## Linux

1. Get the source.

~~~sh
git clone https://github.com/Musabbarel/Story-Engine
cd Story-Engine
~~~

2. Check the tools. Each command prints a version.

~~~sh
cargo --version
glslc --version
~~~

If `cargo` is missing after installing rustup: `export PATH="$HOME/.cargo/bin:$PATH"`.

3. Build. A first build took under 6 minutes with 3 jobs on a 4-core laptop that was also doing other work.

~~~sh
cargo build --release -p story-engine-cli -p story-engine-game
export PATH="$PWD/target/release:$PATH"
story-engine help
~~~

For your own project follow [create a game](game-loop.md#create-a-game).

4. Draw a built-in scene without a window.

~~~sh
story-engine run --headless --frames 2 --screenshot target/first.png
~~~

It prints a JSON report and writes the picture. Open the picture.

5. Draw the test game. The first start packs the models and bakes the light.

~~~sh
test-dunyasi --headless --frames 2 --screenshot target/world.png
~~~

`bake ...` lines on the error stream are progress, not errors.

6. Play it in a window: `test-dunyasi`. Keys are on the screen; Escape pauses.

## Windows (not tested)

1. Install Rust for MSVC, the Visual Studio C++ build tools with the Windows SDK, the
   [Vulkan SDK](https://vulkan.lunarg.com) (it contains `glslc.exe`) and a current graphics driver.
2. Open a new PowerShell and run `cargo build --release -p story-engine-cli -p story-engine-game`.
3. Run `target\release\story-engine.exe help`, then the headless commands above with `target\first.png`.
4. If something fails, keep the compiler, driver and error text.

## Update

`git pull`, then build again. Names can still change, so run `story-engine check` on your data afterwards.

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| build stops asking for `glslc` | not on PATH | install it, open a new shell |
| build fails on `alsa` or `libudev` | development headers missing | install them (table above) |
| E0100 | no Vulkan loader | install the loader and a driver |
| E0101 | no GPU with Vulkan 1.3 | update the driver; `vulkaninfo --summary` shows what it reports |
| Window does not open | no graphical session | use `--headless` |
| Very slow frames | a debug build | build with `--release` |
