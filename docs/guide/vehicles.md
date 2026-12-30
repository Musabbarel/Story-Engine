# Fit a driver and camera

Open [car data](../../game/data/vehicles/car.ron) beside `game/assets/car.glb`.
Preview the mesh before changing the seat.

~~~sh
story-engine preview game/assets/car.glb --out target/car.png
~~~

Align `seat.offset` to the driver and `seat.eye` to the windshield.
For a wider chase view change `chase_distance` from 5.5 to 6.5.
Check the camera against a wall and try exiting with the left side blocked.
Match wheel mounts, wheel radius and part names after changing the model.
Keep degree fields ending in `_deg` distinct from angles in code.

For a boat pair [boat](../../game/data/vehicles/boat.ron) with [water](../../game/data/vehicles/water.ron).
Compare floating height with the drawn waves. For [road](../../game/data/vehicles/road.ron)
cross several tile seams, save and restore. Check other objects after origin shifts.
Follow [car](../ai/vehicles.md#car), [water](../ai/vehicles.md#water-and-boat)
and [road](../ai/vehicles.md#endless-road) from `game/src/drive.rs`.
