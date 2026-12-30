# Text on screen, HUD and menu

The UI draws text, a prompt, subtitles, choices, counters, a crosshair and a pause menu over the finished
3D picture at window resolution. It has one built-in font (DejaVu Sans) with Latin and optional Cyrillic. It
has no widgets beyond these, no layout files and no right-to-left or complex scripts.

## Where it lives

| What | File |
|---|---|
| Every text | `game/data/story/lang/tr.ron` |
| What the HUD shows | `TestWorld::hud` in `game/src/lib.rs` |
| Ready HUD pieces | `story_engine::fps::hud` |
| Pause menu | built into `fps::run` ([settings](settings.md)) |
| Reference | [setup](../ai/ui.md#setup-and-frame), [layout](../ai/ui.md#layout), [menu](../ai/ui.md#menu) |

## Change a text

1. Find the key in `lang/tr.ron`, for example `prompt.pistol`.
2. Change the value. Keep the key.
3. Run `story-engine check game/data`. Expected: `0 errors, 0 warnings`.

## Show your own line of text

Positions are in virtual pixels: the screen is 1080 high, x grows right, y grows down. `Ui::safe()` is the
screen without a 5% edge.

This program was compiled and run. It writes a picture without a window. To try it, save it as
`engine/examples/guide_ui.rs` in a copy of the repository and run
`cargo run -p story-engine --example guide_ui`.

~~~rust
use story_engine::ui::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = Ui::new(Font::load(DEFAULT_FONT, 1080, false)?, 1920, 2048);
    ui.clear();
    ui.crosshair();
    ui.prompt("[E]  Take the cup", 0.5);
    let safe = ui.safe();
    ui.text(Rect(safe.0, safe.1, safe.2, 120.0), "Chapter 1: The yard", Size::Large, Align::Center, WHITE);
    ui.subtitle(Some("Guard"), ["Put it on the table."]);
    ui.check()?;
    ui.save_png("target/guide_ui.png", [23, 34, 49, 255], &[])?;
    Ok(())
}
~~~

In a game, put the same calls in `draw_ui` after `ui.clear()`.

## To change this, edit that

| Effect | Where | Values |
|---|---|---|
| Text size | the `Size` argument | `Small` 24, `Body` 32, `Subtitle` 46, `Large` 92 virtual pixels |
| Text side | the `Align` argument | `Left`, `Center`, `Right` |
| Colour | the colour argument | `[r, g, b, a]`, 0 to 255 |
| Subtitle width and lines | story `config` ([story](story.md#to-change-this-edit-that)) | 40 characters, 2 lines |
| Prompt fill | second argument of `prompt` | 0 to 1 |
| Key list | `keys.title`, `keys.<name>`, `keys.<name>.key` in the language file | 28 rows at most |
| Cyrillic letters | third argument of `Font::load` | bool |
| Other font | bytes of a TTF or OTF instead of `DEFAULT_FONT` | keep its licence with the game |

## Add the credit line

The licence asks a game to show "Made with Story Engine" at its end and in its credits
([licence](license.md)). Show it with `ui.text` on your ending screen.

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| Hollow boxes instead of letters | the font lacks the character | use another character or font; check `Font::contains` |
| Letters cut off at the bottom | the rectangle is lower than the text size | give it at least the line height |
| Text is squeezed | the line is wider than its rectangle | widen it or wrap with `Font::lines` |
| Part of the HUD is missing | quad capacity full (`ui.check` reports it) | raise the second number of `Ui::new` |
| Text blurred or small after a resize | the font was loaded for another height | load it again for the new height |
| Choices overlap the key list | both drawn | hide the key list while choices show, as the test game does |
