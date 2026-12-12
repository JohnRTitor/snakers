# Snakers

A static Snake game in Rust, built with [Leptos](https://leptos.dev) (client-side
rendering only) and [Trunk](https://trunkrs.dev). No backend: the whole game is a
wasm bundle plus a stylesheet, so it deploys to any static host.

## Features

- Board drawn on a `<canvas>` (scaled crisp on HiDPI displays; the snake
  slides smoothly between ticks while playing — wrap/portal head jumps snap,
  and Ready/Paused/GameOver draw at logical cells), sized 15×15, 20×20,
  25×25 or 30×30 via the board selector (daily always plays at 20×20)
- Four modes: Classic, Wrap (edges wrap around), Maze (obstacle walls in one
  of three layouts, chosen when a board is created — at startup, on
  board-size change, or from the daily seed — plus a portal pair), and Zen
  (no way to die)
- Power-ups spawn after every third normal food if none is currently live:
  Slow-mo (halves the clamped effective speed, integer division, minimum
  level 1), Ghost (pass through your body and Maze obstacle walls; outer
  walls still kill), Chili (+3 speed levels before the level-10 clamp) —
  collect before they expire
- Keyboard (arrows / WASD, `1`–`4` for mode, `M` for sound), swipe steering
  on the board (pointer events, so touch, pen and mouse all work), and
  on-screen touch controls — a D-pad or a drag joystick, or off (the D-pad is
  shown by default when the primary pointer is coarse, typically a
  touchscreen; the choice is remembered)
- Start, pause/resume, restart, and game-over / win overlays, plus Pause and
  Restart buttons next to the board (below it in portrait, beside it in the
  landscape split view); the round also pauses automatically when the tab
  loses focus or the window is hidden
- Mobile-first responsive layout: the board stays square and centred, sized
  to the viewport (the board uses `svh` so the collapsing address bar
  cannot resize or hide it; the page body itself is `min-h-dvh`), with
  `env(safe-area-inset-*)` padding for notches and gesture bars, a compact
  landscape split view, and 44px+ touch targets throughout
- Score, plus a per-mode top-5 leaderboard persisted in `localStorage`
  (recorded when a round ends — in Zen, a non-zero score is recorded on a
  full-board win or when you choose "Save score & finish"; a zero-point
  save ends the round and records nothing there, though it does count as a
  finished round in lifetime stats; upgrading from the pre-mode version
  migrates the old single best score into the Classic board only)
- Daily challenge: seeded from your local calendar date, with its mode
  rotating Classic → Wrap → Maze by local epoch day and a leaderboard keyed
  by that date; restarting replays the identical board
- Eleven achievements driven by lifetime stats (foods eaten, golden bonuses,
  power-ups collected, best combo multiplier, total wins including Maze/Zen
  subset wins, and rounds ended by death, win or a manual Zen save),
  persisted between visits and shown alongside a lifetime-stats panel
  showing rounds finished, wins (with win rate), foods eaten, golden eaten,
  and best multiplier. Power-up count and Maze/Zen win subtotals are tracked
  for achievements but not displayed.
- Particle bursts on eats and round endings, plus a screen shake on death
  (both suppressed under `prefers-reduced-motion`)
- Synthesized sound effects (eat, golden, power-up, portal, death, win)
  with a persisted mute toggle, and five colour themes (Midnight, Ocean,
  Forest, Sunset, and Contrast — a blue/orange pairing for red-green colour
  deficiency) applied to both the page and the canvas from `draw::Palette`
  (`apply_theme` writes the page CSS variables from it; `style/tailwind.css`
  retains only the Midnight first-paint `:root` colour defaults, plus the
  `@theme inline` bridge from those runtime variables to Tailwind tokens,
  the shake keyframes, and the `handheld-landscape` variant)
- Speed slider (1 = slowest, 10 = fastest), applied live, with a gentle ramp
  (+1 level per five normal foods, up to +3, capped at speed 10) as you eat;
  the chosen speed, mode, board size, theme, mute setting and on-screen
  control choice are remembered between visits
- Combo chains: eat again within 60 ticks to multiply points (up to ×5), and
  a golden bonus food worth 50 points before the multiplier (up to 250)
  appears after every fifth normal food if none is currently active — grab it
  before it expires (60 ticks: ~14s at speed 1, ~10s at speed 5, ~4s at
  speed 10, less as the ramp or Chili raises the effective speed, and longer
  while Slow-mo lowers it)

## Requirements

- Rust with the `wasm32-unknown-unknown` target
- Trunk (it downloads the pinned Tailwind CSS CLI for the stylesheet build;
  verify `~/.cache/trunk/tailwindcss-<version>/tailwindcss` against the
  release SHA-256 if you want supply-chain assurance)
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
| Daily button  | Today's seeded challenge   |
| Board buttons | Board size (15×15 – 30×30) |
| Save score & finish (Zen, while playing) | Record a non-zero score and finish the round |
| Swipe         | Turn (touch / pen / mouse drag on the board) |
| D-pad buttons | Turn (steers on touch-down, not on release) |
| Joystick      | Drag inside the ring to steer (alternative to the D-pad) |
| D-pad / Stick / Off | Choose the on-screen steering aid, or hide it (remembered) |
| Pause / Resume | Pause or resume a round in progress (Space does this too, and also starts or replays) |
| Restart       | Restart the round (same as R) |
| D-pad         | Show or hide the on-screen direction pad (remembered) |

Turns are queued (up to two) so two quick presses work, and a 180° reversal is
ignored. Eating food grows the snake and scores a base 10 points — chained
quickly, each eat raises a combo multiplier (up to ×5) for 60 ticks until the
chain lapses. Every fifth normal food spawns a golden bonus worth 50 points
before the multiplier (up to 250) if none is currently active; if one is still
on the board, that spawn is skipped until the next fifth normal food. In
In Classic and Maze, hitting an outer wall ends the round; hitting an
obstacle or yourself also ends it unless Ghost is active. In Maze, entering a
purple portal ring exits at its pair, unless that exit cell is occupied by
your non-tail body. Wrap re-enters on the opposite edge, but your body still
kills unless Ghost is active. Zen cannot die — edges wrap and your own body
is harmless there — but filling the board wins, and "Save score & finish"
records a non-zero score without one.

## Layout

```
src/
  main.rs          wasm entry point: panic hook + mount
  app.rs           Leptos app: layout, signals, clock dispatch, input, overlays
  game.rs          pure game rules (no DOM), unit-tested on the host
  settings.rs      localStorage persistence + pure recording/parsing logic
  achievements.rs  lifetime stats + unlock rules (pure)
  draw.rs          canvas painting from a game snapshot
style/tailwind.css  Tailwind v4 entry: @source, theme tokens, Midnight
                    `:root` defaults, shake keyframes, `handheld-landscape` variant
index.html  Trunk shell
```

`game.rs` and `achievements.rs` have no browser or DOM dependency, so the rules
are tested with a plain `cargo test` on the host. The clock runs on a fixed
20 ms interval and steps the game once enough time has elapsed for the
effective speed (slider speed plus the ramp, with Chili/Slow-mo modifiers
applied by `Game::effective_speed`), which is what lets the slider take
effect without recreating the timer.
