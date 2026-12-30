# Rebind use

In [input.ron](../../game/data/input.ron) change the `use` entry to
`"use": [Key(KeyF), Pad(West)],` in the actions map. Keep the action name.
Check for an existing binding on that key. Update the prompt in the language table too.

~~~sh
story-engine check game/data/input.ron
~~~

Press F, hold it across two steps and release. Verify a press fires once and a hold continues.
Retest the pad and pause menu. If a recording diverges after changing action names,
record a fresh route and keep the original with its old build.
See [bindings](../ai/input.md#bindings-file-ron), [sampling](../ai/input.md#semantics)
and [reserved runner names](../ai/fps.md#names-the-engine-reads).
