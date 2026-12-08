# Snakers

A static Snake game in Rust, built with [Leptos](https://leptos.dev) (client-side
rendering only) and [Trunk](https://trunkrs.dev). No backend: the whole game is a
wasm bundle plus a stylesheet, so it deploys to any static host.

## Features

- 20×20 board drawn on a `<canvas>`
- Keyboard (arrows / WASD) and on-screen touch D-pad
- Start, pause/resume, restart, and game-over / win overlays
- Score, plus a best score persisted in `localStorage`
- Speed slider (1 = slowest, 10 = fastest), applied live

## Requirements

- Rust with the `wasm32-unknown-unknown` target
- Trunk
- A `wasm-bindgen` CLI matching the `wasm-bindgen` crate in `Cargo.lock`
  (Trunk refuses to build on a mismatch)

On this machine all three come from `../devenv.nix`.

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

| Input              | Action                    |
| ------------------ | ------------------------- |
| Arrows / WASD      | Turn                      |
| Space              | Start / pause / play again |
| R                  | Restart                   |
| D-pad buttons      | Turn (touch devices)      |

Turns are queued (up to two) so two quick presses work, and a 180° reversal is
ignored. Eating food grows the snake and scores 10 points; hitting a wall or
yourself ends the round; filling the board wins.

## Layout

```
src/
  main.rs   wasm entry point: panic hook + mount
  app.rs    Leptos app: layout, signals, clock, input, overlays
  game.rs   pure game rules (no DOM), fully unit-tested
  draw.rs   canvas painting from a game snapshot
style/main.css
index.html  Trunk shell
```

`game.rs` has no browser or DOM dependency, so the rules are tested with a plain
`cargo test` on the host. The clock runs on a fixed 20 ms interval and steps the
game once enough time has elapsed for the selected speed, which is what lets the
slider take effect without recreating the timer.
