# Change a player preference

Find `settings.ron` under the game ID in the [user data directory](../ai/saves.md#files).
On Linux use `XDG_DATA_HOME` or `~/.local/share`. On Windows use `%APPDATA%`.
Close the game before a manual edit. In a test profile try this map.

~~~ron
{"invert_y": true, "mouse_sensitivity": 0.8}
~~~

Restart and move the mouse up. Change the setting in the menu, close and reopen.
Check both the file and actual camera movement. Inspect warnings from `load_settings`.
The store can keep fields the FPS runner does not apply. Check [the supported subset](../ai/saves.md#settings)
before promising language, binding or subtitle controls. Use [input](input.md) for default keys.
