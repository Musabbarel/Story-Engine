# From download to first frame

Use a complete checkout of [Story Engine](https://github.com/Musabbarel/Story-Engine).
Keep the workspace folders together. Record the revision. Start where `Cargo.toml` lists
`engine`, `pack`, `game`, `bench` and `cli`. Use a distinct on-disk target directory per checkout.

## Linux

Install stable Rust with Cargo via rustup, a native linker, `glslc` and a Vulkan 1.3 driver.
On Arch the shader compiler comes from `shaderc`. On Ubuntu install `glslc`,
`libvulkan1`, `libasound2-dev` and `libudev-dev`, plus the driver for your GPU.
Open a fresh shell. Make sure the Rust tools and shader compiler are on PATH.

~~~sh
cargo --version
glslc --version
cargo build --release -j3 -p story-engine-cli -p story-engine-game
export PATH="$PWD/target/release:$PATH"
story-engine help
story-engine run --headless --frames 2 --screenshot target/first.png
~~~

Expect a state report and a nonempty image. Open the image. This is a built-in scene.
Now run the included game. Allow its first load to pack the models and bake the level.

~~~sh
test-dunyasi --headless --frames 2 --screenshot target/world.png
~~~

A window needs a graphical session. Headless rendering still needs Vulkan.
For a missing compiler, fix PATH before rebuilding. For a device failure, check the driver
and [render errors](../ai/render.md#errors). For content failures use [errors](errors.md).

## Windows

Windows builds remain unproven. Try stable Rust for MSVC, Visual Studio C++ build tools
with Windows SDK, Vulkan SDK with `glslc.exe` on PATH and a Vulkan 1.3 graphics driver.
Restart PowerShell. Use the same Cargo build line. Under `target\release` expect
`story-engine.exe` and `test-dunyasi.exe`. Invoke each by its full path with the same
arguments, using `target\first.png` and `target\world.png`. Record compiler, driver,
exit status and images before reporting support.
