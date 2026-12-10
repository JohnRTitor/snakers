//! The Leptos app shell: layout, signals, game clock and input.

use {
    crate::{
        draw,
        game::{
            CELL_PX, COLS, DEFAULT_SPEED, Dir, FRAME_MS, Game, MAX_SPEED, MIN_SPEED, ROWS, Status,
            tick_ms,
        },
    },
    leptos::{ev, html::Canvas, prelude::*},
    std::{cell::Cell, mem::forget, rc::Rc, time::Duration},
    wasm_bindgen::JsCast,
    web_sys::{HtmlInputElement, KeyboardEvent},
};

const BEST_KEY: &str = "snakers.best";

#[component]
pub fn App() -> impl IntoView {
    let game = RwSignal::new(Game::new(COLS, ROWS, js_sys::Date::now() as u64));
    let best = RwSignal::new(load_best());
    let canvas = NodeRef::<Canvas>::new();

    // Repaint whenever the game state changes.
    Effect::new(move |_| {
        let snapshot = game.get();
        if let Some(canvas) = canvas.get() {
            draw::draw(&canvas, &snapshot);
        }
    });

    // Persist a new best score as soon as a round ends.
    Effect::new(move |_| {
        let snapshot = game.get();
        if snapshot.status == Status::GameOver && snapshot.score > best.get_untracked() {
            best.set(snapshot.score);
            save_best(snapshot.score);
        }
    });

    // Game clock: checked every FRAME_MS, stepped only once enough time has
    // elapsed for the current speed. A fixed interval plus an accumulator is
    // what makes the slider possible at all: `set_interval` returns no handle
    // here, so the timer cannot be torn down and recreated on a speed change.
    let speed = RwSignal::new(DEFAULT_SPEED);
    let last_step = Rc::new(Cell::new(js_sys::Date::now()));
    set_interval(
        move || {
            let now = js_sys::Date::now();
            if now - last_step.get() >= tick_ms(speed.get_untracked()) as f64 {
                // Reset to `now` rather than accumulating: a throttled
                // background tab must not fast-forward the snake on return.
                last_step.set(now);
                game.update(|g| g.step());
            }
        },
        Duration::from_millis(FRAME_MS),
    );

    // Keyboard controls; same lifetime reasoning for the listener handle.
    forget(window_event_listener(
        ev::keydown,
        move |ev: KeyboardEvent| {
            match ev.key().as_str() {
                "ArrowUp" | "w" | "W" => game.update(|g| g.turn(Dir::Up)),
                "ArrowDown" | "s" | "S" => game.update(|g| g.turn(Dir::Down)),
                "ArrowLeft" | "a" | "A" => game.update(|g| g.turn(Dir::Left)),
                "ArrowRight" | "d" | "D" => game.update(|g| g.turn(Dir::Right)),
                " " => game.update(|g| g.primary_action()),
                "r" | "R" => game.update(Game::restart),
                _ => return,
            }
            ev.prevent_default();
        },
    ));

    let primary = move |_| game.update(|g| g.primary_action());
    let turn = move |dir: Dir| game.update(|g| g.turn(dir));

    let canvas_width = (COLS * CELL_PX).to_string();
    let canvas_height = (ROWS * CELL_PX).to_string();

    view! {
        <main class="app">
            <header class="hud">
                <h1>"Snakers"</h1>
                <div class="scores">
                    <span class="score">"Score " {move || game.get().score}</span>
                    <span class="best">"Best " {move || best.get()}</span>
                </div>
            </header>

            <section class="board">
                <canvas
                    node_ref=canvas
                    width=canvas_width
                    height=canvas_height
                    aria-label="Snake board"
                ></canvas>
                {move || {
                    let snapshot = game.get();
                    let (title, score, label) = match snapshot.status {
                        Status::Playing => return None,
                        Status::Ready => ("Ready?", None, "Start"),
                        Status::Paused => ("Paused", None, "Resume"),
                        Status::GameOver => (
                            if snapshot.is_won() { "You win!" } else { "Game over" },
                            Some(snapshot.score),
                            "Play again",
                        ),
                    };
                    Some(view! {
                        <div class="overlay">
                            <p class="overlay-title">{title}</p>
                            {score.map(|s| view! { <p class="overlay-score">{format!("Score {s}")}</p> })}
                            <button type="button" on:click=primary>{label}</button>
                        </div>
                    })
                }}
            </section>

            <label class="speed">
                "Speed"
                <input
                    type="range"
                    min=MIN_SPEED.to_string()
                    max=MAX_SPEED.to_string()
                    step="1"
                    value=DEFAULT_SPEED.to_string()
                    on:input=move |ev| {
                        let Some(input) = ev
                            .target()
                            .and_then(|t| t.dyn_into::<HtmlInputElement>().ok())
                        else {
                            return;
                        };
                        let Ok(value) = input.value().parse::<u32>() else {
                            return;
                        };
                        speed.set(value.clamp(MIN_SPEED, MAX_SPEED));
                    }
                />
                <span class="speed-value">{move || speed.get()}</span>
            </label>

            <div class="dpad" aria-label="Touch controls">
                <button type="button" class="dpad-up" aria-label="Up" on:click=move |_| turn(Dir::Up)>
                    "▲"
                </button>
                <button type="button" class="dpad-left" aria-label="Left" on:click=move |_| turn(Dir::Left)>
                    "◀"
                </button>
                <button type="button" class="dpad-down" aria-label="Down" on:click=move |_| turn(Dir::Down)>
                    "▼"
                </button>
                <button type="button" class="dpad-right" aria-label="Right" on:click=move |_| turn(Dir::Right)>
                    "▶"
                </button>
            </div>

            <p class="hint">"Arrows / WASD to move · Space to pause · R to restart"</p>
        </main>
    }
}

fn load_best() -> u32 {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(BEST_KEY).ok().flatten())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn save_best(score: u32) {
    let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) else {
        return;
    };
    let _ = storage.set_item(BEST_KEY, &score.to_string());
}
