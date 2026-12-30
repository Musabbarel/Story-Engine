# Stage a local release

Start with a passing [release build](install.md). Assemble a new folder outside the checkout.
For the supplied test world, preserve this layout on a machine without the source tree.

~~~text
release/
  test-dunyasi
  game/assets/       all seven GLBs and asset dependencies
  game/data/         complete RON tree
  target/test-dunyasi/   writable generated package cache
~~~

Use the platform executable suffix where appropriate. Include instructions, controls,
system requirements, credits and [required notices](license.md). Check each dependency version
and any additional fonts, sound or art. Include your game's external files too.
The sample reads source assets and data at startup. A folder of packages alone is insufficient.

**Test away from the build tree.** The sample prefers its compile-time game directory while
that directory exists. A local run can conceal missing files. On a clean machine unpack
to a writable directory and start offline. First load must build the cache. Repeat with
the cache present. If installing read-only, adapt the game to use a writable cache first.

Walk every ending, read the credits, change settings, restart and load a checkpoint.
Check a new user profile and a previous save. Record platform and untested paths.
Keep a manifest of files and revision. Obtain authorization before publishing externally.
For cache details see [asset packaging](../ai/assets.md#story-engine-pack).
