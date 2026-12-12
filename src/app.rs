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
            load_leaderboard, load_mode, load_muted, load_pad_mode, load_speed, load_stats,
            load_theme, load_unlocked, migrate_legacy_best, save_board_size,
            save_daily_leaderboard, save_leaderboard, save_mode, save_muted, save_pad_mode,
            save_speed, save_stats, save_theme, save_unlocked, today_parts,
        },
    },
    leptos::{
        ev,
        html::{Button, Canvas, Div},
        prelude::*,
    },
    std::{
        cell::{Cell, RefCell},
        rc::Rc,
        time::Duration,
    },
    wasm_bindgen::{JsCast, closure::Closure},
    web_sys::{
        AudioContext, AudioContextState, Element, HtmlInputElement, KeyboardEvent, OscillatorType,
        PointerEvent,
    },
};

/// Which on-screen steering aid is shown under the board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PadMode {
    #[default]
    Off,
    Dpad,
    Stick,
}

impl PadMode {
    /// Every choice, in selector order.
    const ALL: [PadMode; 3] = [PadMode::Dpad, PadMode::Stick, PadMode::Off];

    /// Stable name used for persistence.
    fn as_str(self) -> &'static str {
        match self {
            PadMode::Off => "off",
            PadMode::Dpad => "dpad",
            PadMode::Stick => "stick",
        }
    }

    /// Inverse of [`PadMode::as_str`]; unknown names fall back to Off.
    fn from_name(name: &str) -> Self {
        match name {
            "dpad" => PadMode::Dpad,
            "stick" => PadMode::Stick,
            _ => PadMode::Off,
        }
    }

    /// Short label for the selector.
    fn label(self) -> &'static str {
        match self {
            PadMode::Off => "Off",
            PadMode::Dpad => "D-pad",
            PadMode::Stick => "Stick",
        }
    }
}

/// Shared button styling minus the sizing/spacing/motion a few controls
/// override (was part of the global `button` rule). Deliberately free of
/// padding/min-height/font utilities: Tailwind orders same-property
/// utilities in the stylesheet, so a restated size in a `btn()` extra
/// would silently lose. Controls with different sizing use `btn_bare`.
const BTN_CORE: &str = "cursor-pointer touch-manipulation border border-line bg-panel text-ink [-webkit-tap-highlight-color:transparent] hover:border-accent disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent";

/// Pressed-state styling for toggle buttons (`aria-pressed="true"`).
const TOGGLE: &str =
    "aria-pressed:border-accent aria-pressed:font-semibold aria-pressed:text-accent";

/// D-pad button extras (sizing/spacing/press differ from the defaults).
const DPAD_BTN: &str = "min-h-0 rounded-[14px] p-0 text-[1.2rem] leading-none touch-manipulation active:scale-[0.94] active:border-accent active:text-accent motion-reduce:active:scale-100";

/// Board box: square, sized by the viewport (`svh` keeps the canvas stable
/// while the mobile address bar animates), capped on desktop, and taking the
/// height in the landscape split view. The 24rem reserve is the HUD, pad,
/// buttons and hint in portrait.
const BOARD: &str = "relative aspect-square w-[min(100%,480px,max(240px,calc(100svh_-_24rem)))] handheld-landscape:w-[min(52vw,440px,max(200px,calc(100svh_-_6rem)))] motion-reduce:animate-none";

/// Side-panel card (leaderboard, achievements, stats).
const PANEL: &str = "w-full max-w-[480px] rounded-xl border border-line bg-panel px-4 py-3";

/// Uppercase heading inside a panel.
const PANEL_TITLE: &str =
    "mt-0 mb-2 text-[0.85rem] font-bold tracking-[0.06em] uppercase text-muted";

/// Default button: core + standard sizing/spacing/press motion + extras.
/// The extra classes are literals at the call site (or in a const above),
/// so Tailwind's scanner still sees them.
fn btn(extra: &str) -> String {
    format!(
        "min-h-11 rounded-[10px] px-[1.2rem] py-[0.6rem] active:translate-y-px motion-reduce:active:translate-y-0 {BTN_CORE} {extra}"
    )
}

/// Core-only button for controls that set their own sizing/spacing/motion
/// (pad selector, D-pad) - see `BTN_CORE`.
fn btn_bare(extra: &str) -> String {
    format!("{BTN_CORE} {extra}")
}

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
    // On-screen steering aid: the player's last explicit choice wins,
    // otherwise the D-pad is offered only when the primary pointer is coarse
    // (typically a touchscreen).
    let coarse_pointer = {
        let cache = RefCell::new(None::<web_sys::MediaQueryList>);
        media_matches(&cache, "(pointer: coarse)")
    };
    let pad_mode = RwSignal::new(initial_pad_mode(load_pad_mode().as_deref(), coarse_pointer));
    // Board gesture state: at most one tracked pointer. `SwipeTrack` decides
    // when travel is intentional and re-anchors after each recognized
    // direction, so one long drag can chain turns; each direction then goes
    // through the same validated turn queue as the keyboard.
    let swipe = Rc::new(RefCell::new(SwipeTrack::default()));
    // Joystick gesture state plus the knob offset it renders. Signals (not
    // `Rc<RefCell<_>>`) because reactive view closures must be `Send`.
    let stick = RwSignal::new(Joystick::default());
    let knob = RwSignal::new((0.0f64, 0.0f64));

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
    // Screen-reader status line. A memo, not a plain closure: it only
    // notifies the live region when the text actually changes, so a playing
    // round is not re-announced on every tick. `with` avoids cloning the
    // whole game snapshot just to read a few fields.
    let status_text = Memo::new(move |_| {
        game.with(|g| status_announcement(g.status, g.is_won(), g.mode == Mode::Zen, g.score))
    });
    // Zen "Save score & finish" visibility: memoised so the button class
    // only recomputes when the bool flips, not on every game tick. Opening
    // the menu pauses the round, so Paused counts as in progress here.
    let zen_save_visible = Memo::new(move |_| {
        game.with(|g| g.mode == Mode::Zen && matches!(g.status, Status::Playing | Status::Paused))
    });
    let zen_save_on = btn("block");
    let zen_save_off = btn("hidden");

    // Hamburger menu: a drawer holding the secondary panels and settings, so
    // the play screen stays one board plus its controls. Opening it pauses a
    // running round; Escape, the backdrop and the close button all close it
    // and return focus to the toggle.
    let menu_open = RwSignal::new(false);
    let menu_button = NodeRef::<Button>::new();
    let menu_close = NodeRef::<Button>::new();
    let close_menu = move || {
        menu_open.set(false);
        if let Some(button) = menu_button.get() {
            let _ = button.focus();
        }
    };
    let toggle_menu = move || {
        if menu_open.get_untracked() {
            close_menu();
        } else {
            // Browsing settings mid-round must not cost the round.
            game.update(Game::pause);
            menu_open.set(true);
        }
    };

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
                paint_board(
                    &canvas,
                    &snapshot,
                    current_theme,
                    &particles_repaint,
                    &timing_repaint,
                    js_sys::Date::now(),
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

    // Move focus into the drawer when it opens (the close button is its
    // first focusable element), so keyboard and screen-reader users land
    // inside the dialog instead of behind the backdrop.
    Effect::new(move |_| {
        if menu_open.get() && let Some(button) = menu_close.get() {
            let _ = button.focus();
        }
    });

    // Game clock: checked every FRAME_MS, stepped only once enough time has
    // elapsed for the current speed. The interval is deliberately never
    // recreated on a speed change (the last-step timestamp gate handles
    // that); its handle is kept only so it can be cleared on unmount.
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
    let clock = set_interval_with_handle(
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
    if let Ok(clock) = clock {
        on_cleanup(move || clock.clear());
    }

    // Keyboard controls. The listener is removed if the component is ever
    // unmounted (the app is the root today, so it normally lives as long as
    // the page).
    let key_listener = window_event_listener(
        ev::keydown,
        move |ev: KeyboardEvent| {
            // Leave browser/OS shortcuts (reload, select-all, ...) alone.
            if ev.ctrl_key() || ev.meta_key() || ev.alt_key() {
                return;
            }
            let key = ev.key();
            // The focused control keeps its own keys (typing, slider
            // arrows); everything else still steers the game.
            if target_owns_key(ev.target(), &key) {
                return;
            }
            if let Ok(digit) = key.parse::<usize>() {
                if (1..=Mode::ALL.len()).contains(&digit) {
                    apply_mode(daily, game, leaderboard, Mode::ALL[digit - 1]);
                    ev.prevent_default();
                }
                return;
            }
            match key.as_str() {
                "ArrowUp" | "w" | "W" => game.update(|g| {
                    g.turn(Dir::Up);
                }),
                "ArrowDown" | "s" | "S" => game.update(|g| {
                    g.turn(Dir::Down);
                }),
                "ArrowLeft" | "a" | "A" => game.update(|g| {
                    g.turn(Dir::Left);
                }),
                "ArrowRight" | "d" | "D" => game.update(|g| {
                    g.turn(Dir::Right);
                }),
                " " => {
                    // A focused button already activates on Space; acting
                    // here too would toggle the game twice (start, pause).
                    if is_button_target(ev.target()) {
                        return;
                    }
                    primary_action(daily, game, leaderboard)
                }
                "r" | "R" => restart_round(daily, game, leaderboard),
                "m" | "M" => toggle_muted(muted),
                "Escape" => {
                    if menu_open.get_untracked() {
                        close_menu();
                    }
                    return;
                }
                _ => return,
            }
            ev.prevent_default();
        },
    );
    on_cleanup(move || key_listener.remove());

    // Pause when the tab is hidden or the window loses focus, so a round is
    // never lost unattended.
    let hidden_listener = window_event_listener(ev::visibilitychange, move |_| {
        pause_if_hidden(game);
    });
    on_cleanup(move || hidden_listener.remove());
    let swipe_blur = Rc::clone(&swipe);
    let blur_listener = window_event_listener(ev::blur, move |_| {
        game.update(Game::pause);
        // A drag interrupted by focus loss never delivers its pointerup, so
        // drop the gestures rather than leaving them stuck.
        swipe_blur.borrow_mut().cancel();
        stick.update(Joystick::cancel);
        knob.set((0.0, 0.0));
    });
    on_cleanup(move || blur_listener.remove());

    // Repaint when the viewport changes (rotation, address bar collapsing,
    // window resize): `draw` re-derives the backing store from the canvas's
    // CSS size, which is exactly what changed. The game state is untouched,
    // so a resize never restarts or resets the round.
    let resize_particles = Rc::clone(&particles);
    let resize_timing = Rc::clone(&step_timing);
    let resize_running = Rc::clone(&particle_running);
    let last_canvas_size = Rc::new(Cell::new((0, 0)));
    let resize_size = Rc::clone(&last_canvas_size);
    let resize_listener = window_event_listener(ev::resize, move |_| {
        // While the animation loop runs it already repaints every frame at
        // the new size. An unchanged canvas size means only the page height
        // moved (the mobile address bar), so there is nothing to redraw.
        if resize_running.get() {
            return;
        }
        let Some(canvas) = canvas.get() else {
            return;
        };
        let size = (canvas.client_width(), canvas.client_height());
        if size == resize_size.get() {
            return;
        }
        resize_size.set(size);
        let snapshot = game.get_untracked();
        paint_board(
            &canvas,
            &snapshot,
            theme.get_untracked(),
            &resize_particles,
            &resize_timing,
            js_sys::Date::now(),
        );
    });
    on_cleanup(move || resize_listener.remove());

    let recorder_view = Rc::clone(&recorder);
    let achievements_view = Rc::clone(&achievements);
    let primary = move |_| primary_action(daily, game, leaderboard);
    let turn = move |dir: Dir| {
        game.update(|g| {
            g.turn(dir);
        });
    };
    let restart = move |_| restart_round(daily, game, leaderboard);
    let set_pad = move |mode: PadMode| {
        if pad_mode.get_untracked() == mode {
            return;
        }
        pad_mode.set(mode);
        save_pad_mode(mode.as_str());
    };
    // The pad stays live while paused (a queued turn applies on resume,
    // exactly like the keyboard) and is only dead once the round is over.
    let pad_disabled = move || game.get().status == Status::GameOver;
    let stick_base = NodeRef::<Div>::new();

    let swipe_move = Rc::clone(&swipe);
    let swipe_end = Rc::clone(&swipe);
    let swipe_cancel = Rc::clone(&swipe);
    let swipe_lost = Rc::clone(&swipe);

    view! {
        <main class="flex w-full max-w-[560px] flex-col items-center gap-[clamp(0.5rem,1.5vmin,1rem)] pt-[max(clamp(0.5rem,2vmin,1.5rem),env(safe-area-inset-top))] pr-[max(clamp(0.5rem,2vmin,1.5rem),env(safe-area-inset-right))] pb-[max(clamp(0.5rem,2vmin,1.5rem),env(safe-area-inset-bottom))] pl-[max(clamp(0.5rem,2vmin,1.5rem),env(safe-area-inset-left))] handheld-landscape:w-[min(100%,960px)] handheld-landscape:max-w-none handheld-landscape:gap-[0.35rem] handheld-landscape:pt-[max(0.35rem,env(safe-area-inset-top))] handheld-landscape:pb-[max(0.35rem,env(safe-area-inset-bottom))]">
            <header class="flex w-full flex-wrap items-center justify-between gap-x-4 gap-y-1">
                <h1 class="m-0 text-base font-bold uppercase tracking-[0.08em] text-accent sm:text-lg md:text-xl lg:text-2xl handheld-landscape:text-base">"Snakers"</h1>
                <div class="flex flex-wrap gap-x-[0.9rem] gap-y-[0.35rem] text-[0.8rem] text-muted tabular-nums sm:text-[0.9rem] md:text-base lg:text-lg">
                    <span class="font-semibold text-ink" aria-live="polite">"Score " {move || game.get().score}</span>
                    <span>
                        "Best "
                        {move || leaderboard.get().first().copied().unwrap_or(0)}
                    </span>
                    {move || {
                        let snapshot = game.get();
                        (snapshot.combo >= 2).then(|| {
                            view! {
                                <span class="font-bold text-gold">
                                    {format!("Combo ×{}", snapshot.multiplier())}
                                </span>
                            }
                        })
                    }}
                    {move || {
                        (game.get().slow_ticks_left > 0).then(|| {
                            view! { <span class="font-bold text-accent">{PowerKind::SlowMo.label()}</span> }
                        })
                    }}
                    {move || {
                        (game.get().ghost_ticks_left > 0).then(|| {
                            view! { <span class="font-bold text-ink">{PowerKind::Ghost.label()}</span> }
                        })
                    }}
                    {move || {
                        (game.get().chili_ticks_left > 0).then(|| {
                            view! { <span class="font-bold text-gold">{PowerKind::Chili.label()}</span> }
                        })
                    }}
                </div>
                <button
                    node_ref=menu_button
                    type="button"
                    class={btn("min-h-11 min-w-11 px-3 py-0 text-lg leading-none")}
                    aria-label="Game menu"
                    aria-controls="menu-panel"
                    aria-expanded=move || if menu_open.get() { "true" } else { "false" }
                    on:click=move |_| toggle_menu()
                >
                    "☰"
                </button>
            </header>

            <div class="flex w-full flex-col items-center gap-[clamp(0.5rem,1.5vmin,0.9rem)] handheld-landscape:flex-row handheld-landscape:items-center handheld-landscape:justify-center handheld-landscape:gap-[clamp(0.75rem,3vw,2rem)]">
                <section
                    class=move || {
                        if shake.get() {
                            format!("{BOARD} animate-shake")
                        } else {
                            BOARD.to_string()
                        }
                    }
                    on:animationend=move |_| shake.set(false)
                >
                    // No reactive `width`/`height` attributes: they would
                    // rewrite the canvas backing store on every game change
                    // and fight `draw`, which derives it from the CSS size.
                    <canvas
                        node_ref=canvas
                        class="block h-full w-full cursor-grab touch-none select-none rounded-xl border border-line bg-page shadow-[0_10px_30px_rgb(0_0_0/0.35)] [-webkit-touch-callout:none] [-webkit-user-select:none] active:cursor-grabbing"
                        role="img"
                        aria-label="Snake board"
                        on:pointerdown=move |ev: PointerEvent| {
                            // Only the primary button/finger steers, and a
                            // second finger during a gesture is ignored.
                            if !ev.is_primary() || ev.button() != 0 {
                                return;
                            }
                            let started = swipe
                                .borrow_mut()
                                .start(ev.pointer_id(), (ev.client_x(), ev.client_y()));
                            // Capture so a swipe that ends off the board still
                            // completes (and never leaks into page scrolling).
                            if started && let Some(target) = canvas.get() {
                                let _ = target.set_pointer_capture(ev.pointer_id());
                            }
                        }
                        on:pointermove=move |ev: PointerEvent| {
                            if ev.buttons() == 0 {
                                // The button was released without us hearing
                                // about it: drop the stale gesture.
                                swipe_move.borrow_mut().cancel();
                                return;
                            }
                            let dir = swipe_move
                                .borrow_mut()
                                .moved(ev.pointer_id(), (ev.client_x(), ev.client_y()));
                            if let Some(dir) = dir {
                                // Skip reactive updates for rejected turns:
                                // every subscriber would clone the game.
                                game.maybe_update(|g| g.turn(dir));
                            }
                        }
                        on:pointerup=move |ev: PointerEvent| {
                            let dir = swipe_end
                                .borrow_mut()
                                .end(ev.pointer_id(), (ev.client_x(), ev.client_y()));
                            if let Some(dir) = dir {
                                game.maybe_update(|g| g.turn(dir));
                            }
                        }
                        on:pointercancel=move |_| swipe_cancel.borrow_mut().cancel()
                        on:lostpointercapture=move |_| swipe_lost.borrow_mut().cancel()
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
                            <div class="absolute inset-0 flex flex-col items-center justify-center gap-3 rounded-xl bg-[color-mix(in_srgb,var(--bg)_75%,transparent)] p-4 text-center">
                                <p class="m-0 text-xl font-bold sm:text-2xl">{title}</p>
                                {score.map(|s| view! { <p class="m-0 text-muted">{format!("Score {s}")}</p> })}
                                {move || {
                                    new_best.get().then(|| {
                                        view! { <p class="m-0 font-bold text-gold">"New best!"</p> }
                                    })
                                }}
                                <button type="button" class={btn("min-w-32 font-semibold")} on:click=primary>{label}</button>
                            </div>
                        })
                    }}
                </section>

                <div class="flex w-full flex-col items-center gap-[clamp(0.5rem,1.5vmin,0.9rem)] handheld-landscape:w-auto handheld-landscape:gap-[0.4rem]">
                    {move || {
                        (pad_mode.get() == PadMode::Dpad).then(|| view! {
                            <div class="grid grid-cols-[repeat(3,var(--dpad-btn))] grid-rows-[repeat(3,calc(var(--dpad-btn)*1.12))] justify-center gap-2 touch-manipulation select-none [-webkit-user-select:none] [--dpad-btn:clamp(3rem,min(13.5vw,8.5vh),3.5rem)] handheld-landscape:grid-rows-[repeat(3,var(--dpad-btn))] handheld-landscape:[--dpad-btn:clamp(2.75rem,9vh,3rem)]" role="group" aria-label="Directional controls">
                                <button
                                    type="button"
                                    class={btn_bare(&format!("col-start-2 row-start-1 {DPAD_BTN}"))}
                                    aria-label="Turn up"
                                    disabled=pad_disabled
                                    on:pointerdown=move |ev: PointerEvent| pad_press(ev, turn, Dir::Up)
                                    on:click=move |ev| pad_activate(ev.detail() == 0, turn, Dir::Up)
                                >
                                    "▲"
                                </button>
                                <button
                                    type="button"
                                    class={btn_bare(&format!("col-start-1 row-start-2 {DPAD_BTN}"))}
                                    aria-label="Turn left"
                                    disabled=pad_disabled
                                    on:pointerdown=move |ev: PointerEvent| pad_press(ev, turn, Dir::Left)
                                    on:click=move |ev| pad_activate(ev.detail() == 0, turn, Dir::Left)
                                >
                                    "◀"
                                </button>
                                <span class="col-start-2 row-start-2 grid place-items-center text-[1.1rem] text-muted select-none" aria-hidden="true">"●"</span>
                                <button
                                    type="button"
                                    class={btn_bare(&format!("col-start-3 row-start-2 {DPAD_BTN}"))}
                                    aria-label="Turn right"
                                    disabled=pad_disabled
                                    on:pointerdown=move |ev: PointerEvent| pad_press(ev, turn, Dir::Right)
                                    on:click=move |ev| pad_activate(ev.detail() == 0, turn, Dir::Right)
                                >
                                    "▶"
                                </button>
                                <button
                                    type="button"
                                    class={btn_bare(&format!("col-start-2 row-start-3 {DPAD_BTN}"))}
                                    aria-label="Turn down"
                                    disabled=pad_disabled
                                    on:pointerdown=move |ev: PointerEvent| pad_press(ev, turn, Dir::Down)
                                    on:click=move |ev| pad_activate(ev.detail() == 0, turn, Dir::Down)
                                >
                                    "▼"
                                </button>
                            </div>
                        })
                    }}

                    {move || {
                        (pad_mode.get() == PadMode::Stick).then(|| view! {
                            <div class="grid place-items-center touch-none" role="group" aria-label="Directional joystick">
                                <div
                                    class="relative aspect-square w-[clamp(8.5rem,34vw,10.5rem)] touch-none select-none rounded-full border border-line bg-[radial-gradient(circle_at_50%_38%,var(--panel),var(--bg)_72%)] shadow-[inset_0_2px_14px_rgb(0_0_0/0.45)] [-webkit-touch-callout:none] [-webkit-user-select:none]"
                                    node_ref=stick_base
                                    on:pointerdown=move |ev: PointerEvent| {
                                        if !ev.is_primary() || ev.button() != 0 {
                                            return;
                                        }
                                        let Some(base) = stick_base.get() else {
                                            return;
                                        };
                                        let mut state = stick.get_untracked();
                                        if !state.start(ev.pointer_id()) {
                                            return;
                                        }
                                        stick.set(state);
                                        let _ = base.set_pointer_capture(ev.pointer_id());
                                        steer_stick(
                                            stick,
                                            knob,
                                            game,
                                            ev.pointer_id(),
                                            &base,
                                            (ev.client_x(), ev.client_y()),
                                        );
                                    }
                                    on:pointermove=move |ev: PointerEvent| {
                                        let Some(base) = stick_base.get() else {
                                            return;
                                        };
                                        steer_stick(
                                            stick,
                                            knob,
                                            game,
                                            ev.pointer_id(),
                                            &base,
                                            (ev.client_x(), ev.client_y()),
                                        );
                                    }
                                    on:pointerup=move |ev: PointerEvent| {
                                        stick.update(|s| s.end(ev.pointer_id()));
                                        knob.set((0.0, 0.0));
                                    }
                                    on:pointercancel=move |_| {
                                        stick.update(Joystick::cancel);
                                        knob.set((0.0, 0.0));
                                    }
                                    on:lostpointercapture=move |_| {
                                        stick.update(Joystick::cancel);
                                        knob.set((0.0, 0.0));
                                    }
                                >
                                    <div
                                        class="pointer-events-none absolute top-1/2 left-1/2 aspect-square w-[44%] -mt-[22%] -ml-[22%] rounded-full bg-accent opacity-70 shadow-[0_2px_8px_rgb(0_0_0/0.4)]"
                                        aria-hidden="true"
                                        style=move || {
                                            let (x, y) = knob.get();
                                            format!("transform: translate({x}px, {y}px)")
                                        }
                                    ></div>
                                </div>
                            </div>
                        })
                    }}

                    <div class="flex w-full flex-wrap justify-center gap-2">
                        <button
                            type="button"
                            class={btn("flex-[0_1_auto] text-[0.9rem]")}
                            disabled=move || {
                                !matches!(game.get().status, Status::Playing | Status::Paused)
                            }
                            on:click=primary
                        >
                            {move || {
                                if game.get().status == Status::Paused { "Resume" } else { "Pause" }
                            }}
                        </button>
                        <button type="button" class={btn("flex-[0_1_auto] text-[0.9rem]")} on:click=restart>
                            "Restart"
                        </button>
                        <div class="flex gap-[0.35rem]" role="group" aria-label="On-screen controls">
                            {PadMode::ALL
                                .iter()
                                .copied()
                                .map(|mode| {
                                    view! {
                                        <button
                                            type="button"
                                            class={btn_bare(&format!("min-h-11 rounded-[10px] px-[0.8rem] py-2 text-[0.85rem] active:translate-y-px motion-reduce:active:translate-y-0 {TOGGLE}"))}
                                            // A string, not a bool: bool attributes render as ""
                                            // (boolean HTML semantics), which is not a valid
                                            // aria-pressed token.
                                            aria-pressed=move || {
                                                if pad_mode.get() == mode { "true" } else { "false" }
                                            }
                                            on:click=move |_| set_pad(mode)
                                        >
                                            {mode.label()}
                                        </button>
                                    }
                                })
                                .collect_view()}
                        </div>
                    </div>

                    <p class="m-0 max-w-[34rem] text-center text-xs leading-[1.4] text-muted sm:text-[0.85rem] handheld-landscape:hidden">
                        "Arrows / WASD, swipe or pad to steer · Space start/pause/resume · R restart · 1–4 mode · M sound"
                    </p>
                </div>
            </div>

            // The drawer stays mounted and is toggled with classes: its
            // content holds non-Send engine state (`Rc<RefCell<_>>`), which a
            // reactive conditional closure could not capture.
            <div
                class=move || {
                    if menu_open.get() { "fixed inset-0 z-10 bg-black/50" } else { "hidden" }
                }
                on:click=move |_| close_menu()
            ></div>
            <aside
    id="menu-panel"
    class=move || {
        if menu_open.get() {
            "menu-open animate-menu-in motion-reduce:animate-none fixed inset-y-0 right-0 z-20 flex w-[min(92vw,420px)] flex-col border-l border-line bg-page pt-[max(0.75rem,env(safe-area-inset-top))] pr-[max(0.75rem,env(safe-area-inset-right))] pb-[max(0.75rem,env(safe-area-inset-bottom))] pl-3 shadow-[-12px_0_40px_rgb(0_0_0/0.45)]"
        } else {
            "hidden"
        }
    }
    role="dialog"
    aria-modal="true"
    aria-label="Game menu"
>
                <header class="flex items-center justify-between gap-4 border-b border-line pb-2">
                    <h2 class="m-0 text-base font-bold tracking-[0.08em] text-muted uppercase">
                        "Menu"
                    </h2>
                    <button
                        node_ref=menu_close
                        type="button"
                        class={btn("min-h-11 min-w-11 px-3 py-0")}
                        aria-label="Close menu"
                        on:click=move |_| close_menu()
                    >
                        "✕"
                    </button>
                </header>
                <div class="flex min-h-0 flex-1 flex-col items-center gap-3 overflow-y-auto overscroll-contain pt-3">
                    <nav class="flex w-full max-w-[480px] flex-wrap justify-center gap-2" aria-label="Game mode">
                        {Mode::ALL
                            .iter()
                            .copied()
                            .map(|m| {
                                view! {
                                    <button
                                        type="button"
                                        class={btn(TOGGLE)}
                                        aria-pressed=move || if game.get().mode == m { "true" } else { "false" }
                                        on:click=move |_| apply_mode(daily, game, leaderboard, m)
                                    >
                                        {m.label()}
                                    </button>
                                }
                            })
                            .collect_view()}
                        <button
                            type="button"
                            class={btn(TOGGLE)}
                            aria-pressed=move || if daily.get().is_some() { "true" } else { "false" }
                            on:click=move |_| activate_daily(daily, game, leaderboard)
                        >
                            "Daily"
                        </button>
                        <button
                            type="button"
                            class=move || {
                                if zen_save_visible.get() {
                                    zen_save_on.clone()
                                } else {
                                    zen_save_off.clone()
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

                    <section class={PANEL} aria-label="Top scores">
                        <h2 class={PANEL_TITLE}>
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
                                view! { <p class="m-0 text-[0.85rem] text-muted">"No scores yet — finish a round!"</p> }
                            })
                        }}
                        {move || {
                            let scores = leaderboard.get();
                            (!scores.is_empty()).then(|| {
                                view! {
                                    <ol class="m-0 list-decimal pl-[1.4rem] leading-[1.6] tabular-nums">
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

                    <section class={PANEL} aria-label="Achievements">
                        <h2 class={PANEL_TITLE}>
                            {move || {
                                format!("Achievements · {}/{}", unlocked.get().len(), Achievement::ALL.len())
                            }}
                        </h2>
                        {move || {
                            latest_unlock
                                .get()
                                .and_then(|id| Achievement::by_id(&id))
                                .map(|a| view! { <p class="mt-0 mb-2 font-bold text-gold">{format!("Unlocked: {}", a.title)}</p> })
                        }}
                        <ul class="m-0 grid list-none gap-[0.35rem] p-0">
                            {Achievement::ALL
                                .iter()
                                .copied()
                                .map(|a| {
                                    view! {
                                        <li
                                            class=move || {
                                                if unlocked.get().contains(&a.id.to_string()) {
                                                    "flex items-baseline gap-2 text-[0.9rem]"
                                                } else {
                                                    "flex items-baseline gap-2 text-[0.9rem] text-muted"
                                                }
                                            }
                                        >
                                            <strong>{a.title}</strong>
                                            <span class="text-[0.8rem] text-muted">{a.description}</span>
                                            <span
                                                class=move || {
                                                    if unlocked.get().contains(&a.id.to_string()) {
                                                        "ml-auto whitespace-nowrap text-[0.8rem] font-semibold text-accent"
                                                    } else {
                                                        "ml-auto whitespace-nowrap text-[0.8rem] text-muted"
                                                    }
                                                }
                                            >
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

                    <section class={PANEL} aria-label="Lifetime stats">
                        <h2 class={PANEL_TITLE}>"Lifetime stats"</h2>
                        {move || {
                            let s = lifetime_stats.get();
                            let win_rate = if s.finished == 0 {
                                "—".to_string()
                            } else {
                                format!("{:.0}%", 100.0 * f64::from(s.wins) / f64::from(s.finished))
                            };
                            view! {
                                <dl class="m-0 grid gap-[0.35rem] tabular-nums">
                                    <div class="flex items-baseline gap-2"><dt class="text-[0.9rem] text-muted">"Rounds finished"</dt><dd class="ml-auto font-semibold">{s.finished}</dd></div>
                                    <div class="flex items-baseline gap-2"><dt class="text-[0.9rem] text-muted">"Wins"</dt><dd class="ml-auto font-semibold">{format!("{} ({win_rate})", s.wins)}</dd></div>
                                    <div class="flex items-baseline gap-2"><dt class="text-[0.9rem] text-muted">"Foods eaten"</dt><dd class="ml-auto font-semibold">{s.total_foods}</dd></div>
                                    <div class="flex items-baseline gap-2"><dt class="text-[0.9rem] text-muted">"Golden eaten"</dt><dd class="ml-auto font-semibold">{s.total_golden}</dd></div>
                                    <div class="flex items-baseline gap-2"><dt class="text-[0.9rem] text-muted">"Best multiplier"</dt><dd class="ml-auto font-semibold">{format!("×{}", s.best_multiplier)}</dd></div>
                                </dl>
                            }
                        }}
                    </section>

                    <label class="flex w-full max-w-[480px] items-center gap-3 text-[0.85rem] text-muted">
                        "Speed"
                        <input
                            type="range"
                            class="min-h-11 flex-1 accent-accent focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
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
                        <span class="min-w-[2ch] text-right tabular-nums text-ink">{move || game.get().base_speed}</span>
                    </label>

                    <nav class="flex w-full max-w-[480px] flex-wrap justify-center gap-2" aria-label="Board size">
                        {BOARD_SIZES
                            .iter()
                            .copied()
                            .map(|size| {
                                view! {
                                    <button
                                        type="button"
                                        class={btn(TOGGLE)}
                                        aria-pressed=move || if game.get().cols == size { "true" } else { "false" }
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

                    <nav class="flex w-full max-w-[480px] flex-wrap justify-center gap-2" aria-label="Theme and sound">
                        {Theme::ALL
                            .iter()
                            .copied()
                            .map(|t| {
                                view! {
                                    <button
                                        type="button"
                                        class={btn(TOGGLE)}
                                        aria-pressed=move || if theme.get() == t { "true" } else { "false" }
                                        on:click=move |_| select_theme(theme, t)
                                    >
                                        {t.label()}
                                    </button>
                                }
                            })
                            .collect_view()}
                        <button
                            type="button"
                            class={btn("")}
                            aria-pressed=move || if muted.get() { "true" } else { "false" }
                            on:click=move |_| toggle_muted(muted)
                        >
                            {move || if muted.get() { "Sound: off" } else { "Sound: on" }}
                        </button>
                    </nav>
                </div>
            </aside>

            <p class="sr-only" role="status">
                {move || status_text.get()}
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
/// `style/tailwind.css` are Midnight, for first paint before this runs.)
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

/// Initial steering-aid choice: the player's last explicit choice wins,
/// otherwise the D-pad is offered only where the primary pointer is coarse
/// (typically a touchscreen), so mouse users keep the compact layout.
fn initial_pad_mode(stored: Option<&str>, coarse_pointer: bool) -> PadMode {
    stored.map_or_else(
        || if coarse_pointer { PadMode::Dpad } else { PadMode::Off },
        PadMode::from_name,
    )
}

/// Screen-reader announcement for a game state. Mirrors the overlay's
/// wording (including a manually saved Zen round) and names the score only
/// where it is final, so a playing round announces nothing new per tick.
fn status_announcement(status: Status, won: bool, zen: bool, score: u32) -> String {
    match status {
        Status::Ready => "Ready to play".to_string(),
        Status::Playing => "Playing".to_string(),
        Status::Paused => format!("Paused. Score {score}."),
        Status::GameOver if won => format!("You win! Final score {score}."),
        Status::GameOver if zen => format!("Round saved. Final score {score}."),
        Status::GameOver => format!("Game over. Final score {score}."),
    }
}

/// Whether the media query in `query` currently matches. The
/// `MediaQueryList` is created once and cached in `cache` (reading its
/// `matches` stays live), so repeated checks are not fresh JS objects.
/// Each cache belongs to a single query: `query` is only read on the first
/// call, so a cache must not be shared between different queries.
fn media_matches(cache: &RefCell<Option<web_sys::MediaQueryList>>, query: &str) -> bool {
    let mut slot = cache.borrow_mut();
    if slot.is_none() {
        *slot = web_sys::window().and_then(|w| w.match_media(query).ok().flatten());
    }
    slot.as_ref().is_some_and(|m| m.matches())
}

/// Whether the user prefers reduced motion (particles are skipped then;
/// the death shake is disabled in CSS under the same preference).
fn reduced_motion(cache: &Rc<RefCell<Option<web_sys::MediaQueryList>>>) -> bool {
    media_matches(cache, "(prefers-reduced-motion: reduce)")
}

/// Repaint the board once at `now`: the shared paint path for state changes
/// and viewport resizes. (The animation loop has its own variant, reading the
/// game without subscribing.)
fn paint_board(
    canvas: &web_sys::HtmlCanvasElement,
    snapshot: &Game,
    theme: Theme,
    particles: &Rc<RefCell<Vec<Particle>>>,
    step_timing: &Rc<Cell<(f64, f64)>>,
    now: f64,
) {
    let particles = particles.borrow();
    let interp = interpolation_for(snapshot, step_timing.get(), now);
    draw::draw(canvas, snapshot, theme, &particles, now, interp);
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

/// Minimum swipe travel (CSS px) before a gesture turns the snake; shorter
/// jitters (a shaky tap, an accidental drag) are ignored.
const MIN_SWIPE_PX: i32 = 24;

/// Direction of a swipe from `start` to `end` (client coordinates), or
/// `None` below [`MIN_SWIPE_PX`]. The dominant axis wins; ties go vertical.
fn swipe_dir(start: (i32, i32), end: (i32, i32)) -> Option<Dir> {
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    if dx.abs() < MIN_SWIPE_PX && dy.abs() < MIN_SWIPE_PX {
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

/// One tracked pointer: which one, and the point its next swipe leg is
/// measured from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Swipe {
    pointer_id: i32,
    anchor: (i32, i32),
}

/// The board's gesture state machine (pure, so it is host-testable): at most
/// one pointer is tracked, and every leg with at least [`MIN_SWIPE_PX`] on one
/// axis yields one direction and re-anchors (the final `end` leg yields its
/// direction and stops tracking), so a single long drag can chain turns. It
/// knows nothing about the snake; the game's turn queue rejects reversals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SwipeTrack {
    active: Option<Swipe>,
}

impl SwipeTrack {
    /// Track `pointer_id` from `at`; false when another pointer is already
    /// tracked (a second finger must not hijack the gesture).
    fn start(&mut self, pointer_id: i32, at: (i32, i32)) -> bool {
        if self.active.is_some() {
            return false;
        }
        self.active = Some(Swipe {
            pointer_id,
            anchor: at,
        });
        true
    }

    /// Movement of the tracked pointer: the direction once the leg is long
    /// enough, re-anchoring there. Short jitters and other pointers yield
    /// `None` and leave the anchor alone.
    fn moved(&mut self, pointer_id: i32, to: (i32, i32)) -> Option<Dir> {
        let state = self.active?;
        if state.pointer_id != pointer_id {
            return None;
        }
        let dir = swipe_dir(state.anchor, to)?;
        self.active = Some(Swipe {
            pointer_id,
            anchor: to,
        });
        Some(dir)
    }

    /// End of the tracked pointer: the final leg's direction (if any), then
    /// stop tracking. Other pointers are ignored, so a stray second finger
    /// cannot end the gesture.
    fn end(&mut self, pointer_id: i32, to: (i32, i32)) -> Option<Dir> {
        let state = self.active?;
        if state.pointer_id != pointer_id {
            return None;
        }
        self.active = None;
        swipe_dir(state.anchor, to)
    }

    /// Drop the gesture (pointer cancelled, capture lost, or focus lost
    /// mid-drag).
    fn cancel(&mut self) {
        self.active = None;
    }
}

/// Dead zone as a fraction of the stick radius: a resting thumb (or a shaky
/// tap near the centre) must not emit a direction.
const JOYSTICK_DEAD_ZONE: f64 = 0.35;

/// Direction of a stick offset from its centre, or `None` inside the dead
/// zone. The dominant axis wins; ties go vertical (the same rule as swipes).
fn stick_dir(dx: f64, dy: f64, radius: f64) -> Option<Dir> {
    let dead = radius * JOYSTICK_DEAD_ZONE;
    if dx.abs() < dead && dy.abs() < dead {
        return None;
    }
    Some(if dx.abs() > dy.abs() {
        if dx > 0.0 { Dir::Right } else { Dir::Left }
    } else if dy > 0.0 {
        Dir::Down
    } else {
        Dir::Up
    })
}

/// One tracked joystick pointer and the direction it last emitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stick {
    pointer_id: i32,
    last: Option<Dir>,
}

/// The joystick's gesture state machine (pure, so it is host-testable): at
/// most one pointer is tracked, and a direction is emitted only when the
/// stick enters a different one, so holding a direction does not repeat it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Joystick {
    active: Option<Stick>,
}

impl Joystick {
    /// Track `pointer_id`; false when another pointer is already tracked.
    fn start(&mut self, pointer_id: i32) -> bool {
        if self.active.is_some() {
            return false;
        }
        self.active = Some(Stick {
            pointer_id,
            last: None,
        });
        true
    }

    /// Feed an offset from the centre: the direction once it differs from
    /// the last emitted one. Dead-zone offsets change nothing.
    fn moved(&mut self, pointer_id: i32, dx: f64, dy: f64, radius: f64) -> Option<Dir> {
        let mut stick = self.active?;
        if stick.pointer_id != pointer_id {
            return None;
        }
        let dir = stick_dir(dx, dy, radius)?;
        if stick.last == Some(dir) {
            return None;
        }
        stick.last = Some(dir);
        self.active = Some(stick);
        Some(dir)
    }

    /// Stop tracking `pointer_id` (other pointers are ignored).
    fn end(&mut self, pointer_id: i32) {
        if self.active.is_some_and(|s| s.pointer_id == pointer_id) {
            self.active = None;
        }
    }

    /// Drop the gesture (pointer cancelled, capture lost, or focus lost).
    fn cancel(&mut self) {
        self.active = None;
    }
}

/// Feed one stick position to the gesture and the game: moves the knob (clamped
/// inside the pad) and queues a turn when the direction changes. `base` is the
/// joystick pad; `client` is the pointer position in client coordinates.
fn steer_stick(
    stick: RwSignal<Joystick>,
    knob: RwSignal<(f64, f64)>,
    game: RwSignal<Game>,
    pointer_id: i32,
    base: &Element,
    client: (i32, i32),
) {
    let rect = base.get_bounding_client_rect();
    let center = (
        rect.left() + rect.width() / 2.0,
        rect.top() + rect.height() / 2.0,
    );
    let radius = rect.width().min(rect.height()) / 2.0;
    let dx = f64::from(client.0) - center.0;
    let dy = f64::from(client.1) - center.1;
    let limit = radius * 0.55;
    let len = dx.hypot(dy);
    knob.set(if len > limit && len > 0.0 {
        (dx / len * limit, dy / len * limit)
    } else {
        (dx, dy)
    });
    let mut state = stick.get_untracked();
    if let Some(dir) = state.moved(pointer_id, dx, dy, radius) {
        stick.set(state);
        game.maybe_update(|g| g.turn(dir));
    }
}

/// Whether the focused control owns this key press. Typing fields own every
/// key; the speed slider owns only its navigation keys, so the mode, sound
/// and restart shortcuts still work while it has focus.
fn target_owns_key(target: Option<web_sys::EventTarget>, key: &str) -> bool {
    let Some(element) = target.and_then(|t| t.dyn_into::<Element>().ok()) else {
        return false;
    };
    const TYPING: &str = "textarea, select, [contenteditable]:not([contenteditable=\"false\"])";
    if element.closest(TYPING).ok().flatten().is_some() {
        return true;
    }
    let Some(input) = element.closest("input").ok().flatten() else {
        return false;
    };
    let kind = input.get_attribute("type").unwrap_or_default();
    if kind.eq_ignore_ascii_case("range") {
        matches!(
            key,
            "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" | "Home" | "End" | "PageUp"
                | "PageDown"
        )
    } else {
        true
    }
}

/// Whether a keyboard event target is a button: those activate from Space
/// by themselves, so the game must not also act on the same keypress.
fn is_button_target(target: Option<web_sys::EventTarget>) -> bool {
    target
        .and_then(|t| t.dyn_into::<Element>().ok())
        .is_some_and(|el| el.tag_name() == "BUTTON")
}

/// D-pad press: steer on pointer *down* instead of waiting for the click,
/// which only fires after the finger lifts - that wait is what made the pad
/// feel slow. Non-primary buttons are ignored.
fn pad_press(ev: PointerEvent, turn: impl Fn(Dir), dir: Dir) {
    if ev.button() == 0 {
        turn(dir);
    }
}

/// D-pad click: pointer clicks were already handled on pointerdown, so only
/// keyboard/assistive activation (which reports `detail == 0`) acts here.
fn pad_activate(from_keyboard: bool, turn: impl Fn(Dir), dir: Dir) {
    if from_keyboard {
        turn(dir);
    }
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
        // Ties go vertical in both directions; exact-threshold and
        // one-axis-at-threshold cases are pinned too.
        assert_eq!(swipe_dir((0, 0), (-24, -24)), Some(Dir::Up));
        assert_eq!(swipe_dir((0, 0), (0, 24)), Some(Dir::Down));
        assert_eq!(swipe_dir((0, 0), (23, 24)), Some(Dir::Down));
        assert_eq!(swipe_dir((0, 0), (-24, 23)), Some(Dir::Left));
        assert_eq!(MIN_SWIPE_PX, 24);
    }

    #[test]
    fn initial_pad_mode_prefers_the_stored_choice() {
        assert_eq!(initial_pad_mode(None, true), PadMode::Dpad);
        assert_eq!(initial_pad_mode(None, false), PadMode::Off);
        // An explicit choice beats the device default in either direction.
        assert_eq!(initial_pad_mode(Some("off"), true), PadMode::Off);
        assert_eq!(initial_pad_mode(Some("stick"), false), PadMode::Stick);
        // Unknown stored values degrade to Off rather than panicking.
        assert_eq!(initial_pad_mode(Some("junk"), true), PadMode::Off);
    }

    #[test]
    fn pad_mode_names_round_trip_and_unknown_is_off() {
        for mode in PadMode::ALL {
            assert_eq!(PadMode::from_name(mode.as_str()), mode);
        }
        assert_eq!(PadMode::from_name(""), PadMode::Off);
        assert_eq!(PadMode::from_name("STICK"), PadMode::Off);
        assert_eq!(PadMode::default(), PadMode::Off);
    }

    #[test]
    fn stick_dir_has_a_dead_zone_and_prefers_the_dominant_axis() {
        assert_eq!(stick_dir(5.0, -5.0, 100.0), None);
        assert_eq!(stick_dir(0.0, 0.0, 100.0), None);
        assert_eq!(stick_dir(40.0, 0.0, 100.0), Some(Dir::Right));
        assert_eq!(stick_dir(-40.0, -10.0, 100.0), Some(Dir::Left));
        assert_eq!(stick_dir(10.0, -40.0, 100.0), Some(Dir::Up));
        assert_eq!(stick_dir(0.0, 40.0, 100.0), Some(Dir::Down));
        // A 45° tie goes vertical, like swipes.
        assert_eq!(stick_dir(40.0, 40.0, 100.0), Some(Dir::Down));
        // The dead zone scales with the pad.
        assert_eq!(stick_dir(20.0, 0.0, 40.0), Some(Dir::Right));
        assert_eq!(stick_dir(10.0, 0.0, 40.0), None);
    }

    #[test]
    fn joystick_emits_only_on_direction_change_and_resets_on_end() {
        let mut stick = Joystick::default();
        assert!(stick.start(1));
        assert!(!stick.start(2)); // a second finger is ignored
        assert_eq!(stick.moved(1, 50.0, 0.0, 100.0), Some(Dir::Right));
        assert_eq!(stick.moved(1, 60.0, 5.0, 100.0), None); // same direction
        assert_eq!(stick.moved(1, 5.0, 0.0, 100.0), None); // dead zone
        assert_eq!(stick.moved(1, 0.0, -50.0, 100.0), Some(Dir::Up));
        assert_eq!(stick.moved(2, 0.0, 50.0, 100.0), None); // foreign pointer
        stick.end(2); // foreign pointer cannot end it
        assert_eq!(stick.moved(1, 0.0, 50.0, 100.0), Some(Dir::Down));
        stick.end(1);
        assert_eq!(stick.moved(1, 0.0, -50.0, 100.0), None); // ended
        assert!(stick.start(3));
        assert_eq!(stick.moved(3, 0.0, -50.0, 100.0), Some(Dir::Up)); // fresh state
    }

    #[test]
    fn status_announcements_cover_every_state() {
        assert_eq!(
            status_announcement(Status::Ready, false, false, 0),
            "Ready to play"
        );
        assert_eq!(
            status_announcement(Status::Playing, false, false, 0),
            "Playing"
        );
        assert_eq!(
            status_announcement(Status::Paused, false, false, 42),
            "Paused. Score 42."
        );
        assert_eq!(
            status_announcement(Status::GameOver, true, false, 99),
            "You win! Final score 99."
        );
        // A manually saved Zen round reads like the overlay's "Saved".
        assert_eq!(
            status_announcement(Status::GameOver, false, true, 12),
            "Round saved. Final score 12."
        );
        assert_eq!(
            status_announcement(Status::GameOver, false, false, 7),
            "Game over. Final score 7."
        );
    }

    #[test]
    fn swipe_track_ignores_second_pointer_and_short_jitters() {
        let mut track = SwipeTrack::default();
        assert!(track.start(1, (0, 0)));
        // A second finger cannot hijack the gesture.
        assert!(!track.start(2, (50, 50)));
        // Nor can it move or end it...
        assert_eq!(track.moved(2, (100, 100)), None);
        assert_eq!(track.end(2, (100, 100)), None);
        // ...and the first gesture is still alive.
        assert_eq!(track.moved(1, (30, 0)), Some(Dir::Right));
        assert_eq!(track.end(1, (30, 30)), Some(Dir::Down));
    }

    #[test]
    fn swipe_track_short_legs_do_not_re_anchor() {
        let mut track = SwipeTrack::default();
        track.start(1, (0, 0));
        assert_eq!(track.moved(1, (23, 0)), None);
        // 25px from the original anchor (only 2 from the jitter point), so
        // this only fires if the jitter wrongly moved the anchor.
        assert_eq!(track.moved(1, (25, 0)), Some(Dir::Right));
    }

    #[test]
    fn swipe_track_fires_once_per_leg_and_reanchors() {
        let mut track = SwipeTrack::default();
        track.start(1, (0, 0));
        assert_eq!(track.moved(1, (30, 0)), Some(Dir::Right));
        // Re-anchored at (30, 0): neither the same point nor a short
        // follow-up fires again.
        assert_eq!(track.moved(1, (30, 0)), None);
        assert_eq!(track.moved(1, (30, 20)), None);
        assert_eq!(track.moved(1, (30, -24)), Some(Dir::Up));
    }

    #[test]
    fn swipe_track_chains_turns_within_one_drag() {
        let mut track = SwipeTrack::default();
        track.start(1, (100, 100));
        assert_eq!(track.moved(1, (140, 100)), Some(Dir::Right));
        assert_eq!(track.moved(1, (140, 60)), Some(Dir::Up));
        // A reversal of the last turn is still reported here; the game's
        // turn queue is what rejects it.
        assert_eq!(track.moved(1, (100, 60)), Some(Dir::Left));
        assert_eq!(track.moved(1, (100, 100)), Some(Dir::Down));
    }

    #[test]
    fn swipe_track_end_fires_the_final_leg_once_then_stops() {
        let mut track = SwipeTrack::default();
        track.start(1, (0, 0));
        assert_eq!(track.end(1, (0, 30)), Some(Dir::Down));
        assert_eq!(track.end(1, (0, 60)), None);
        assert_eq!(track.moved(1, (30, 60)), None);

        track.start(3, (0, 0));
        track.cancel();
        assert_eq!(track.moved(3, (30, 0)), None);
        assert_eq!(track.end(3, (30, 0)), None);

        // A short lift yields nothing but still stops tracking.
        assert!(track.start(4, (0, 0)));
        assert_eq!(track.end(4, (10, 0)), None);
        assert_eq!(track.moved(4, (30, 0)), None);
        // After that, a new gesture is accepted.
        assert!(track.start(5, (0, 0)));
        assert_eq!(track.moved(5, (0, -30)), Some(Dir::Up));
    }

    #[test]
    fn a_swipe_chain_cannot_reverse_the_snake() {
        let mut g = Game::with_config(GameConfig::default(), 1);
        g.status = Status::Playing;
        let mut track = SwipeTrack::default();
        track.start(1, (0, 0));
        // One drag: right, then immediately back left.
        for to in [(30, 0), (0, 0)] {
            if let Some(dir) = track.moved(1, to) {
                g.turn(dir);
            }
        }
        g.step();
        assert_eq!(g.dir, Dir::Right);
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
