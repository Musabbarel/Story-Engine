# Show a prompt and credits

Start with [the UI example](../../engine/examples/ui.rs). Load the font and reserve
quad capacity once. Register UI textures with the renderer. Clear the list before each frame.
For the sample prompt use `ui.prompt("[E]  Pasaportu ver", 0.65);` on that list.
Replace the string with a translated line and the fraction with actual hold progress.

Use [the sample game](../../game/src/lib.rs) to find `draw_ui`.
Keep subtitle and choice ordering consistent with story input. Display disabled reasons.
Add readable `Made with Story Engine` to the end and credits as described in [licence](license.md).

Test the longest line, Turkish characters, bright sky and dark rooms at two window sizes.
If the prompt vanishes, check capacity and texture registration before changing the font.
See [setup](../ai/ui.md#setup-and-frame) and [layout](../ai/ui.md#layout).
