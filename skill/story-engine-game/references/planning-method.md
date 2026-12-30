# Splitting a story and laying out regions

## Split the story

1. Underline the verbs and the changes in the story. Each change the player should cause is a beat.
2. For each beat write: what the player does (walk to, look at, take, give, talk, wait, drive), what they see
   or hear, and which flag or item changes. A beat without a player action is a line of speech or a scene.
3. Give the player one goal at a time. Say it in the world (a line of speech, an object in view), not in a menu.
4. For 10 minutes of play use 6 to 15 beats. For 3 minutes use 3 to 5.
5. Check the order backwards: start at the ending, ask what the player must have or know, and find the beat
   that gives it.
6. Verbs the engine has ready: walk, run, jump, crouch, look and press, hold a button, read a text, choose a
   line, take and use items, shoot, swing, throw, drive a car or boat, break things. Anything else needs code.

## Lay out a region

A region is one area the player sees at once: a room, a yard, a corridor. Build it from boxes first.

| Part | Metres |
|---|---|
| Player body | 0.7 wide, 1.8 high, eye 1.65 |
| Doorway | 1.2 to 1.6 wide, 2.2 high |
| Corridor | 1.6 to 2.4 wide, 3 high; bend it before 15 m so it is not one long view |
| Small room | 4 × 4 to 6 × 8, 3 high |
| Yard or street | 10 to 30 |
| Stairs | rise 0.18 to 0.25, tread 0.3, at most 0.3 rise per step |
| Ramp | at most 45 degrees |
| Use distance | 2.0 to 2.5 for things and people |

Walking is 3.3 m/s and running 5.5 m/s in the test game. A 30 m walk takes 9 s: give the player something to
see on it.

Steps:

1. Pick the floor origin and write every coordinate as X, Y, Z (Y up, -Z forward).
2. Place the start so the first thing the player sees is the goal or a clue. Avoid starting against a wall.
3. Draw each doorway, then check the line of sight from the start to the next goal.
4. Place interactions so the player can stand in front of them: 1 m of free floor, nothing solid between.
5. Write trigger boxes wider than the gap they cover, 2 m or higher.
6. Set the next region's entry point inside its floor, facing into the room.
7. Walk the route on paper in both directions and add the distances.
