//! The Leptos app shell: layout, signals, game clock and input.

use {
    crate::{
        draw::{self, Theme},
        game::{
            CELL_PX, COLS, DEFAULT_SPEED, Dir, FRAME_MS, Game, GameConfig, MAX_SPEED, MIN_SPEED,
            Mode, ROWS, Status, tick_ms,
        },
    },
    leptos::{ev, html::Canvas, prelude::*},
    std::{
        cell::{Cell, RefCell},
        mem::forget,
        rc::Rc,
        time::Duration,
    },
    wasm_bindgen::JsCast,
    web_sys::{
        AudioContext, AudioContextState, HtmlInputElement, KeyboardEvent, OscillatorType,
        PointerEvent,
    },
};

const BEST_KEY: &str = "snakers.best";
const SPEED_KEY: &str = "snakers.speed";
const MODE_KEY: &str = "snakers.mode";
const MUTE_KEY: &str = "snakers.muted";
const THEME_KEY: &str = "snakers.theme";

#[component]
pub fn App() -> impl IntoView {
    migrate_legacy_best();
    let initial_speed = load_speed();
    let initial_mode = load_mode();
    let game = RwSignal::new(Game::with_config(
        GameConfig {
            cols: COLS,
            rows: ROWS,
            mode: initial_mode,
            base_speed: initial_speed,
        },
        js_sys::Date::now() as u64,
    ));
    let mode = RwSignal::new(initial_mode);
    let leaderboard = RwSignal::new(load_leaderboard(initial_mode));
    let new_best = RwSignal::new(false);
    let theme = RwSignal::new(load_theme());
    let muted = RwSignal::new(load_muted());
    let canvas = NodeRef::<Canvas>::new();

    // Repaint whenever the game state changes (or the theme does).
    Effect::new(move |_| {
        let snapshot = game.get();
        let current_theme = theme.get();
        if let Some(canvas) = canvas.get() {
            draw::draw(&canvas, &snapshot, current_theme);
        }
    });

    // Record a finished non-zero round in the snapshot mode's top 5, exactly
    // once per round (the effect re-runs while the overlay sits on GameOver).
    // Keyed by the snapshot's own mode, not the UI signal, so recording can
    // never land on the wrong board.
    let recorder = Rc::new(RefCell::new(ScoreRecorder::default()));
    Effect::new(move |_| {
        let snapshot = game.get();
        let board = if snapshot.mode == mode.get_untracked() {
            leaderboard.get_untracked()
        } else {
            load_leaderboard(snapshot.mode)
        };
        let recorded = recorder.borrow_mut().on_snapshot(
            snapshot.status,
            snapshot.mode,
            snapshot.score,
            snapshot.foods_eaten,
            &board,
        );
        match recorded {
            Some((updated, is_best)) => {
                save_leaderboard(snapshot.mode, &updated);
                if snapshot.mode == mode.get_untracked() {
                    leaderboard.set(updated);
                }
                new_best.set(is_best);
            }
            None => {
                if snapshot.status != Status::GameOver && new_best.get_untracked() {
                    new_best.set(false);
                }
            }
        }
    });

    // Keep the page colours in step with the canvas theme.
    Effect::new(move |_| {
        apply_theme(theme.get());
    });

    // The slider value, mirrored into the game as its base speed. The ramp
    // lives in the game, so the clock ticks at the game's effective speed
    // (base + ramp), derived here as a memo.
    let speed = RwSignal::new(initial_speed);
    let effective_speed = Memo::new(move |_| game.get().effective_speed());

    // Sound effects, derived from snapshot transitions: a score rise is an
    // eat (pitch climbs with the combo; a rise with no normal food eaten is
    // the golden bonus), and entering GameOver plays the death sweep or the
    // win arpeggio.
    let audio_ctx = Rc::new(RefCell::new(None::<AudioContext>));
    let prev_score = Rc::new(Cell::new(0_u32));
    let prev_foods = Rc::new(Cell::new(0_u32));
    let prev_status = Rc::new(Cell::new(Status::Ready));
    Effect::new(move |_| {
        let snapshot = game.get();
        let is_muted = muted.get_untracked();
        for sound in classify_sounds(
            prev_score.get(),
            prev_foods.get(),
            prev_status.get(),
            snapshot.score,
            snapshot.foods_eaten,
            snapshot.multiplier(),
            snapshot.status,
            snapshot.is_won(),
        ) {
            play_sound(&audio_ctx, is_muted, sound);
        }
        prev_score.set(snapshot.score);
        prev_foods.set(snapshot.foods_eaten);
        prev_status.set(snapshot.status);
    });

    // Game clock: checked every FRAME_MS, stepped only once enough time has
    // elapsed for the current speed. A fixed interval plus a last-step
    // timestamp is what makes the slider possible at all: `set_interval`
    // returns no handle here, so the timer cannot be torn down and recreated
    // on a speed change.
    let last_step = Rc::new(Cell::new(js_sys::Date::now()));
    set_interval(
        move || {
            let now = js_sys::Date::now();
            if now - last_step.get() >= tick_ms(effective_speed.get_untracked()) as f64 {
                // Reset to `now` rather than accumulating: a throttled
                // background tab must not fast-forward the snake on return.
                last_step.set(now);
                // Gate on Playing so idle screens do not repaint at tick rate.
                let _ = game.maybe_update(|g| {
                    if g.status == Status::Playing {
                        g.step();
                        true
                    } else {
                        false
                    }
                });
            }
        },
        Duration::from_millis(FRAME_MS),
    );

    // Keyboard controls; same lifetime reasoning for the listener handle.
    forget(window_event_listener(
        ev::keydown,
        move |ev: KeyboardEvent| {
            // Leave browser/OS shortcuts (reload, select-all, ...) alone.
            if ev.ctrl_key() || ev.meta_key() || ev.alt_key() {
                return;
            }
            let key = ev.key();
            if let Ok(digit) = key.parse::<usize>() {
                if (1..=Mode::ALL.len()).contains(&digit) {
                    apply_mode(mode, game, leaderboard, Mode::ALL[digit - 1]);
                    ev.prevent_default();
                }
                return;
            }
            match key.as_str() {
                "ArrowUp" | "w" | "W" => game.update(|g| g.turn(Dir::Up)),
                "ArrowDown" | "s" | "S" => game.update(|g| g.turn(Dir::Down)),
                "ArrowLeft" | "a" | "A" => game.update(|g| g.turn(Dir::Left)),
                "ArrowRight" | "d" | "D" => game.update(|g| g.turn(Dir::Right)),
                " " => game.update(|g| g.primary_action()),
                "r" | "R" => game.update(Game::restart),
                "m" | "M" => toggle_muted(muted),
                _ => return,
            }
            ev.prevent_default();
        },
    ));

    // Pause when the tab is hidden or the window loses focus, so a round is
    // never lost unattended. Same leaked-listener lifetime as above.
    forget(window_event_listener(ev::visibilitychange, move |_| {
        pause_if_hidden(game);
    }));
    forget(window_event_listener(ev::blur, move |_| {
        game.update(Game::pause);
    }));

    let primary = move |_| game.update(|g| g.primary_action());
    let turn = move |dir: Dir| game.update(|g| g.turn(dir));

    // Swipe start point on the canvas, shared by the pointer handlers below.
    let swipe_start = Rc::new(Cell::new(None::<(i32, i32)>));
    let swipe_end = Rc::clone(&swipe_start);
    let swipe_cancel = Rc::clone(&swipe_start);

    let canvas_width = (COLS * CELL_PX).to_string();
    let canvas_height = (ROWS * CELL_PX).to_string();

    view! {
        <main class="app">
            <header class="hud">
                <h1>"Snakers"</h1>
                <div class="scores">
                    <span class="score">"Score " {move || game.get().score}</span>
                    <span class="best">
                        "Best "
                        {move || leaderboard.get().first().copied().unwrap_or(0)}
                    </span>
                    {move || {
                        let snapshot = game.get();
                        (snapshot.combo >= 2).then(|| {
                            view! {
                                <span class="combo">
                                    {format!("Combo ×{}", snapshot.multiplier())}
                                </span>
                            }
                        })
                    }}
                </div>
            </header>

            <section class="board">
                <canvas
                    node_ref=canvas
                    width=canvas_width
                    height=canvas_height
                    aria-label="Snake board"
                    on:pointerdown=move |ev: PointerEvent| {
                        swipe_start.set(Some((ev.client_x(), ev.client_y())));
                    }
                    on:pointerup=move |ev: PointerEvent| {
                        let Some(start) = swipe_end.take() else {
                            return;
                        };
                        let Some(dir) = swipe_dir(start, (ev.client_x(), ev.client_y())) else {
                            return;
                        };
                        game.update(|g| g.turn(dir));
                    }
                    on:pointercancel=move |_| {
                        swipe_cancel.set(None);
                    }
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
                            {move || {
                                new_best.get().then(|| {
                                    view! { <p class="overlay-newbest">"New best!"</p> }
                                })
                            }}
                            <button type="button" on:click=primary>{label}</button>
                        </div>
                    })
                }}
            </section>

            <nav class="modes" aria-label="Game mode">
                {Mode::ALL
                    .iter()
                    .copied()
                    .map(|m| {
                        view! {
                            <button
                                type="button"
                                class=move || if mode.get() == m { "mode-btn active" } else { "mode-btn" }
                                aria-pressed=move || mode.get() == m
                                on:click=move |_| apply_mode(mode, game, leaderboard, m)
                            >
                                {m.label()}
                            </button>
                        }
                    })
                    .collect_view()}
            </nav>

            <section class="leaderboard" aria-label="Top scores">
                <h2>{move || format!("Top scores · {}", mode.get().label())}</h2>
                {move || {
                    leaderboard.get().is_empty().then(|| {
                        view! { <p class="lb-empty">"No scores yet — finish a round!"</p> }
                    })
                }}
                {move || {
                    let scores = leaderboard.get();
                    (!scores.is_empty()).then(|| {
                        view! {
                            <ol>
                                {scores
                                    .iter()
                                    .copied()
                                    .map(|s| view! { <li>{s}</li> })
                                    .collect_view()}
                            </ol>
                        }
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
                    value=initial_speed.to_string()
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
                        let value = value.clamp(MIN_SPEED, MAX_SPEED);
                        if value != speed.get_untracked() {
                            speed.set(value);
                            save_speed(value);
                            game.update(|g| g.set_base_speed(value));
                        }
                    }
                />
                <span class="speed-value">{move || speed.get()}</span>
            </label>

            <nav class="themes" aria-label="Theme and sound">
                {Theme::ALL
                    .iter()
                    .copied()
                    .map(|t| {
                        view! {
                            <button
                                type="button"
                                class=move || if theme.get() == t { "theme-btn active" } else { "theme-btn" }
                                aria-pressed=move || theme.get() == t
                                on:click=move |_| select_theme(theme, t)
                            >
                                {t.label()}
                            </button>
                        }
                    })
                    .collect_view()}
                <button
                    type="button"
                    class="theme-btn"
                    aria-pressed=move || muted.get()
                    on:click=move |_| toggle_muted(muted)
                >
                    {move || if muted.get() { "Sound: off" } else { "Sound: on" }}
                </button>
            </nav>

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

            <p class="hint">
                "Arrows / WASD or swipe to move · Space start/pause/resume · R to restart · 1–4 mode · M sound"
            </p>
        </main>
    }
}

/// Switch the persisted mode and rebuild the round around it. Clicking the
/// already-selected mode leaves the current round alone.
fn apply_mode(
    mode: RwSignal<Mode>,
    game: RwSignal<Game>,
    leaderboard: RwSignal<Vec<u32>>,
    next: Mode,
) {
    if mode.get_untracked() == next {
        return;
    }
    // Batched so effects never observe the new mode against the old round
    // (which would record its score into the wrong leaderboard).
    batch(|| {
        mode.set(next);
        leaderboard.set(load_leaderboard(next));
        game.update(|g| g.configure_mode(next));
    });
    save_mode(next);
}

/// Switch and persist the theme (the apply effect repaints page + canvas).
fn select_theme(theme: RwSignal<Theme>, next: Theme) {
    if theme.get_untracked() == next {
        return;
    }
    theme.set(next);
    storage_set(THEME_KEY, next.as_str());
}

/// Flip and persist the mute setting.
fn toggle_muted(muted: RwSignal<bool>) {
    let next = !muted.get_untracked();
    muted.set(next);
    save_muted(next);
}

/// Point the page CSS at `theme` via the `data-theme` attribute the
/// `:root[data-theme="…"]` blocks in `style/main.css` key off. (Midnight
/// has no such block; it is the plain `:root` defaults.)
fn apply_theme(theme: Theme) {
    let Some(element) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
    else {
        return;
    };
    let _ = element.set_attribute("data-theme", theme.as_str());
}

/// Play one enveloped oscillator tone through a lazily created
/// `AudioContext` (created on the first unmuted tone, which can only follow
/// a started round; `resume()` is requested whenever it is not running).
/// Creation happens from the timer-driven sound effect rather than the
/// starting gesture handler, so a browser may keep the context suspended
/// until a later gesture. Failures are silent: sound is decoration, never a
/// reason to break the game.
#[allow(clippy::too_many_arguments)]
fn play_tone(
    slot: &Rc<RefCell<Option<AudioContext>>>,
    muted: bool,
    start_freq: f64,
    end_freq: f64,
    delay: f64,
    dur: f64,
    kind: OscillatorType,
    volume: f64,
) {
    if muted {
        return;
    }
    let ctx = {
        let mut slot = slot.borrow_mut();
        match slot.as_ref().cloned() {
            Some(ctx) => ctx,
            None => match AudioContext::new() {
                Ok(ctx) => {
                    *slot = Some(ctx.clone());
                    ctx
                }
                Err(_) => return,
            },
        }
    };
    if ctx.state() != AudioContextState::Running {
        let _ = ctx.resume();
    }
    let start = ctx.current_time() + delay;
    let (Ok(osc), Ok(gain)) = (ctx.create_oscillator(), ctx.create_gain()) else {
        return;
    };
    osc.set_type(kind);
    let _ = osc.frequency().set_value_at_time(start_freq as f32, start);
    if end_freq > 0.0 && (end_freq - start_freq).abs() > f64::EPSILON {
        let _ = osc
            .frequency()
            .exponential_ramp_to_value_at_time(end_freq as f32, start + dur);
    }
    let _ = gain.gain().set_value_at_time(volume as f32, start);
    let _ = gain
        .gain()
        .exponential_ramp_to_value_at_time(0.001, start + dur);
    let _ = osc.connect_with_audio_node(&gain);
    let _ = gain.connect_with_audio_node(&ctx.destination());
    let _ = osc.start_with_when(start);
    let _ = osc.stop_with_when(start + dur + 0.05);
}

/// Direction of a swipe from `start` to `end` (client coordinates), or
/// `None` below the 24px threshold. The dominant axis wins; ties go vertical.
fn swipe_dir(start: (i32, i32), end: (i32, i32)) -> Option<Dir> {
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    if dx.abs() < 24 && dy.abs() < 24 {
        return None;
    }
    Some(if dx.abs() > dy.abs() {
        if dx > 0 { Dir::Right } else { Dir::Left }
    } else if dy > 0 {
        Dir::Down
    } else {
        Dir::Up
    })
}

/// A sound to play, classified from a game-snapshot transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sound {
    /// Normal food eaten at this combo multiplier.
    Eat(u32),
    /// Golden bonus eaten (score rose with no normal food eaten).
    Golden,
    Died,
    Won,
}

/// Which sounds a snapshot transition produces. A score rise is an eat —
/// golden when `foods_eaten` did not move — and entering GameOver adds the
/// death sweep or win arpeggio.
#[allow(clippy::too_many_arguments)]
fn classify_sounds(
    prev_score: u32,
    prev_foods: u32,
    prev_status: Status,
    score: u32,
    foods_eaten: u32,
    multiplier: u32,
    status: Status,
    won: bool,
) -> Vec<Sound> {
    let mut sounds = Vec::new();
    if score > prev_score {
        if foods_eaten == prev_foods {
            sounds.push(Sound::Golden);
        } else {
            sounds.push(Sound::Eat(multiplier));
        }
    }
    if status == Status::GameOver && prev_status != Status::GameOver {
        sounds.push(if won { Sound::Won } else { Sound::Died });
    }
    sounds
}

/// Play one classified sound (see `play_tone` for the mechanics).
fn play_sound(slot: &Rc<RefCell<Option<AudioContext>>>, muted: bool, sound: Sound) {
    match sound {
        Sound::Eat(multiplier) => {
            let base = 520.0 * (1.0 + (multiplier.saturating_sub(1)) as f64 * 0.12);
            play_tone(
                slot,
                muted,
                base,
                base * 1.25,
                0.0,
                0.09,
                OscillatorType::Triangle,
                0.15,
            );
        }
        Sound::Golden => {
            play_tone(
                slot,
                muted,
                880.0,
                880.0,
                0.0,
                0.12,
                OscillatorType::Triangle,
                0.18,
            );
            play_tone(
                slot,
                muted,
                1318.0,
                1318.0,
                0.09,
                0.18,
                OscillatorType::Triangle,
                0.18,
            );
        }
        Sound::Died => {
            play_tone(
                slot,
                muted,
                300.0,
                55.0,
                0.0,
                0.45,
                OscillatorType::Sawtooth,
                0.14,
            );
        }
        Sound::Won => {
            for (index, freq) in [523.0, 659.0, 784.0, 1046.0].into_iter().enumerate() {
                play_tone(
                    slot,
                    muted,
                    freq,
                    freq,
                    index as f64 * 0.12,
                    0.22,
                    OscillatorType::Triangle,
                    0.16,
                );
            }
        }
    }
}

/// Exactly-once recording of finished rounds into a mode's top 5. Pure: the
/// recording effect feeds it snapshots and persists what it returns.
#[derive(Default)]
struct ScoreRecorder {
    last_key: Option<(Mode, u32, u32)>,
}

impl ScoreRecorder {
    /// On the first GameOver snapshot of a non-zero round, returns the
    /// updated board and whether the score beats the previous top. Repeated
    /// GameOver snapshots of the same round return `None`; any non-GameOver
    /// snapshot re-arms recording for the next round. The `mode` here is the
    /// snapshot's own mode, so a score can never land on the wrong board.
    fn on_snapshot(
        &mut self,
        status: Status,
        mode: Mode,
        score: u32,
        foods_eaten: u32,
        board: &[u32],
    ) -> Option<(Vec<u32>, bool)> {
        if status != Status::GameOver {
            self.last_key = None;
            return None;
        }
        let key = (mode, score, foods_eaten);
        if score == 0 || self.last_key == Some(key) {
            return None;
        }
        self.last_key = Some(key);
        let previous_top = board.first().copied().unwrap_or(0);
        Some((insert_top5(board, score), score > previous_top))
    }
}

/// Pause when the document is hidden (tab switch, minimized window, …).
fn pause_if_hidden(game: RwSignal<Game>) {
    let hidden = web_sys::window()
        .and_then(|w| w.document())
        .is_some_and(|d| d.hidden());
    if hidden {
        game.update(Game::pause);
    }
}

fn storage_get(key: &str) -> Option<String> {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(key).ok().flatten())
}

fn storage_set(key: &str, value: &str) -> bool {
    let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) else {
        return false;
    };
    storage.set_item(key, value).is_ok()
}

fn storage_remove(key: &str) {
    let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) else {
        return;
    };
    let _ = storage.remove_item(key);
}

/// How many scores the leaderboard keeps per mode.
const LEADERBOARD_LEN: usize = 5;

fn leaderboard_key(mode: Mode) -> String {
    format!("snakers.leaderboard.{}", mode.as_str())
}

fn normalize_scores(mut scores: Vec<u32>) -> Vec<u32> {
    scores.sort_unstable_by(|a, b| b.cmp(a));
    scores.truncate(LEADERBOARD_LEN);
    scores
}

/// `scores` with `score` inserted, best first, capped at the top 5.
fn insert_top5(scores: &[u32], score: u32) -> Vec<u32> {
    let mut scores = scores.to_vec();
    scores.push(score);
    normalize_scores(scores)
}

/// Parse a stored leaderboard, keeping only a running top 5. Streaming (no
/// collect-then-sort) so a corrupt multi-megabyte stored value cannot stall
/// the tab re-sorting millions of entries on every load.
fn parse_leaderboard(raw: &str) -> Vec<u32> {
    let mut top: Vec<u32> = Vec::new();
    for part in raw.split(',') {
        let Ok(value) = part.trim().parse::<u32>() else {
            continue;
        };
        let pos = top.iter().position(|&x| value > x).unwrap_or(top.len());
        if pos < LEADERBOARD_LEN {
            top.insert(pos, value);
            top.truncate(LEADERBOARD_LEN);
        }
    }
    top
}

fn format_leaderboard(scores: &[u32]) -> String {
    scores
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn load_leaderboard(mode: Mode) -> Vec<u32> {
    storage_get(&leaderboard_key(mode))
        .map(|raw| parse_leaderboard(&raw))
        .unwrap_or_default()
}

fn save_leaderboard(mode: Mode, scores: &[u32]) -> bool {
    storage_set(&leaderboard_key(mode), &format_leaderboard(scores))
}

/// Pure core of the legacy migration. Returns `(classic board, remove the
/// legacy key, save the board)`: a positive legacy best seeds Classic (the
/// only mode that existed then); zero/junk drops the key without seeding;
/// no legacy key is a no-op.
fn migrate_legacy_value(raw: Option<&str>, classic: &[u32]) -> (Vec<u32>, bool, bool) {
    let Some(raw) = raw else {
        return (classic.to_vec(), false, false);
    };
    match raw.trim().parse::<u32>() {
        Ok(best) if best > 0 => (insert_top5(classic, best), true, true),
        _ => (classic.to_vec(), true, false),
    }
}

/// One-time upgrade from the single pre-mode best score. The legacy key is
/// removed only after any seeded board has actually been saved, so a failed
/// write cannot lose the old best.
fn migrate_legacy_best() {
    let raw = storage_get(BEST_KEY);
    let (board, remove, save) =
        migrate_legacy_value(raw.as_deref(), &load_leaderboard(Mode::Classic));
    if save {
        if save_leaderboard(Mode::Classic, &board) {
            storage_remove(BEST_KEY);
        }
    } else if remove {
        storage_remove(BEST_KEY);
    }
}

fn parse_muted(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| v == "1")
}

fn format_muted(muted: bool) -> &'static str {
    if muted { "1" } else { "0" }
}

fn load_muted() -> bool {
    parse_muted(storage_get(MUTE_KEY).as_deref())
}

fn save_muted(muted: bool) {
    storage_set(MUTE_KEY, format_muted(muted));
}

fn load_theme() -> Theme {
    storage_get(THEME_KEY)
        .map(|v| Theme::from_name(&v))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_top5_sorts_and_truncates() {
        assert_eq!(insert_top5(&[50, 10, 90], 70), vec![90, 70, 50, 10]);
        assert_eq!(insert_top5(&[5, 4, 3, 2, 1], 99), vec![99, 5, 4, 3, 2]);
        assert_eq!(insert_top5(&[5, 4, 3, 2, 1], 0), vec![5, 4, 3, 2, 1]);
    }

    #[test]
    fn leaderboard_parsing_ignores_junk() {
        assert_eq!(parse_leaderboard("30,x,10,,20"), vec![30, 20, 10]);
        assert_eq!(parse_leaderboard(""), Vec::<u32>::new());
        assert_eq!(format_leaderboard(&[30, 20]), "30,20");
        assert_eq!(
            parse_leaderboard(&format_leaderboard(&[30, 20])),
            vec![30, 20]
        );
    }

    #[test]
    fn leaderboard_parsing_handles_adversarial_values() {
        assert_eq!(parse_leaderboard(" 30 , 20 "), vec![30, 20]);
        assert_eq!(
            parse_leaderboard("-5,1.5,99999999999999999999,10"),
            vec![10]
        );
        assert_eq!(parse_leaderboard("10,10"), vec![10, 10]);
        assert_eq!(parse_leaderboard("0,0"), vec![0, 0]);
        // A giant corrupt value keeps only the top 5 (streaming parse).
        let giant = "7,".repeat(10_000);
        assert_eq!(parse_leaderboard(&giant), vec![7, 7, 7, 7, 7]);
    }

    #[test]
    fn leaderboard_keys_are_per_mode_literals() {
        assert_eq!(
            leaderboard_key(Mode::Classic),
            "snakers.leaderboard.classic"
        );
        assert_eq!(leaderboard_key(Mode::Wrap), "snakers.leaderboard.wrap");
        assert_eq!(leaderboard_key(Mode::Maze), "snakers.leaderboard.maze");
        assert_eq!(leaderboard_key(Mode::Zen), "snakers.leaderboard.zen");
    }

    #[test]
    fn recorder_records_gameover_exactly_once_despite_repeated_snapshots() {
        let mut recorder = ScoreRecorder::default();
        let board = vec![10];
        assert_eq!(
            recorder.on_snapshot(Status::Playing, Mode::Classic, 50, 3, &board),
            None
        );
        assert_eq!(
            recorder.on_snapshot(Status::GameOver, Mode::Classic, 50, 3, &board),
            Some((vec![50, 10], true))
        );
        assert_eq!(
            recorder.on_snapshot(Status::GameOver, Mode::Classic, 50, 3, &board),
            None
        );
        assert_eq!(
            recorder.on_snapshot(Status::GameOver, Mode::Classic, 50, 3, &board),
            None
        );
    }

    #[test]
    fn recorder_records_identical_score_again_in_a_later_round() {
        let mut recorder = ScoreRecorder::default();
        let (board, _) = recorder
            .on_snapshot(Status::GameOver, Mode::Classic, 50, 3, &[10])
            .unwrap();
        assert_eq!(
            recorder.on_snapshot(Status::Playing, Mode::Classic, 0, 0, &board),
            None
        );
        assert_eq!(
            recorder.on_snapshot(Status::GameOver, Mode::Classic, 50, 3, &board),
            Some((vec![50, 50, 10], false))
        );
    }

    #[test]
    fn recorder_ignores_zero_scores_and_ties_are_not_new_best() {
        let mut recorder = ScoreRecorder::default();
        assert_eq!(
            recorder.on_snapshot(Status::GameOver, Mode::Classic, 0, 0, &[]),
            None
        );
        assert_eq!(
            recorder.on_snapshot(Status::GameOver, Mode::Classic, 0, 0, &[]),
            None
        );
        // Tie with the previous top: recorded, but not a new best.
        assert_eq!(
            recorder.on_snapshot(Status::GameOver, Mode::Classic, 50, 1, &[50, 10]),
            Some((vec![50, 50, 10], false))
        );
        // First-ever score is a new best.
        let mut fresh = ScoreRecorder::default();
        assert_eq!(
            fresh.on_snapshot(Status::GameOver, Mode::Zen, 10, 1, &[]),
            Some((vec![10], true))
        );
    }

    #[test]
    fn recorder_consumes_a_below_top5_score_once() {
        let mut recorder = ScoreRecorder::default();
        let board = vec![50, 40, 30, 20, 10];
        assert_eq!(
            recorder.on_snapshot(Status::GameOver, Mode::Classic, 10, 1, &board),
            Some((board.clone(), false))
        );
        assert_eq!(
            recorder.on_snapshot(Status::GameOver, Mode::Classic, 10, 1, &board),
            None
        );
    }

    #[test]
    fn migrate_seeds_classic_and_drops_legacy_key() {
        assert_eq!(
            migrate_legacy_value(Some("120"), &[50]),
            (vec![120, 50], true, true)
        );
        assert_eq!(
            migrate_legacy_value(Some(" 42 "), &[50]),
            (vec![50, 42], true, true)
        );
    }

    #[test]
    fn migrate_zero_or_junk_drops_key_without_seeding() {
        for raw in ["0", "junk", "-5", "99999999999999999999", "42x"] {
            assert_eq!(
                migrate_legacy_value(Some(raw), &[50]),
                (vec![50], true, false),
                "{raw:?}"
            );
        }
        // No legacy key (e.g. a second run after migration): full no-op.
        assert_eq!(migrate_legacy_value(None, &[50]), (vec![50], false, false));
    }

    #[test]
    fn parse_speed_clamps_and_falls_back() {
        assert_eq!(parse_speed(Some("0")), MIN_SPEED);
        assert_eq!(parse_speed(Some("11")), MAX_SPEED);
        assert_eq!(parse_speed(Some("7")), 7);
        for raw in ["junk", "-3", "3.5", "", "99999999999999999999", " 7"] {
            assert_eq!(parse_speed(Some(raw)), DEFAULT_SPEED, "{raw:?}");
        }
        assert_eq!(parse_speed(None), DEFAULT_SPEED);
    }

    #[test]
    fn muted_round_trips_through_1_0_only() {
        assert!(parse_muted(Some("1")));
        for raw in ["0", "true", "", "2"] {
            assert!(!parse_muted(Some(raw)), "{raw:?}");
        }
        assert!(!parse_muted(None));
        assert_eq!(format_muted(true), "1");
        assert_eq!(format_muted(false), "0");
        assert!(parse_muted(Some(format_muted(true))));
        assert!(!parse_muted(Some(format_muted(false))));
    }

    #[test]
    fn swipe_direction_table() {
        assert_eq!(swipe_dir((0, 0), (0, 0)), None);
        assert_eq!(swipe_dir((0, 0), (23, 23)), None);
        assert_eq!(swipe_dir((0, 0), (24, 0)), Some(Dir::Right));
        assert_eq!(swipe_dir((0, 0), (-30, 0)), Some(Dir::Left));
        assert_eq!(swipe_dir((0, 0), (0, -30)), Some(Dir::Up));
        assert_eq!(swipe_dir((0, 0), (30, 29)), Some(Dir::Right));
        assert_eq!(swipe_dir((0, 0), (29, 30)), Some(Dir::Down));
        assert_eq!(swipe_dir((0, 0), (24, 24)), Some(Dir::Down));
    }

    #[test]
    fn sound_classification_covers_transitions() {
        assert_eq!(
            classify_sounds(0, 0, Status::Ready, 10, 1, 1, Status::Playing, false),
            vec![Sound::Eat(1)]
        );
        assert_eq!(
            classify_sounds(0, 0, Status::Ready, 50, 0, 3, Status::Playing, false),
            vec![Sound::Golden]
        );
        assert_eq!(
            classify_sounds(10, 1, Status::Playing, 10, 1, 1, Status::GameOver, false),
            vec![Sound::Died]
        );
        assert_eq!(
            classify_sounds(10, 1, Status::Playing, 20, 2, 1, Status::GameOver, true),
            vec![Sound::Eat(1), Sound::Won]
        );
        assert_eq!(
            classify_sounds(10, 1, Status::Playing, 10, 1, 1, Status::Playing, false),
            Vec::<Sound>::new()
        );
    }
}

fn parse_speed(raw: Option<&str>) -> u32 {
    raw.and_then(|v| v.parse().ok())
        .map(|v: u32| v.clamp(MIN_SPEED, MAX_SPEED))
        .unwrap_or(DEFAULT_SPEED)
}

fn load_speed() -> u32 {
    parse_speed(storage_get(SPEED_KEY).as_deref())
}

fn save_speed(speed: u32) {
    storage_set(SPEED_KEY, &speed.to_string());
}

fn load_mode() -> Mode {
    storage_get(MODE_KEY)
        .map(|v| Mode::from_name(&v))
        .unwrap_or_default()
}

fn save_mode(mode: Mode) {
    storage_set(MODE_KEY, mode.as_str());
}
