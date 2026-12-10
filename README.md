# Snakers

A static Snake game in Rust, built with [Leptos](https://leptos.dev) (client-side
rendering only) and [Trunk](https://trunkrs.dev). No backend: the whole game is a
wasm bundle plus a stylesheet, so it deploys to any static host.

## Features

- 20×20 board drawn on a `<canvas>` (scaled crisp on HiDPI displays)
- Four modes: Classic, Wrap (edges wrap around), Maze (obstacle walls), and
  Zen (no way to die)
- Keyboard (arrows / WASD, `1`–`4` for mode, `M` for sound), swipe steering
  on the board, and an on-screen touch D-pad
- Start, pause/resume, restart, and game-over / win overlays; the round also
  pauses automatically when the tab loses focus
- Score, plus a per-mode top-5 leaderboard persisted in `localStorage`
  (recorded when a round ends, so Zen scores reach its board only on a
  full-board win; upgrading from the pre-mode version migrates the old single
  best score into the Classic board only)
- Synthesized sound effects (eat, golden, death, win) with a persisted mute
  toggle, and four colour themes (Midnight, Ocean, Forest, Sunset) applied to
  both the page and the canvas
- Speed slider (1 = slowest, 10 = fastest), applied live, with a gentle ramp
  (+1 level per five normal foods, up to +3, capped at speed 10) as you eat;
  the chosen speed, mode, theme and mute setting are remembered between visits
- Combo chains: eat again within 60 ticks to multiply points (up to ×5), and
  a golden bonus food worth 50 points before the multiplier (up to 250)
  appears after every fifth normal food if none is currently active — grab it
  before it expires (60 ticks: ~14s at speed 1, ~10s at speed 5, ~4s at
  speed 10, less as the ramp raises the effective speed)

## Requirements

- Rust with the `wasm32-unknown-unknown` target
- Trunk
- A `wasm-bindgen` CLI matching the `wasm-bindgen` crate in `Cargo.lock`
  (Trunk refuses to build on a mismatch)

## Run

```sh
trunk serve
# http://127.0.0.1:8080
```

## Build and deploy

```sh
trunk build --release
```

Deploy the contents of `dist/` at a site root. Trunk hashes asset names and
rewrites `index.html`; for a subpath, build with `--public-url /subpath/`.

## Controls

| Input         | Action                     |
| ------------- | -------------------------- |
| Arrows / WASD | Turn                       |
| Space         | Start / pause / resume / play again |
| R             | Restart                    |
| 1–4           | Switch mode (1 Classic, 2 Wrap, 3 Maze, 4 Zen) |
| M             | Mute / unmute sound        |
| Swipe         | Turn (touch / pointer)     |
| D-pad buttons | Turn (touch devices)       |

Turns are queued (up to two) so two quick presses work, and a 180° reversal is
ignored. Eating food grows the snake and scores a base 10 points — chained
quickly, each eat raises a combo multiplier (up to ×5) for 60 ticks until the
chain lapses. Every fifth normal food spawns a golden bonus worth 50 points
before the multiplier (up to 250) if none is currently active; if one is still
on the board, that spawn is skipped until the next fifth normal food. In
Classic and Maze, hitting a wall, an obstacle, or yourself ends the round;
Wrap re-enters on the opposite edge but your body still kills; Zen cannot die
— edges wrap and your own body is harmless there — but filling the board still
wins.

## Layout

```
src/
  main.rs   wasm entry point: panic hook + mount
  app.rs    Leptos app: layout, signals, clock, input, overlays
  game.rs   pure game rules (no DOM), unit-tested on the host
  draw.rs   canvas painting from a game snapshot
style/main.css
index.html  Trunk shell
```

`game.rs` has no browser or DOM dependency, so the rules are tested with a plain
`cargo test` on the host. The clock runs on a fixed 20 ms interval and steps the
game once enough time has elapsed for the effective speed (slider speed plus
the ramp), which is what lets the slider take effect without recreating the
timer.
