//! The Leptos app shell: layout, signals, game clock and input.

use {
    crate::{
        achievements::{Achievement, AchievementEngine, Stats},
        draw::{self, Interpolation, Particle, Theme, prune_particles},
        game::{
            CELL_PX, COLS, Dir, FRAME_MS, Game, GameConfig, MAX_SPEED, MAZE_LAYOUT_COUNT,
            MIN_SPEED, Mode, PowerKind, ROWS, Status, StepEvent, tick_ms,
        },
        settings::{
            BOARD_SIZES, ScoreRecorder, daily_mode_for_epoch_days, daily_seed_for,
            epoch_days_from_ymd, format_ymd, load_board_size, load_daily_leaderboard,
            load_leaderboard, load_mode, load_muted, load_speed, load_stats, load_theme,
            load_unlocked, migrate_legacy_best, save_board_size, save_daily_leaderboard,
            save_leaderboard, save_mode, save_muted, save_speed, save_stats, save_theme,
            save_unlocked, today_parts,
        },
    },
    leptos::{ev, html::Canvas, prelude::*},
    std::{
        cell::{Cell, RefCell},
        mem::forget,
        rc::Rc,
        time::Duration,
    },
    wasm_bindgen::{JsCast, closure::Closure},
    web_sys::{
        AudioContext, AudioContextState, HtmlInputElement, KeyboardEvent, OscillatorType,
        PointerEvent,
    },
};

#[component]
pub fn App() -> impl IntoView {
    migrate_legacy_best();
    let initial_speed = load_speed();
    let initial_mode = load_mode();
    let initial_board = load_board_size();
    let seed = js_sys::Date::now() as u64;
    let game = RwSignal::new(Game::with_config(
        GameConfig {
            cols: initial_board,
            rows: initial_board,
            mode: initial_mode,
            base_speed: initial_speed,
            maze_layout: (seed % MAZE_LAYOUT_COUNT as u64) as usize,
        },
        seed,
    ));
    // Mode and board size are derived from the game itself (`game.mode`,
    // `game.cols`) wherever the UI needs them, so there is no second copy
    // to desync; the persisted preferences are only read at startup.
    let leaderboard = RwSignal::new(load_leaderboard(initial_mode));
    let new_best = RwSignal::new(false);
    let theme = RwSignal::new(load_theme());
    let muted = RwSignal::new(load_muted());
    // `Some(date)` while a daily challenge is active; its board replaces the
    // per-mode leaderboard in the panel and in recording.
    let daily = RwSignal::new(None::<String>);
    let initial_unlocked = load_unlocked();
    let initial_stats = load_stats();
    let unlocked = RwSignal::new(initial_unlocked.clone());
    let lifetime_stats = RwSignal::new(initial_stats);
    let latest_unlock = RwSignal::new(None::<String>);
    let shake = RwSignal::new(false);
    let canvas = NodeRef::<Canvas>::new();

    // Non-signal engine state, driven synchronously from the clock's step
    // dispatch below (each tick's StepEvents fan out to sound, recording
    // and achievements).
    let recorder = Rc::new(RefCell::new(ScoreRecorder::default()));
    let achievements = Rc::new(RefCell::new(AchievementEngine::new(
        initial_stats,
        initial_unlocked,
    )));
    let audio_ctx = Rc::new(RefCell::new(None::<AudioContext>));
    let step_events = Rc::new(RefCell::new(Vec::<StepEvent>::new()));
    // Transient particle bursts; the animation loop runs while any are
    // alive or a round is playing (see `ensure_animation_loop`).
    let particles = Rc::new(RefCell::new(Vec::<Particle>::new()));
    let particle_running = Rc::new(Cell::new(false));
    let particle_frame = Rc::new(RefCell::new(None::<Closure<dyn FnMut()>>));
    let motion_query = Rc::new(RefCell::new(None::<web_sys::MediaQueryList>));
    // (last step time, tick interval in effect for the slide after it) —
    // captured by the clock at each step so mid-tick speed changes cannot
    // run interpolation backwards.
    let step_timing = Rc::new(Cell::new((js_sys::Date::now(), 0.0)));
    // The clock ticks at the game's effective speed (slider + ramp, with
    // Chili/Slow-mo applied by `Game::effective_speed`), derived as a memo.
    let effective_speed = Memo::new(move |_| game.get().effective_speed());

    // Repaint whenever the game state changes (or the theme does), sliding
    // the snake between ticks while playing; also kick the animation loop
    // whenever a round is in progress so interpolation advances smoothly.
    // While that loop is running it is the sole renderer during play, so
    // this effect skips its draw to avoid a duplicate repaint per tick.
    let particles_repaint = Rc::clone(&particles);
    let timing_repaint = Rc::clone(&step_timing);
    let particles_effect = Rc::clone(&particles);
    let running_effect = Rc::clone(&particle_running);
    let frame_effect = Rc::clone(&particle_frame);
    Effect::new(move |_| {
        let snapshot = game.get();
        let current_theme = theme.get();
        let loop_running = running_effect.get();
        if let Some(canvas) = canvas.get() {
            if !(snapshot.status == Status::Playing && loop_running) {
                let now = js_sys::Date::now();
                let particles_guard = particles_repaint.borrow();
                let interp = interpolation_for(&snapshot, timing_repaint.get(), now);
                draw::draw(
                    &canvas,
                    &snapshot,
                    current_theme,
                    &particles_guard,
                    now,
                    interp,
                );
            }
        }
        if snapshot.status == Status::Playing {
            ensure_animation_loop(
                Rc::clone(&particles_effect),
                Rc::clone(&running_effect),
                Rc::clone(&frame_effect),
                Rc::clone(&timing_repaint),
                canvas,
                game,
                theme,
            );
        }
    });

    // Keep the page colours in step with the canvas theme.
    Effect::new(move |_| {
        apply_theme(theme.get());
    });

    // Game clock: checked every FRAME_MS, stepped only once enough time has
    // elapsed for the current speed. A fixed interval plus a last-step
    // timestamp is what makes the slider possible at all: `set_interval`
    // returns no handle here, so the timer cannot be torn down and recreated
    // on a speed change.
    let ctx = TickCtx {
        audio: Rc::clone(&audio_ctx),
        motion_query: Rc::clone(&motion_query),
        recorder: Rc::clone(&recorder),
        achievements: Rc::clone(&achievements),
        particles: Rc::clone(&particles),
        particle_running: Rc::clone(&particle_running),
        particle_frame: Rc::clone(&particle_frame),
        step_timing: Rc::clone(&step_timing),
        effective_speed,
        canvas,
        game,
        theme,
        leaderboard,
        new_best,
        unlocked,
        latest_unlock,
        lifetime_stats,
        daily,
        shake,
        muted,
    };
    set_interval(
        move || {
            let now = js_sys::Date::now();
            let interval = tick_ms(ctx.effective_speed.get_untracked()) as f64;
            if now - ctx.step_timing.get().0 >= interval {
                // Reset to `now` rather than accumulating: a throttled
                // background tab must not fast-forward the snake on return.
                // Record the interval this slide will run over, so later
                // speed changes cannot run interpolation backwards.
                ctx.step_timing.set((now, interval));
                // Gate on Playing so idle screens do not repaint at tick rate,
                // and capture the tick's events for dispatch below.
                let events_slot = Rc::clone(&step_events);
                let _ = ctx.game.maybe_update(|g| {
                    if g.status == Status::Playing {
                        *events_slot.borrow_mut() = g.step();
                        true
                    } else {
                        false
                    }
                });
                let events = std::mem::take(&mut *step_events.borrow_mut());
                let snapshot = ctx.game.get_untracked();
                dispatch_tick(&ctx, &events, &snapshot, now);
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
                    apply_mode(daily, game, leaderboard, Mode::ALL[digit - 1]);
                    ev.prevent_default();
                }
                return;
            }
            match key.as_str() {
                "ArrowUp" | "w" | "W" => game.update(|g| g.turn(Dir::Up)),
                "ArrowDown" | "s" | "S" => game.update(|g| g.turn(Dir::Down)),
                "ArrowLeft" | "a" | "A" => game.update(|g| g.turn(Dir::Left)),
                "ArrowRight" | "d" | "D" => game.update(|g| g.turn(Dir::Right)),
                " " => primary_action(daily, game, leaderboard),
                "r" | "R" => restart_round(daily, game, leaderboard),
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

    let recorder_view = Rc::clone(&recorder);
    let achievements_view = Rc::clone(&achievements);
    let primary = move |_| primary_action(daily, game, leaderboard);
    let turn = move |dir: Dir| game.update(|g| g.turn(dir));

    // Swipe start point on the canvas, shared by the pointer handlers below.
    let swipe_start = Rc::new(Cell::new(None::<(i32, i32)>));
    let swipe_end = Rc::clone(&swipe_start);
    let swipe_cancel = Rc::clone(&swipe_start);

    view! {
        <main class="app">
            <header class="hud">
                <h1>"Snakers"</h1>
                <div class="scores">
                    <span class="score" aria-live="polite">"Score " {move || game.get().score}</span>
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
                    {move || {
                        (game.get().slow_ticks_left > 0).then(|| {
                            view! { <span class="fx slow">{PowerKind::SlowMo.label()}</span> }
                        })
                    }}
                    {move || {
                        (game.get().ghost_ticks_left > 0).then(|| {
                            view! { <span class="fx ghost">{PowerKind::Ghost.label()}</span> }
                        })
                    }}
                    {move || {
                        (game.get().chili_ticks_left > 0).then(|| {
                            view! { <span class="fx chili">{PowerKind::Chili.label()}</span> }
                        })
                    }}
                </div>
            </header>

            <section
                class=move || if shake.get() { "board shake" } else { "board" }
                on:animationend=move |_| shake.set(false)
            >
                <canvas
                    node_ref=canvas
                    width=move || (game.get().cols * CELL_PX).to_string()
                    height=move || (game.get().rows * CELL_PX).to_string()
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
                            if snapshot.is_won() {
                                "You win!"
                            } else if snapshot.mode == Mode::Zen {
                                "Saved"
                            } else {
                                "Game over"
                            },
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
                                class=move || if game.get().mode == m { "mode-btn active" } else { "mode-btn" }
                                aria-pressed=move || game.get().mode == m
                                on:click=move |_| apply_mode(daily, game, leaderboard, m)
                            >
                                {m.label()}
                            </button>
                        }
                    })
                    .collect_view()}
                <button
                    type="button"
                    class=move || if daily.get().is_some() { "mode-btn active" } else { "mode-btn" }
                    aria-pressed=move || daily.get().is_some()
                    on:click=move |_| activate_daily(daily, game, leaderboard)
                >
                    "Daily"
                </button>
                <button
                    type="button"
                    class="mode-btn"
                    style=move || {
                        let snapshot = game.get();
                        if snapshot.mode == Mode::Zen && snapshot.status == Status::Playing {
                            "display:block"
                        } else {
                            "display:none"
                        }
                    }
                    on:click=move |_| {
                        save_zen_score(
                            &recorder_view,
                            &achievements_view,
                            game,
                            leaderboard,
                            new_best,
                            unlocked,
                            latest_unlock,
                            lifetime_stats,
                        )
                    }
                >
                    "Save score & finish"
                </button>
            </nav>

            <section class="leaderboard" aria-label="Top scores">
                <h2>
                    {move || {
                        match daily.get() {
                            Some(date) => {
                                format!("Daily · {date} · {}", game.get().mode.label())
                            }
                            None => format!("Top scores · {}", game.get().mode.label()),
                        }
                    }}
                </h2>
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

            <section class="achievements" aria-label="Achievements">
                <h2>
                    {move || {
                        format!("Achievements · {}/{}", unlocked.get().len(), Achievement::ALL.len())
                    }}
                </h2>
                {move || {
                    latest_unlock
                        .get()
                        .and_then(|id| Achievement::by_id(&id))
                        .map(|a| view! { <p class="ach-new">{format!("Unlocked: {}", a.title)}</p> })
                }}
                <ul>
                    {Achievement::ALL
                        .iter()
                        .copied()
                        .map(|a| {
                            view! {
                                <li
                                    class=move || {
                                        if unlocked.get().contains(&a.id.to_string()) {
                                            "unlocked"
                                        } else {
                                            "locked"
                                        }
                                    }
                                >
                                    <strong>{a.title}</strong>
                                    <span class="ach-desc">{a.description}</span>
                                    <span class="ach-state">
                                        {move || {
                                            if unlocked.get().contains(&a.id.to_string()) {
                                                "✓ Unlocked"
                                            } else {
                                                "Locked"
                                            }
                                        }}
                                    </span>
                                </li>
                            }
                        })
                        .collect_view()}
                </ul>
            </section>

            <section class="leaderboard stats" aria-label="Lifetime stats">
                <h2>"Lifetime stats"</h2>
                {move || {
                    let s = lifetime_stats.get();
                    let win_rate = if s.finished == 0 {
                        "—".to_string()
                    } else {
                        format!("{:.0}%", 100.0 * f64::from(s.wins) / f64::from(s.finished))
                    };
                    view! {
                        <dl>
                            <div><dt>"Rounds finished"</dt><dd>{s.finished}</dd></div>
                            <div><dt>"Wins"</dt><dd>{format!("{} ({win_rate})", s.wins)}</dd></div>
                            <div><dt>"Foods eaten"</dt><dd>{s.total_foods}</dd></div>
                            <div><dt>"Golden eaten"</dt><dd>{s.total_golden}</dd></div>
                            <div><dt>"Best multiplier"</dt><dd>{format!("×{}", s.best_multiplier)}</dd></div>
                        </dl>
                    }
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
                        if value != game.get_untracked().base_speed {
                            save_speed(value);
                            game.update(|g| g.set_base_speed(value));
                        }
                    }
                />
                <span class="speed-value">{move || game.get().base_speed}</span>
            </label>

            <nav class="modes" aria-label="Board size">
                {BOARD_SIZES
                    .iter()
                    .copied()
                    .map(|size| {
                        view! {
                            <button
                                type="button"
                                class=move || {
                                    if game.get().cols == size {
                                        "mode-btn active"
                                    } else {
                                        "mode-btn"
                                    }
                                }
                                aria-pressed=move || game.get().cols == size
                                on:click=move |_| {
                                    apply_board_size(daily, game, leaderboard, size)
                                }
                            >
                                {format!("{size}×{size}")}
                            </button>
                        }
                    })
                    .collect_view()}
            </nav>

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

/// Switch the persisted mode and rebuild the round around it (leaving any
/// daily challenge). Clicking the already-selected mode in free play leaves
/// the current round alone.
fn apply_mode(
    daily: RwSignal<Option<String>>,
    game: RwSignal<Game>,
    leaderboard: RwSignal<Vec<u32>>,
    next: Mode,
) {
    let snapshot = game.get_untracked();
    let was_daily = daily.get_untracked().is_some();
    if snapshot.mode == next && !was_daily {
        return;
    }
    // Batched so observers never see the new mode against the old round.
    // Leaving daily rebuilds fresh at the persisted board size (the daily
    // game is fixed 20×20); in free play, configure_mode preserves size.
    if was_daily {
        let fresh = fresh_game(
            load_board_size(),
            next,
            snapshot.base_speed,
            js_sys::Date::now() as u64,
        );
        batch(|| {
            daily.set(None);
            leaderboard.set(load_leaderboard(next));
            game.set(fresh);
        });
    } else {
        batch(|| {
            leaderboard.set(load_leaderboard(next));
            game.update(|g| g.configure_mode(next));
        });
    }
    save_mode(next);
}

/// Build a fresh free-play game at a square `size` with a seed-derived
/// Maze layout.
fn fresh_game(size: i32, mode: Mode, speed: u32, seed: u64) -> Game {
    Game::with_config(
        GameConfig {
            cols: size,
            rows: size,
            mode,
            base_speed: speed,
            maze_layout: (seed % MAZE_LAYOUT_COUNT as u64) as usize,
        },
        seed,
    )
}

/// Switch the persisted square board size and rebuild the round around it
/// (leaving any daily challenge, which always plays at 20×20). Clicking the
/// current size in free play leaves the round alone.
/// Whether selecting `size` must rebuild the game: always when leaving a
/// daily challenge (which plays at a fixed size), otherwise only on change.
fn should_rebuild(current_cols: i32, size: i32, daily_active: bool) -> bool {
    daily_active || current_cols != size
}

fn apply_board_size(
    daily: RwSignal<Option<String>>,
    game: RwSignal<Game>,
    leaderboard: RwSignal<Vec<u32>>,
    size: i32,
) {
    let snapshot = game.get_untracked();
    if !should_rebuild(snapshot.cols, size, daily.get_untracked().is_some()) {
        return;
    }
    let fresh = fresh_game(
        size,
        snapshot.mode,
        snapshot.base_speed,
        js_sys::Date::now() as u64,
    );
    batch(|| {
        daily.set(None);
        leaderboard.set(load_leaderboard(snapshot.mode));
        game.set(fresh);
    });
    save_board_size(size);
}

/// Start (or restart) today's daily challenge: a seeded board whose mode
/// rotates by day, with its own per-date leaderboard. Restarting replays
/// the identical board, so attempts are comparable.
/// The daily board is always 20×20 (the same for every player that day),
/// whatever the free-play board-size preference is.
fn daily_config(mode: Mode, speed: u32, seed: u64) -> GameConfig {
    GameConfig {
        cols: COLS,
        rows: ROWS,
        mode,
        base_speed: speed,
        maze_layout: (seed % MAZE_LAYOUT_COUNT as u64) as usize,
    }
}

fn activate_daily(
    daily: RwSignal<Option<String>>,
    game: RwSignal<Game>,
    leaderboard: RwSignal<Vec<u32>>,
) {
    let (year, month0, day) = today_parts();
    let today = format_ymd(year, month0, day);
    let epoch_days = epoch_days_from_ymd(year, month0, day).max(0) as u64;
    let daily_mode = daily_mode_for_epoch_days(epoch_days);
    let seed = daily_seed_for(&today);
    let fresh = Game::with_config(
        daily_config(daily_mode, game.get_untracked().base_speed, seed),
        seed,
    );
    batch(|| {
        daily.set(Some(today.clone()));
        leaderboard.set(load_daily_leaderboard(&today));
        game.set(fresh);
    });
}

/// Space / overlay button: in a finished daily round, replay the daily
/// board from its seed; otherwise the game's primary action.
fn primary_action(
    daily: RwSignal<Option<String>>,
    game: RwSignal<Game>,
    leaderboard: RwSignal<Vec<u32>>,
) {
    if daily.get_untracked().is_some() && game.get_untracked().status == Status::GameOver {
        activate_daily(daily, game, leaderboard);
    } else {
        game.update(|g| g.primary_action());
    }
}

/// R key: restart the daily board from its seed while daily is active,
/// otherwise restart the current round.
fn restart_round(
    daily: RwSignal<Option<String>>,
    game: RwSignal<Game>,
    leaderboard: RwSignal<Vec<u32>>,
) {
    if daily.get_untracked().is_some() {
        activate_daily(daily, game, leaderboard);
    } else {
        game.update(Game::restart);
    }
}

/// Switch and persist the theme (the apply effect repaints page + canvas).
fn select_theme(theme: RwSignal<Theme>, next: Theme) {
    if theme.get_untracked() == next {
        return;
    }
    theme.set(next);
    save_theme(next);
}

/// Flip and persist the mute setting.
fn toggle_muted(muted: RwSignal<bool>) {
    let next = !muted.get_untracked();
    muted.set(next);
    save_muted(next);
}

/// Point the page CSS at `theme` by writing its palette as custom
/// properties on the root element — the single source of truth, so page
/// and canvas colours cannot drift. (The `:root` defaults in
/// `style/main.css` are Midnight, for first paint before this runs.)
fn apply_theme(theme: Theme) {
    let Some(element) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
    else {
        return;
    };
    let _ = element.set_attribute("style", &theme.palette().css_vars());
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

/// Spawn burst particles for this tick's events at the (post-move) head.
fn spawn_burst_particles(
    particles: &Rc<RefCell<Vec<Particle>>>,
    motion_query: &Rc<RefCell<Option<web_sys::MediaQueryList>>>,
    snapshot: &Game,
    theme: Theme,
    events: &[StepEvent],
    now_ms: f64,
) {
    if reduced_motion(motion_query) {
        return;
    }
    let Some(head) = snapshot.snake.front() else {
        return;
    };
    let cx = f64::from(head.x * CELL_PX) + f64::from(CELL_PX) / 2.0;
    let cy = f64::from(head.y * CELL_PX) + f64::from(CELL_PX) / 2.0;
    let palette = theme.palette();
    let mut spawned = Vec::new();
    for event in events {
        match event {
            StepEvent::AteFood { .. } => {
                spawned.extend(Particle::burst(cx, cy, palette.food, 8, now_ms));
            }
            StepEvent::AteBonus { .. } => {
                spawned.extend(Particle::burst(cx, cy, palette.golden, 14, now_ms));
            }
            StepEvent::Died => {
                spawned.extend(Particle::burst(cx, cy, palette.snake_head, 26, now_ms));
            }
            StepEvent::Won => {
                spawned.extend(Particle::burst(cx, cy, palette.golden, 20, now_ms));
                let fx = f64::from(snapshot.food.x * CELL_PX) + f64::from(CELL_PX) / 2.0;
                let fy = f64::from(snapshot.food.y * CELL_PX) + f64::from(CELL_PX) / 2.0;
                spawned.extend(Particle::burst(fx, fy, palette.food, 10, now_ms));
            }
            StepEvent::PowerUpCollected { kind } => {
                spawned.extend(Particle::burst(
                    cx,
                    cy,
                    palette.powerup_color(*kind),
                    12,
                    now_ms,
                ));
            }
            StepEvent::Teleported { .. } => {
                spawned.extend(Particle::burst(cx, cy, palette.portal, 10, now_ms));
            }
            StepEvent::BonusExpired | StepEvent::PowerUpExpired => {}
        }
    }
    particles.borrow_mut().extend(spawned);
}

/// Fraction of the current tick elapsed at `now_ms`, clamped to 0..=1 (a
/// non-positive interval counts as complete).
fn tick_progress(now_ms: f64, last_step_ms: f64, interval_ms: f64) -> f64 {
    if interval_ms <= 0.0 {
        return 1.0;
    }
    ((now_ms - last_step_ms) / interval_ms).clamp(0.0, 1.0)
}

/// Interpolation to draw with at `now_ms`: only while playing (Ready,
/// paused and finished rounds draw at their logical cells). The interval
/// is the one captured when the last step began, so mid-tick speed changes
/// cannot run it backwards.
fn interpolation_for<'a>(
    snapshot: &'a Game,
    step_timing: (f64, f64),
    now_ms: f64,
) -> Option<Interpolation<'a>> {
    if snapshot.status != Status::Playing {
        return None;
    }
    Some(Interpolation {
        prev: &snapshot.prev_snake,
        progress: tick_progress(now_ms, step_timing.0, step_timing.1),
    })
}

/// Whether the user prefers reduced motion (particles are skipped then;
/// the death shake is disabled in CSS under the same preference). The
/// `MediaQueryList` is created once and cached in `cache` (reading its
/// `matches` stays live), so this is not a fresh JS object per eat.
fn reduced_motion(cache: &Rc<RefCell<Option<web_sys::MediaQueryList>>>) -> bool {
    let mut slot = cache.borrow_mut();
    if slot.is_none() {
        *slot = web_sys::window().and_then(|w| {
            w.match_media("(prefers-reduced-motion: reduce)")
                .ok()
                .flatten()
        });
    }
    slot.as_ref().is_some_and(|m| m.matches())
}

/// Finish a Zen round early, recording its score on the Zen leaderboard
/// (without it, Zen scores only record on a full-board win).
#[allow(clippy::too_many_arguments)]
fn save_zen_score(
    recorder: &Rc<RefCell<ScoreRecorder>>,
    achievements: &Rc<RefCell<AchievementEngine>>,
    game: RwSignal<Game>,
    leaderboard: RwSignal<Vec<u32>>,
    new_best: RwSignal<bool>,
    unlocked: RwSignal<Vec<String>>,
    latest_unlock: RwSignal<Option<String>>,
    lifetime_stats: RwSignal<Stats>,
) {
    let snapshot = game.get_untracked();
    if snapshot.mode != Mode::Zen || snapshot.status == Status::GameOver {
        return;
    }
    let board = leaderboard.get_untracked();
    if let Some((updated, is_best)) = recorder.borrow_mut().record_round(
        snapshot.mode,
        snapshot.score,
        snapshot.foods_eaten,
        &board,
    ) {
        save_leaderboard(Mode::Zen, &updated);
        leaderboard.set(updated);
        new_best.set(is_best);
    }
    // A manual save is a finished round for lifetime stats (not a win).
    let newly = achievements
        .borrow_mut()
        .on_events(&[StepEvent::Died], Mode::Zen);
    let (stats, unlocked_now) = {
        let engine = achievements.borrow();
        (engine.stats, engine.unlocked.clone())
    };
    save_stats(&stats);
    lifetime_stats.set(stats);
    if !newly.is_empty() {
        save_unlocked(&unlocked_now);
        unlocked.set(unlocked_now);
        latest_unlock.set(newly.last().map(|a| a.id.to_string()));
    }
    game.update(Game::finish);
}

/// Run the animation loop (requestAnimationFrame) while particles are
/// alive or a round is playing (for interpolated movement); a no-op while
/// it is already running. The frame callback lives in `frame` for the
/// app's lifetime, replaced only when a new loop starts after the
/// previous one drained.
fn ensure_animation_loop(
    particles: Rc<RefCell<Vec<Particle>>>,
    running: Rc<Cell<bool>>,
    frame: Rc<RefCell<Option<Closure<dyn FnMut()>>>>,
    step_timing: Rc<Cell<(f64, f64)>>,
    canvas: NodeRef<Canvas>,
    game: RwSignal<Game>,
    theme: RwSignal<Theme>,
) {
    if running.get() {
        return;
    }
    running.set(true);
    let frame_inner = Rc::clone(&frame);
    let particles_inner = Rc::clone(&particles);
    let running_inner = Rc::clone(&running);
    let timing_inner = Rc::clone(&step_timing);
    let closure = Closure::new(move || {
        let now = js_sys::Date::now();
        let playing = game.with_untracked(|g| g.status == Status::Playing);
        {
            let mut particles = particles_inner.borrow_mut();
            prune_particles(&mut particles, now);
            if particles.is_empty() && !playing {
                running_inner.set(false);
                return;
            }
            if let Some(canvas) = canvas.get() {
                let timing = timing_inner.get();
                game.with_untracked(|g| {
                    let interp = interpolation_for(g, timing, now);
                    draw::draw(&canvas, g, theme.get_untracked(), &particles, now, interp);
                });
            }
        }
        if let Some(frame) = &*frame_inner.borrow() {
            if let Some(window) = web_sys::window() {
                if window
                    .request_animation_frame(frame.as_ref().unchecked_ref())
                    .is_err()
                {
                    running_inner.set(false);
                }
            }
        }
    });
    *frame.borrow_mut() = Some(closure);
    if let Some(frame) = &*frame.borrow() {
        if let Some(window) = web_sys::window() {
            if window
                .request_animation_frame(frame.as_ref().unchecked_ref())
                .is_err()
            {
                running.set(false);
            }
        }
    }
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

/// A sound to play, classified from a tick's step events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sound {
    /// Normal food eaten at this combo multiplier.
    Eat(u32),
    /// Golden bonus eaten.
    Golden,
    /// Power-up collected.
    PowerUp,
    /// Portal traversed.
    Portal,
    Died,
    Won,
}

/// Which sounds a tick's events produce, in order (an eat and the win it
/// completes both sound).
fn sounds_for_events(events: &[StepEvent]) -> Vec<Sound> {
    events
        .iter()
        .filter_map(|event| match event {
            StepEvent::AteFood { multiplier, .. } => Some(Sound::Eat(*multiplier)),
            StepEvent::AteBonus { .. } => Some(Sound::Golden),
            StepEvent::PowerUpCollected { .. } => Some(Sound::PowerUp),
            StepEvent::Teleported { .. } => Some(Sound::Portal),
            StepEvent::Died => Some(Sound::Died),
            StepEvent::Won => Some(Sound::Won),
            StepEvent::BonusExpired | StepEvent::PowerUpExpired => None,
        })
        .collect()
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
        Sound::PowerUp => {
            play_tone(
                slot,
                muted,
                660.0,
                660.0,
                0.0,
                0.10,
                OscillatorType::Triangle,
                0.16,
            );
            play_tone(
                slot,
                muted,
                990.0,
                990.0,
                0.08,
                0.16,
                OscillatorType::Triangle,
                0.16,
            );
        }
        Sound::Portal => {
            play_tone(
                slot,
                muted,
                300.0,
                900.0,
                0.0,
                0.18,
                OscillatorType::Sine,
                0.15,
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

/// Everything tick dispatch needs, assembled once from the component's
/// signals and engine state. Signals are `Copy`; the `Rc`s are clones
/// sharing the same underlying state.
struct TickCtx {
    audio: Rc<RefCell<Option<AudioContext>>>,
    motion_query: Rc<RefCell<Option<web_sys::MediaQueryList>>>,
    recorder: Rc<RefCell<ScoreRecorder>>,
    achievements: Rc<RefCell<AchievementEngine>>,
    particles: Rc<RefCell<Vec<Particle>>>,
    particle_running: Rc<Cell<bool>>,
    particle_frame: Rc<RefCell<Option<Closure<dyn FnMut()>>>>,
    step_timing: Rc<Cell<(f64, f64)>>,
    effective_speed: Memo<u32>,
    canvas: NodeRef<Canvas>,
    game: RwSignal<Game>,
    theme: RwSignal<Theme>,
    leaderboard: RwSignal<Vec<u32>>,
    new_best: RwSignal<bool>,
    unlocked: RwSignal<Vec<String>>,
    latest_unlock: RwSignal<Option<String>>,
    lifetime_stats: RwSignal<Stats>,
    daily: RwSignal<Option<String>>,
    shake: RwSignal<bool>,
    muted: RwSignal<bool>,
}

/// Whether a tick's events should spawn particles (every event kind that
/// happens at the snake, except silent expiries).
fn burst_worthy(events: &[StepEvent]) -> bool {
    events
        .iter()
        .any(|e| !matches!(e, StepEvent::BonusExpired | StepEvent::PowerUpExpired))
}

/// Fan one tick's events out to sound, particles, achievements and
/// recording. Runs synchronously in the clock after each step; `snapshot`
/// is the post-step game. Recording fires only on the ended tick, so it
/// cannot double-fire; `begin_round` re-arms it on ordinary playing ticks.
fn dispatch_tick(ctx: &TickCtx, events: &[StepEvent], snapshot: &Game, now: f64) {
    let is_muted = ctx.muted.get_untracked();
    for sound in sounds_for_events(events) {
        play_sound(&ctx.audio, is_muted, sound);
    }
    if burst_worthy(events) {
        spawn_burst_particles(
            &ctx.particles,
            &ctx.motion_query,
            snapshot,
            ctx.theme.get_untracked(),
            events,
            now,
        );
        ensure_animation_loop(
            Rc::clone(&ctx.particles),
            Rc::clone(&ctx.particle_running),
            Rc::clone(&ctx.particle_frame),
            Rc::clone(&ctx.step_timing),
            ctx.canvas,
            ctx.game,
            ctx.theme,
        );
    }
    // Achievements fold stat-changing event batches into lifetime stats;
    // persistence only happens when something actually changed.
    if events.iter().any(|e| {
        !matches!(
            e,
            StepEvent::BonusExpired | StepEvent::PowerUpExpired | StepEvent::Teleported { .. }
        )
    }) {
        let before = ctx.achievements.borrow().stats;
        let newly = ctx
            .achievements
            .borrow_mut()
            .on_events(events, snapshot.mode);
        let (stats, unlocked_now) = {
            let engine = ctx.achievements.borrow();
            (engine.stats, engine.unlocked.clone())
        };
        if stats != before {
            save_stats(&stats);
            ctx.lifetime_stats.set(stats);
        }
        if !newly.is_empty() {
            save_unlocked(&unlocked_now);
            ctx.unlocked.set(unlocked_now);
            ctx.latest_unlock
                .set(newly.last().map(|a| a.id.to_string()));
        }
    }
    let ended = events
        .iter()
        .any(|e| matches!(e, StepEvent::Died | StepEvent::Won));
    if ended {
        let daily_date = ctx.daily.get_untracked();
        let board = match &daily_date {
            Some(date) => load_daily_leaderboard(date),
            None => ctx.leaderboard.get_untracked(),
        };
        let recorded = ctx.recorder.borrow_mut().record_round(
            snapshot.mode,
            snapshot.score,
            snapshot.foods_eaten,
            &board,
        );
        match recorded {
            Some((updated, is_best)) => {
                match &daily_date {
                    Some(date) => {
                        save_daily_leaderboard(date, &updated);
                    }
                    None => {
                        save_leaderboard(snapshot.mode, &updated);
                    }
                }
                ctx.leaderboard.set(updated);
                ctx.new_best.set(is_best);
            }
            None => ctx.new_best.set(false),
        }
        if events.iter().any(|e| matches!(e, StepEvent::Died)) {
            ctx.shake.set(true);
        }
    } else if snapshot.status == Status::Playing {
        // Re-arm the recorder and clear any stale new-best flag. (Idle
        // GameOver ticks skip this so the flag survives its overlay.)
        ctx.recorder.borrow_mut().begin_round();
        if ctx.new_best.get_untracked() {
            ctx.new_best.set(false);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn sounds_for_events_maps_each_event_kind() {
        assert_eq!(sounds_for_events(&[]), Vec::<Sound>::new());
        assert_eq!(
            sounds_for_events(&[StepEvent::AteFood {
                points: 10,
                multiplier: 2
            }]),
            vec![Sound::Eat(2)]
        );
        assert_eq!(
            sounds_for_events(&[StepEvent::AteBonus {
                points: 250,
                multiplier: 5
            }]),
            vec![Sound::Golden]
        );
        assert_eq!(
            sounds_for_events(&[StepEvent::BonusExpired]),
            Vec::<Sound>::new()
        );
        assert_eq!(
            sounds_for_events(&[StepEvent::PowerUpCollected {
                kind: PowerKind::Chili
            }]),
            vec![Sound::PowerUp]
        );
        assert_eq!(
            sounds_for_events(&[StepEvent::Teleported {
                from: crate::game::Pos { x: 1, y: 1 },
                to: crate::game::Pos { x: 5, y: 5 }
            }]),
            vec![Sound::Portal]
        );
        assert_eq!(sounds_for_events(&[StepEvent::Died]), vec![Sound::Died]);
        assert_eq!(
            sounds_for_events(&[
                StepEvent::AteFood {
                    points: 10,
                    multiplier: 1
                },
                StepEvent::Won
            ]),
            vec![Sound::Eat(1), Sound::Won]
        );
    }

    #[test]
    fn burst_worthy_only_for_live_events() {
        assert!(!burst_worthy(&[]));
        assert!(!burst_worthy(&[StepEvent::BonusExpired]));
        assert!(!burst_worthy(&[StepEvent::PowerUpExpired]));
        assert!(burst_worthy(&[StepEvent::Teleported {
            from: crate::game::Pos { x: 1, y: 1 },
            to: crate::game::Pos { x: 5, y: 5 }
        }]));
        assert!(burst_worthy(&[StepEvent::PowerUpCollected {
            kind: PowerKind::Ghost
        }]));
    }

    #[test]
    fn should_rebuild_covers_daily_exit_and_size_change() {
        assert!(!should_rebuild(20, 20, false));
        assert!(should_rebuild(20, 30, false));
        assert!(should_rebuild(20, 20, true));
        assert!(should_rebuild(30, 30, true));
    }

    #[test]
    fn daily_config_is_always_twenty_by_twenty() {
        let config = daily_config(Mode::Maze, 7, 12_346);
        assert_eq!(config.cols, 20);
        assert_eq!(config.rows, 20);
        assert_eq!(config.mode, Mode::Maze);
        assert_eq!(config.base_speed, 7);
        assert_eq!(config.maze_layout, 1);
    }

    #[test]
    fn interpolation_for_gates_on_playing_and_uses_stored_interval() {
        let mut game = Game::with_config(GameConfig::default(), 1);
        game.prev_snake = vec![crate::game::Pos { x: 4, y: 4 }];
        assert!(interpolation_for(&game, (1_000.0, 160.0), 1_080.0).is_none());
        game.status = Status::Playing;
        let interp = interpolation_for(&game, (1_000.0, 160.0), 1_080.0).unwrap();
        assert_eq!(interp.progress, 0.5);
        assert_eq!(interp.prev, [crate::game::Pos { x: 4, y: 4 }]);
        game.status = Status::Paused;
        assert!(interpolation_for(&game, (1_000.0, 160.0), 1_080.0).is_none());
        game.status = Status::GameOver;
        assert!(interpolation_for(&game, (1_000.0, 160.0), 1_080.0).is_none());
    }

    #[test]
    fn tick_progress_clamps_to_the_tick_interval() {
        assert_eq!(tick_progress(1_000.0, 1_000.0, 200.0), 0.0);
        assert_eq!(tick_progress(1_100.0, 1_000.0, 200.0), 0.5);
        assert_eq!(tick_progress(1_200.0, 1_000.0, 200.0), 1.0);
        assert_eq!(tick_progress(1_500.0, 1_000.0, 200.0), 1.0);
        assert_eq!(tick_progress(900.0, 1_000.0, 200.0), 0.0);
        assert_eq!(tick_progress(1_000.0, 1_000.0, 0.0), 1.0);
    }
}
