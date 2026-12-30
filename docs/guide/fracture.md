# Break a window

Copy the orchard pane or give a thin mesh these glTF node extras.

~~~json
{"breakable":true,"break_material":"glass","break_anchor":true,"break_threshold":0.5,"break_event":"glass_broken"}
~~~

Export custom properties and remove any permanent box covering the hole.
The packer cuts pieces offline. Inspect [package records](../ai/fracture.md#package-records).

~~~sh
story-engine check sample/starter/level.glb
~~~

Create the breakable state at load. On break hide the intact instance and remove its collision.
Draw live pieces, handle the event and retire debris. Test below and above the threshold,
then save and reload. Check the opening stays clear. If a second impact breaks it again,
check restored state and duplicate instances. See [runtime](../ai/fracture.md#at-run-time).
