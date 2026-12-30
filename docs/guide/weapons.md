# Tune a game weapon

In [pistol.ron](../../game/data/items/pistol.ron) change `magazine: 12` to `magazine: 6`.
Keep the reload clip and reserve. Check the whole assets and data tree with [these commands](files.md).
Fire six times from a fresh magazine. Test empty use, reload, switch during reload and restore.
Check the shot, recoil, ammo change and sound occur once per accepted action.

For a blade, inspect [sword.ron](../../game/data/items/sword.ron). Its base and tip define
the active segment in local space. Match these to the model, then check swing markers.
Pass a fast rotating blade across a thin target and past its edge.
Route hits through the game's damage handling. Keep cosmetic responses separate from health.
See [weapon states](../ai/items.md#state-machine), [melee](../ai/items.md#melee)
and [damage](../ai/items.md#damage-and-health).
