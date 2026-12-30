<img src="assets/icon.svg" width="96" height="96" alt="Story Engine icon: a campfire">

# Story Engine

A game engine built for two things: **games that run fast on weak hardware**, and **AI agents that write those games**.

You tell an agent your story. The agent reads the docs in this repository and builds a short, low-poly, first-person game with the engine. The engine measures the result and tells the agent what is too heavy and how to fix it.

The engine is our own code, not a mod of another engine. It is written in the Rust language and draws through Vulkan 1.3.

> **Still in development.** Names and functions can change, so a game made today may need edits after an update. The command you type is `story-engine`.

## How an agent works with it

```mermaid
flowchart LR
    S[Your story] --> A[AI agent]
    D[Skill, guide and AGENTS.md] --> A
    A --> G[Game code and data]
    G --> C[story-engine check, run, bench]
    C -->|error with its fix, picture, measured times| A
    C --> O[Game inside its budget]
```

The engine talks to the agent at every step:

- **Errors carry the fix.** Each one has a code, the measured value, the limit and what to do. `story-engine explain CODE` gives the cause.

  ```
  E0704 triangle_budget
    cause: An object has more triangles than the budget of its kind.
    fix: Decimate the mesh, or set the extras `kind` to what it really is.
  ```

- **The code explains itself.** Modules start with notes on what they do, and the docs quote examples that compile.
- **The agent can look at its work.** `story-engine run --headless` draws without a window and writes a PNG and the state as JSON.
- **Every command prints plain text or JSON.** There is no editor to click through.

## Files for agents

| File | What it gives the agent |
|---|---|
| [AGENTS.md](AGENTS.md) | Start here: commands, map of the code, rules |
| [Game skill](skill/story-engine-game/SKILL.md) | From your story to a finished game, step by step: parts, map, chapters, places, characters, models, animation, testing |
| [docs/guide/](docs/guide/README.md) | "How do I add or change this?", one page per task |
| [docs/ai/](docs/ai) | Exact reference, one page per topic: rendering, physics, story, items, vehicles, sound, saves and more |
| [docs/ai/costs.md](docs/ai/costs.md) | What each feature costs, measured |
| [docs/ai/errors.md](docs/ai/errors.md) | Every error code with cause and fix |

## Optimization is the main goal

The target machine is a laptop with integrated graphics (Intel i7-1165G7, Iris Xe). These are the limits the engine is built around:

| Per frame | Limit |
|---|---|
| Frame time | 16.67 ms (60 FPS), also for the slowest 1% |
| CPU / GPU | 4 ms / 5 ms |
| Physics | 1 ms |
| Game and story code | 1 ms |
| Visible triangles / draw calls | 100,000 / 500 |
| Memory allocations | 0 |

How the engine keeps a game inside them:

- Every game system must declare its time budget, how often it runs and its capacity. Without them the code does not compile. The report shows who goes over.
- Bullets, debris, particles and sounds live in fixed pools that are reserved when the level loads.
- Static light is baked before the game runs. The scene is drawn at low resolution and scaled up.
- `story-engine check` reports models and data that are too heavy before they reach the game.
- `story-engine bench` compares a change with a saved baseline and fails when it got slower.

Measured on the target machine: a night street with 100,000 triangles, 500 draw calls and every effect on takes 1.44 ms of GPU time on average and 4.31 ms for the slowest 1%, at 1280x720. Details and conditions are in [costs.md](docs/ai/costs.md). The steady 60 FPS goal is still to be confirmed on an idle machine.

## What the engine has

- Renderer: baked and moving lights, shadow, fog, sky, particles, bloom, custom shaders
- Physics: rigid bodies, joints, character movement, breaking objects, explosions
- Vehicles: car, boat, endless road
- Story: flags, triggers, dialogue, characters with routes
- Items and weapons, skinned animation, menus and HUD, 3D sound, save games

## Make a game

Give your agent this repository and your story. For example:

> Make a game with Story Engine: https://github.com/Musabbarel/Story-Engine
> Read AGENTS.md and follow skill/story-engine-game/SKILL.md. My story: ...

The free starter models in [sample/starter](sample/starter/README.md) and the playable test world in `game/` are there to copy from.
The skill and the guide are new and still growing.

## Install

1. [Rust](https://rustup.rs), stable
2. `glslc`, the shader compiler: package `shaderc` on Arch, or the [Vulkan SDK](https://vulkan.lunarg.com)
3. A graphics driver with Vulkan 1.3

```sh
cargo build --release
target/release/story-engine help
target/release/story-engine new game my_game ../my_game   # a small whole game to start from
```

Download a version from [Releases](https://github.com/Musabbarel/Story-Engine/releases), or clone the repository for the newest state.
Development happens on Linux. Windows is not tested yet.

## License

[Story Engine License 1.0](LICENSE). In short; the license text decides:

- Make and sell games for free. Your game code and assets are yours and may stay private.
- Show "Made with Story Engine" at the end of the game and in its credits.
- If you release a changed engine, or a game that contains one, publish the engine changes in a public GitHub fork.
- You may not sell the engine itself. Because of this rule it is not an open source license in the usual sense.

Sample games, templates and assets are free for any use under [CC0 1.0](licenses/CC0-1.0.txt). Third-party parts keep their own licenses. These are the Rust libraries, among them Symphonia (MPL-2.0), and the DejaVu Sans font, whose license is in [engine/src/ui/LICENSE](engine/src/ui/LICENSE).

## Türkçe

Story Engine iki amaçla yapılıyor: zayıf bilgisayarda bile hızlı çalışan oyunlar ve bu oyunları yazan yapay zeka ajanları. Sen hikayeni anlatırsın, ajan bu depodaki dosyaları okuyup oyunu yapar. Motor her adımda ajana yol gösterir: hatalar çözümüyle birlikte gelir, her özelliğin maliyeti ölçülüp yazılmıştır, bütçeyi aşan model veya kod bildirilir.

Ajan önce [AGENTS.md](AGENTS.md) dosyasını, sonra [docs/ai/](docs/ai) içindeki konu sayfalarını okur. Hikayeden oyuna giden yolu [oyun yapma skill'i](skill/story-engine-game/SKILL.md) adım adım, tek tek işleri [rehber](docs/guide/README.md) anlatır (ikisi de İngilizce). Lisansın Türkçe özeti: [LISANS-OZETI.md](LISANS-OZETI.md).

Created in [T3 Code](https://t3.codes).
