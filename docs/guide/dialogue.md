# Dialogue: speech, choices, voice

A dialogue is a list of nodes. A node can show a line, run actions, branch, and offer choices. Subtitles are
timed by text length or voice length. There are no lip movements and no text input. One dialogue runs at a
time; another one interrupts it.

## Where it lives

| What | File |
|---|---|
| Dialogues | `dialogues:` in `<story folder>/*.ron`; test game `game/data/story/story.ron` |
| Text | `<story folder>/lang/*.ron` |
| Voice lengths | `sounds:` entries, `(id: "x", seconds: 1.4)` |
| Reference | [data format](../ai/story.md#data-format), [subtitle limits](../ai/story.md#subtitles-and-limits-config-at-most-once) |

## Add a new conversation

A clerk who takes a toll, answers a question once and lets you pass. This folder was checked and played.

`talk/story.ron`:

~~~ron
(
    flags: [Bool("paid", false), Int("coins", 5)],
    actors: [(id: "clerk", name: "name.clerk")],
    sounds: [(id: "vo_hello", seconds: 1.4)],
    events: ["gate_open"],
    interactables: [(id: "clerk", prompt: "prompt.talk", distance: 2.5, kind: Press, do: [StartDialogue("clerk")])],
    dialogues: [(id: "clerk", on_interrupt: Restart, nodes: [
        (id: "hello", speaker: "clerk", line: "clerk.hello", voice: "vo_hello", once: true, next: "offer"),
        (id: "offer", speaker: "clerk", line: "clerk.offer",
         choices: [
             (line: "choice.pay", when: Is("coins", Ge, 3), disabled: "reason.poor",
              do: [Add("coins", -3), Set("paid", true)], next: "open"),
             (line: "choice.ask", once: true, next: "why"),
             (line: "choice.leave"),
         ],
         timeout: (seconds: 8.0, choice: "choice.leave")),
        (id: "why", speaker: "clerk", line: "clerk.why", next: "offer"),
        (id: "open", speaker: "clerk", line: "clerk.open", do: [Emit("gate_open")]),
    ])],
)
~~~

`talk/lang/en.ron`:

~~~ron
{
    "name.clerk": "Clerk",
    "prompt.talk": "[E] Talk",
    "clerk.hello": "Good morning.",
    "clerk.offer": "The toll is three coins.",
    "clerk.why": "The road costs money to keep.",
    "clerk.open": "Go through.",
    "choice.pay": "Pay three coins.",
    "choice.ask": "Why pay?",
    "choice.leave": "Not now.",
    "reason.poor": "You do not have enough.",
}
~~~

`talk/play/pay.ron`:

~~~ron
[Look("clerk", 1.0), Press, Settle, Choose("choice.ask"), Settle, Choose("choice.pay"), Settle]
~~~

1. Run `story-engine check talk`. Expected: `0 errors, 0 warnings`.
2. See the words with the [transcript example](story.md#add-a-new-story) (step 5). The output is:

~~~text
[   0.03] dialogue clerk start
[   0.03] Clerk: Good morning.
[   1.53]   The toll is three coins.
[   3.45] choices: [ ] Pay three coins.  [ ] Why pay?  [ ] Not now.
[   3.55]   The road costs money to keep.
[   5.85]   The toll is three coins.
[   7.77] choices: [ ] Pay three coins.  [ ] Not now.
[   7.78] event gate_open
[   7.87]   Go through.
[   9.02] dialogue clerk end
flags: paid=1 coins=2
~~~

(Lines for the prompt, the use and the voice sound are left out here.)

3. To start it from the game, the player uses an interactable with `do: [StartDialogue("clerk")]`, or a
   [trigger](triggers.md) does the same.

## How a node runs

The line shows. Then, in this order: `choices` wait for the player; else the first true `branches` entry;
else `next`; else the dialogue ends. **A node without `next`, `branches` or `choices` ends the dialogue.**
A forgotten `next` leaves the later nodes unreachable (E0608). A node without `line` only routes.

## Change a dialogue

### Change what someone says

Edit the value in the language file. To change who speaks, set `speaker` to another actor id. The name shown
is the actor's `name` key.

### Add a choice

Add to the node's `choices`: `(line: "choice.new", next: "node_id")`. Without `next` it ends the talk.
Keep one choice with no `when` and no `once`, or the list can become empty (E0610).

### Show a choice only when allowed

`when: Is("coins", Ge, 3)` hides it. Add `disabled: "reason.poor"` to show it greyed with that reason.

### Say something different the second time

Put `once: true` on the first line's node, and give it `next`. Or branch on a flag that the first visit sets:
`branches: [(when: Flag("met"), next: "again")]`.

### Add a voice

1. Declare `sounds: [(id: "vo_hello", seconds: 1.4)]` with the real length.
2. Add `voice: "vo_hello"` to the node. The line lasts as long as the longer of text and voice.
3. The game plays the file when it gets the sound event ([audio](audio.md)).

### Make the player answer in time

`timeout: (seconds: 8.0, choice: "choice.leave")` picks that choice.

### Control what happens when the player walks away

`on_interrupt` on the dialogue: `Resume` repeats the current line later, `Restart` starts over, `Drop`
forgets it. The interrupt itself needs something that starts another dialogue, such as an `Exit` trigger
that starts a short goodbye ([test game](../../game/data/story/story.ron), `guard_left`).

## To change this, edit that

| Effect | Where | Unit, values | Default |
|---|---|---|---|
| Who speaks | node `speaker` | actor id | none |
| Line | node `line` | text key | none: routing node |
| Line duration | node `duration` | seconds | from text or voice |
| Actions as line appears | node `do` | actions | none |
| Skip on second visit | node `once` | bool | false |
| Which subtitle wins | dialogue `priority` | number | 1 |
| Characters per line, lines per page | `config: (chars_per_line:, lines_per_page:)` | | 40, 2 |
| Reading speed | `config: (reading_cps:)` | characters per second | 17 |
| Shortest, longest page | `config: (min_seconds:, max_seconds:)` | seconds | 0.833, 7.0 |

Placeholders: declare `texts: ["player"]`, write `{player}` in a line, and set it from game code with
`set_text`. Values are cut at 32 characters.

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| Dialogue ends after the first line | no `next` | add `next` |
| E0607 | `next` names a node that does not exist | fix the name |
| E0608 | a node nothing leads to | link or delete it |
| E0609 | no way out of a loop | give one node or choice no `next` |
| E0610 | all choices can be hidden | keep one unconditional choice |
| E0612 | unknown `{placeholder}` | add it to `texts` |
| Choice cannot be picked in a script | list not open yet | `Settle` before `Choose` |
