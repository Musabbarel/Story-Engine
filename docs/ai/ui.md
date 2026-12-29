# Native resolution UI

Run the compiled example from the workspace root.

    cargo run --release -p angine-engine --example ui

See `engine/examples/ui.rs`. It writes `target/shots/ui-*-dark.png` and
`ui-*-light.png`, checks allocations, and times 10,000 HUD builds after 500 warm-ups.
No window or GPU needed. PNG output and font loading allocate outside the timed loop.

## Setup and frame

```rust
use angine_engine::ui::*;
let font = Font::load(DEFAULT_FONT, 1080, false)?;
let mut ui = Ui::new(font, 1920, 2048); // width in pixels, quad capacity

ui.clear();
ui.crosshair();
ui.prompt("[E]  Pasaportu ver", 0.65);
ui.subtitle(Some("Nöbetçi"), ["Işığı söndür, Çağrı.", "Öğleden sonra görüşürüz."]);
ui.check()?;
ui.save_png("hud.png", [23, 34, 49, 255], &[])?;
```

Use the actual window height in Font::load. Rebuild at resize, skipping minimized windows.
Font borrows outline TTF or OTF bytes. The included DejaVu Sans comes from the host's
ttf-dejavu package. Keep engine/src/ui/LICENSE with redistributed copies.
ab_glyph is pure Rust and already in the workspace dependency graph. It parses outlines,
reads legacy kern pairs and rasterizes directly into the atlas. No complex shaping, bidi,
GPOS layout, case conversion, hinting or dynamic glyph insertion.

Four bitmap sizes keep small strokes and large curves at native resolution without a
distance-field shader. Size::{Small, Body, Subtitle, Large} use 24, 32, 46 and 92
virtual pixels respectively, measured from ascent to descent. The atlas tries printable
ASCII, Latin-1, Latin Extended-A, general punctuation, arrows and optionally Cyrillic
(U+0400–04FF, last argument true). Coverage depends on the font. Check Font::contains.
Missing characters draw a hollow box. Font::missing lists each distinct attempted
missing character once across frames. Read this diagnostic outside the frame loop.

## Layout

Rect(x, y, width, height) starts at the top left. Y grows down. Virtual height is
1080, width follows the window aspect. Ui::safe insets each edge by 5%.
Ui::set_clip replaces the clip and returns the previous rectangle for restoration.
Ui::clear restores the full screen. All primitives clip on the CPU, including UVs.

Font::width measures a line. Font::lines(text, size, width) yields borrowed lines
wrapped at spaces, newlines and, for oversized words, scalar boundaries.
Size::line_height gives the row spacing. Ui::text draws one vertically centered line
with Align::{Left, Center, Right}. It squeezes oversized lines horizontally to fit.
Wrap long prose first. Collect line ranges before mutating the same Ui if necessary.

Story::subtitle already supplies the current page. Pass its lines directly to
Ui::subtitle, resolving actor ids with Story::actor_name. It displays up to two
lines and an optional speaker. Story controls page timing. For standalone text,
call story::wrap_subtitle(text, width, &mut ranges) at load and use
ranges.chunks(page_size). StoryConfig defaults to 40 characters and two lines.
The dark box uses alpha 224/255 even on bright scenes.

Ui::choices takes a slice of Choice { label, disabled } and the focus index.
Some(reason) dims a row and prints its reason. Game logic owns selection.
Four rows are visible around focus. Ui::timings(fps, systems) takes pairs of
names and milliseconds. Ui::keys(title, keys) takes label and binding pairs.
Ui::timings shows the first seven rows; Ui::keys shows every row that fits (28). Ui::prompt accepts progress from 0 to 1.
Ui::crosshair draws a dot. Draw the menu on its own screen.

## Menu

Load engine/src/ui/menu.ron or merge its six actions into the game map.
Resolve MenuActions::bind(&map) once. Keep MenuState and the settings in game code.
Pass a temporary slice of (label, Item) pairs to Ui::menu each step. MenuInput
takes StepInput and the current cursor in physical window pixels. Supply
CursorMoved coordinates or integrate mapped relative mouse axes in game code.
A stationary cursor leaves keyboard focus alone. Use neutral input when redrawing
between steps. Rebuild the list after clearing it.

Up/down wrap and keep focus visible through a window of eleven rows.
Left/right adjust Slider (&mut f32, 0..1, step 0.05), flip Toggle (&mut bool)
or cycle Choice (&mut usize, labels). Accept activates a Button, toggles or cycles.
Click selects a row and activates it, or sets a slider by position.
The return value is the activated button index. Arrow keys, Enter, gamepad D-pad,
South and left mouse are bound in the example.

## Renderer contract

Draw after upscale at window resolution. Ui::vertices returns repr(C) records, stride
40 bytes. Offsets in bytes are 0 for position (float2 physical pixels), 8 for UV
(float2 normalized), 16 for color (RGBA8 straight alpha), 20 for shape (float4
center and half extents), 36 for corner radius (float). Shape uses physical pixels.
Ui::indices are u32 triangle-list indices. Disable culling and depth. Iterate
Ui::batches in order. Each Batch gives texture, first index and index count.
Adjacent quads sharing a texture form one batch.

Texture 0 is Font::atlas() returning (R8 coverage bytes, width, height) in row order.
Sample as white RGB with sampled alpha, nearest filter, clamp to edge, no mips.
Ui::rect uses a white texel. Radius 0 gives square corners. For positive radius r,
multiply alpha by the following coverage at fragment center p.

```glsl
vec2 d = abs(p - center) - halfExtent + r;
float coverage = clamp(r + 0.5 - length(max(d, 0.0)) - min(max(d.x, d.y), 0.0), 0.0, 1.0);
```

Ui::nine_slice takes an external texture id starting at 1, target rectangle,
uniform border thickness, normalized UV inset and tint. Multiply texel by vertex
color and blend source-over in sRGB byte space to match the UNORM output.
Ui::raster returns RGBA8 bytes. Pass tightly packed RGBA8 Image entries in texture
id order starting at 1. Missing or malformed images display magenta.

E0850 reports invalid fonts, heights outside 1..=4320 or atlas overflow (4096×8192).
E0851 from Ui::check means excess quads were dropped until clear. Increase capacity.
E0852 reports PNG output failure. To draw it with the GPU: `Renderer::draw_layers` in `docs/ai/render.md`.
