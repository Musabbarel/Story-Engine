<img src="assets/icon.svg" width="64" height="64" alt="">

# Story Engine

A from-scratch Rust and Vulkan 1.3 engine for short, story-driven, low-poly first-person games. Its docs are plain text, so AI agents can use it too.

The public name is Story Engine. The command and the crates are still called `angine`.

![A shooting range in the test world](docs/images/shooting-range.jpg)

**Status:** In development. The playable test world works. The API is not stable.

## What works now

- Vulkan 1.3 renderer, in a window or headless (screenshots and PNG output)
- Fixed 60 Hz step, fixed-size pools, frame and zone arenas, action map input with record and replay
- Lights, shadows, lightmaps and probes, fog, sky, custom material shaders
- Skinned characters, held items, UI, particles, bloom
- Vehicles: car, boat, endless road
- Story flags, triggers, dialogue and saves; NPCs with waypoint routes
- Items, weapons, explosives and breaking objects at run time
- glTF to package pipeline (`angine pack`), offline static baking, and `angine check` for models and game data

## Requirements

- Rust (stable, installed with rustup)
- A GPU driver with Vulkan 1.3
- `glslc` at build time (package `shaderc`)
- A graphical session for the window modes. `--headless` needs no window.

If `cargo` is not on your PATH:

```sh
export PATH="$HOME/.cargo/bin:$PATH"
```

## Build and run

```sh
cargo build --release
cargo test
cargo run --release -p angine-game     # the playable test world (binary: test-dunyasi)
```

The test world runs with keys shown on screen. Escape pauses.

Headless mode renders without a window and replays recorded input:

```sh
target/release/test-dunyasi --headless --frames N [--screenshot PNG [--at FRAME]]
```

The `angine` command is built to `target/release/angine`. Run `angine help` for the list of commands.

## Pictures

| Picture | What it shows |
|---|---|
| <img src="docs/images/npc-talk.jpg" width="240" alt=""> | Talking to an NPC, with the key help on screen |
| <img src="docs/images/smoke-and-debris.jpg" width="240" alt=""> | Smoke and breaking brick |
| <img src="docs/images/car-road.png" width="240" alt=""> | Driving the car on the endless road |
| <img src="docs/images/boat-lake.png" width="240" alt=""> | The boat on the lake |

## Docs

- [AGENTS.md](AGENTS.md): commands, repo map, rules for agents
- [docs/ai/render.md](docs/ai/render.md): renderer, drawing, headless screenshots
- [docs/ai/lighting.md](docs/ai/lighting.md): lights, shadows, fog, sky
- [docs/ai/materials.md](docs/ai/materials.md): material options and custom shaders
- [docs/ai/systems.md](docs/ai/systems.md): systems, scheduler, events
- [docs/ai/input.md](docs/ai/input.md): bindings, record and replay
- [docs/ai/vehicles.md](docs/ai/vehicles.md): car, boat, endless road
- [docs/ai/story.md](docs/ai/story.md): story data, dialogue, triggers
- [docs/ai/npc.md](docs/ai/npc.md): NPC files and routes
- [docs/ai/items.md](docs/ai/items.md): items, weapons, damage
- [docs/ai/assets.md](docs/ai/assets.md): glTF packages and `angine check`
- [docs/ai/bench.md](docs/ai/bench.md): benchmark baseline

## License

[Story Engine License 1.0](LICENSE). In short; the license text decides:

- You may make and sell games with the engine for free. Your game code and assets are yours and may stay private.
- Show "Made with Story Engine" at the end of the game and in its credits.
- If you release a changed engine, or a game that contains one, publish the engine changes in a public GitHub fork.
- You may not sell the engine itself.

The source is public, but this is not an open source license in the usual sense, because of the last rule.

Third-party parts keep their own licenses. These are the Rust libraries, among them Symphonia (MPL-2.0), and the DejaVu Sans font, whose license is in [engine/src/ui/LICENSE](engine/src/ui/LICENSE).

## Türkçe

Story Engine, kısa ve hikaye odaklı birinci şahıs oyunlar için Rust ve Vulkan 1.3 ile yazılmış bir motordur. Proje hâlâ geliştirme aşamasındadır. Test dünyasını çalıştırmak için Vulkan 1.3 destekleyen bir ekran sürücüsü ve Rust gerekir. Proje klasöründe `cargo run --release -p angine-game` komutunu çalıştırın; ayrıntılar için AGENTS.md dosyasına bakın. Lisansın Türkçe özeti: [LISANS-OZETI.md](LISANS-OZETI.md).

Created in [T3 Code](https://t3.codes).
