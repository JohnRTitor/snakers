//! The Leptos app shell: layout, signals, game clock and input.

use std::mem::forget;
use std::time::Duration;

use leptos::ev;
use leptos::html::Canvas;
use leptos::prelude::*;
use web_sys::KeyboardEvent;

use crate::draw;
use crate::game::{Dir, Game, Status, CELL_PX, COLS, ROWS, TICK_MS};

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

    // Game clock. It runs for the lifetime of the page; `step` itself is the
    // no-op unless the round is playing.
    set_interval(
        move || game.update(|g| g.step()),
        Duration::from_millis(TICK_MS),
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
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = storage.set_item(BEST_KEY, &score.to_string());
    }
}
