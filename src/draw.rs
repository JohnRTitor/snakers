//! Canvas painting: turn a [`Game`] snapshot into pixels.

use {
    crate::game::{CELL_PX, Game, Pos, PowerKind},
    std::collections::VecDeque,
    wasm_bindgen::JsCast,
    web_sys::{CanvasRenderingContext2d, HtmlCanvasElement},
};

/// Colour theme for the canvas. This enum is the single source of truth:
/// the app writes the page's CSS custom properties from [`Theme::palette`]
/// on the root element, so the CSS variables written by `apply_theme` can
/// never drift from the canvas colours. (The plain `:root` defaults in
/// `style/tailwind.css` are Midnight, for first paint.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Midnight,
    Ocean,
    Forest,
    Sunset,
    /// Blue/orange pairing that stays distinct under red-green colour
    /// deficiency, with pale text on deep navy.
    Contrast,
}

/// One theme's colours: canvas fields plus the page fields. Page mappings
/// written by `apply_theme`: `--bg` = `bg`, `--panel` = `grid`, `--fg` =
/// `fg`, `--muted` = `muted`, `--green` = `snake`, `--golden` = `golden`,
/// `--border` = `border` (see `css_vars`).
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: &'static str,
    pub grid: &'static str,
    pub fg: &'static str,
    pub muted: &'static str,
    pub border: &'static str,
    pub snake: &'static str,
    pub snake_head: &'static str,
    pub food: &'static str,
    pub obstacle: &'static str,
    pub obstacle_edge: &'static str,
    pub golden: &'static str,
    pub golden_light: &'static str,
    pub portal: &'static str,
}

impl Theme {
    /// Every theme, in selector order.
    pub const ALL: [Theme; 5] = [
        Theme::Midnight,
        Theme::Ocean,
        Theme::Forest,
        Theme::Sunset,
        Theme::Contrast,
    ];

    /// Stable name used for persistence.
    pub fn as_str(self) -> &'static str {
        match self {
            Theme::Midnight => "midnight",
            Theme::Ocean => "ocean",
            Theme::Forest => "forest",
            Theme::Sunset => "sunset",
            Theme::Contrast => "contrast",
        }
    }

    /// Inverse of [`Theme::as_str`]; unknown names fall back to Midnight.
    pub fn from_name(name: &str) -> Self {
        match name {
            "ocean" => Theme::Ocean,
            "forest" => Theme::Forest,
            "sunset" => Theme::Sunset,
            "contrast" => Theme::Contrast,
            _ => Theme::Midnight,
        }
    }

    /// Short label for the theme selector.
    pub fn label(self) -> &'static str {
        match self {
            Theme::Midnight => "Midnight",
            Theme::Ocean => "Ocean",
            Theme::Forest => "Forest",
            Theme::Sunset => "Sunset",
            Theme::Contrast => "Contrast",
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            Theme::Midnight => Palette {
                bg: "#0f172a",
                grid: "#1e293b",
                fg: "#e2e8f0",
                muted: "#94a3b8",
                border: "#334155",
                snake: "#22c55e",
                snake_head: "#86efac",
                food: "#ef4444",
                obstacle: "#475569",
                obstacle_edge: "#94a3b8",
                golden: "#fbbf24",
                golden_light: "#fde68a",
                portal: "#c084fc",
            },
            Theme::Ocean => Palette {
                bg: "#082f3a",
                grid: "#0e3a47",
                fg: "#e0f2f7",
                muted: "#8fb8c4",
                border: "#155e6b",
                snake: "#2dd4bf",
                snake_head: "#99f6e4",
                food: "#fb7185",
                obstacle: "#155e6b",
                obstacle_edge: "#67e8f9",
                golden: "#fbbf24",
                golden_light: "#fde68a",
                portal: "#e879f9",
            },
            Theme::Forest => Palette {
                bg: "#14210f",
                grid: "#1e3315",
                fg: "#e8f0dc",
                muted: "#a3b18a",
                border: "#365314",
                snake: "#84cc16",
                snake_head: "#d9f99d",
                food: "#f97316",
                obstacle: "#3f6212",
                obstacle_edge: "#a3e635",
                golden: "#facc15",
                golden_light: "#fef08a",
                portal: "#d8b4fe",
            },
            Theme::Sunset => Palette {
                bg: "#2b1020",
                grid: "#3d1629",
                fg: "#ffe4e6",
                muted: "#c48aa0",
                border: "#5b2333",
                snake: "#f472b6",
                snake_head: "#fbcfe8",
                food: "#fb923c",
                obstacle: "#5b2333",
                obstacle_edge: "#fda4af",
                golden: "#fde047",
                golden_light: "#fef9c3",
                portal: "#f0abfc",
            },
            Theme::Contrast => Palette {
                bg: "#0b1220",
                grid: "#16233d",
                fg: "#e8eef7",
                muted: "#9db4d4",
                border: "#2b3f63",
                snake: "#38bdf8",
                snake_head: "#bae6fd",
                food: "#fb923c",
                obstacle: "#33415e",
                obstacle_edge: "#7dd3fc",
                golden: "#facc15",
                golden_light: "#fef08a",
                portal: "#c084fc",
            },
        }
    }
}

impl Palette {
    /// Page CSS custom properties for this palette, as an inline-style
    /// string. The renames (`--panel` = `grid`, `--green` = `snake`) live
    /// here, beside the values, so page colours cannot drift from canvas.
    pub fn css_vars(self) -> String {
        format!(
            "--bg:{};--panel:{};--fg:{};--muted:{};--green:{};--golden:{};--border:{}",
            self.bg, self.grid, self.fg, self.muted, self.snake, self.golden, self.border
        )
    }

    /// Colour for a power-up of `kind` (item diamond, particle bursts).
    pub fn powerup_color(self, kind: PowerKind) -> &'static str {
        match kind {
            PowerKind::SlowMo => self.snake_head,
            PowerKind::Ghost => self.obstacle_edge,
            PowerKind::Chili => self.food,
        }
    }
}

/// One burst particle: a short-lived coloured speck spawned by an eat or
/// the round ending. Positions are logical canvas pixels, times are
/// `js_sys::Date::now()` milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub born_ms: f64,
    pub life_ms: f64,
    pub color: &'static str,
}

impl Particle {
    /// `count` particles bursting from `(cx, cy)` with deterministic
    /// golden-angle directions and varied speeds/lifetimes.
    pub fn burst(cx: f64, cy: f64, color: &'static str, count: usize, now_ms: f64) -> Vec<Self> {
        (0..count)
            .map(|i| {
                let angle = i as f64 * 2.399_963_229_728_653;
                let speed = 0.045 + ((i * 37) % 10) as f64 * 0.011;
                Particle {
                    x: cx,
                    y: cy,
                    vx: angle.cos() * speed,
                    vy: angle.sin() * speed,
                    born_ms: now_ms,
                    life_ms: 340.0 + (i % 4) as f64 * 70.0,
                    color,
                }
            })
            .collect()
    }

    pub fn is_alive(&self, now_ms: f64) -> bool {
        now_ms >= self.born_ms && now_ms - self.born_ms < self.life_ms
    }

    /// Position at `now_ms` (linear drift plus a slight downward pull).
    pub fn position_at(&self, now_ms: f64) -> (f64, f64) {
        let dt = (now_ms - self.born_ms).max(0.0);
        (
            self.x + self.vx * dt,
            self.y + self.vy * dt + 0.000_04 * dt * dt,
        )
    }

    /// Opacity at `now_ms`: 1 at birth, fading to 0 at expiry.
    pub fn alpha_at(&self, now_ms: f64) -> f64 {
        if self.is_alive(now_ms) {
            1.0 - (now_ms - self.born_ms) / self.life_ms
        } else {
            0.0
        }
    }
}

/// Drop expired particles.
pub fn prune_particles(particles: &mut Vec<Particle>, now_ms: f64) {
    particles.retain(|p| p.is_alive(now_ms));
}

/// Backing-store scale for a display density: non-finite or non-positive
/// densities fall back to 1, valid ones clamp to at most 3×.
fn hidpi_scale(device_pixel_ratio: f64) -> f64 {
    if device_pixel_ratio.is_finite() && device_pixel_ratio > 0.0 {
        device_pixel_ratio.clamp(1.0, 3.0)
    } else {
        1.0
    }
}

/// Canvas backing-store size in device pixels for a logical size.
fn backing_size(logical: f64, scale: f64) -> u32 {
    (logical * scale).round() as u32
}

/// Interpolation between the previous tick's snake and the current one:
/// `prev` holds the pre-step segment cells (head first, aligned by index
/// from the head with the step's shift applied by the caller lookup), and
/// `progress` is the fraction of the tick elapsed (0 = prev, 1 = current).
#[derive(Clone, Copy, Debug)]
pub struct Interpolation<'a> {
    pub prev: &'a [Pos],
    pub progress: f64,
}

/// Fractional cell coordinates for one segment moving from `prev` to
/// `current`. Falls back to `current` when there is no previous cell or
/// the move spans more than one cell (edge wrap), so such segments snap
/// instead of sliding across the board.
fn interpolated_cell(prev: Option<Pos>, current: Pos, progress: f64) -> (f64, f64) {
    if let Some(prev) = prev {
        let dx = current.x - prev.x;
        let dy = current.y - prev.y;
        if dx.abs() <= 1 && dy.abs() <= 1 {
            return (
                f64::from(prev.x) + f64::from(dx) * progress,
                f64::from(prev.y) + f64::from(dy) * progress,
            );
        }
    }
    (f64::from(current.x), f64::from(current.y))
}

/// Fractional cell coordinates for every segment, head first. Segment `i`
/// interpolates from its own previous cell (`prev[i]`) to its current one
/// (`prev[i - 1]` after a step) — follow-the-leader motion. The newly
/// grown tail (no same-index previous cell) snaps, as do wrap/portal jumps
/// (via `interpolated_cell`).
pub fn interpolated_positions(snake: &VecDeque<Pos>, interp: Interpolation<'_>) -> Vec<(f64, f64)> {
    snake
        .iter()
        .enumerate()
        .map(|(i, segment)| {
            interpolated_cell(interp.prev.get(i).copied(), *segment, interp.progress)
        })
        .collect()
}

/// Repaint the whole board from `game` in `theme`, with `particles`
/// (transient specks from recent events) painted on top at `now_ms`, and
/// the snake slid between ticks when `interp` is given.
pub fn draw(
    canvas: &HtmlCanvasElement,
    game: &Game,
    theme: Theme,
    particles: &[Particle],
    now_ms: f64,
    interp: Option<Interpolation<'_>>,
) {
    let palette = theme.palette();
    let Some(ctx) = canvas
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|c| c.dyn_into::<CanvasRenderingContext2d>().ok())
    else {
        return;
    };

    let cell = f64::from(CELL_PX);
    let width = f64::from(game.cols) * cell;
    let height = f64::from(game.rows) * cell;

    // Scale the backing store to the display density so the board stays
    // crisp on HiDPI screens; all painting below uses logical pixels.
    // (`set_transform` does not persist across a backing-store resize, so
    // it is applied after any resize, on every repaint.) The backing size
    // targets the *displayed* size (CSS caps the board width), not the
    // logical size, so large boards are not rasterised oversized.
    let dpr = hidpi_scale(web_sys::window().map_or(1.0, |w| w.device_pixel_ratio()));
    let display_w = f64::from(canvas.client_width());
    let display_h = f64::from(canvas.client_height());
    let backing_w = backing_size(if display_w > 0.0 { display_w } else { width }, dpr);
    let backing_h = backing_size(if display_h > 0.0 { display_h } else { height }, dpr);
    if backing_w > 0 && canvas.width() != backing_w {
        canvas.set_width(backing_w);
    }
    if backing_h > 0 && canvas.height() != backing_h {
        canvas.set_height(backing_h);
    }
    let scale = if backing_w > 0 && width > 0.0 {
        f64::from(backing_w) / width
    } else {
        dpr
    };
    let _ = ctx.set_transform(scale, 0.0, 0.0, scale, 0.0, 0.0);

    ctx.set_fill_style_str(palette.bg);
    ctx.fill_rect(0.0, 0.0, width, height);

    ctx.set_stroke_style_str(palette.grid);
    ctx.set_line_width(1.0);
    ctx.begin_path();
    for x in 0..=game.cols {
        let x = f64::from(x) * cell;
        ctx.move_to(x, 0.0);
        ctx.line_to(x, height);
    }
    for y in 0..=game.rows {
        let y = f64::from(y) * cell;
        ctx.move_to(0.0, y);
        ctx.line_to(width, y);
    }
    ctx.stroke();

    // Maze walls: filled blocks with a lighter edge.
    ctx.set_fill_style_str(palette.obstacle);
    ctx.set_stroke_style_str(palette.obstacle_edge);
    ctx.set_line_width(2.0);
    for obstacle in &game.obstacles {
        let x = f64::from(obstacle.x) * cell;
        let y = f64::from(obstacle.y) * cell;
        ctx.fill_rect(x + 1.0, y + 1.0, cell - 2.0, cell - 2.0);
        ctx.stroke_rect(x + 2.0, y + 2.0, cell - 4.0, cell - 4.0);
    }

    // Portals: concentric rings the head dives through.
    ctx.set_stroke_style_str(palette.portal);
    ctx.set_line_width(2.0);
    for portal in &game.portals {
        let cx = f64::from(portal.x) * cell + cell / 2.0;
        let cy = f64::from(portal.y) * cell + cell / 2.0;
        for radius in [cell * 0.36, cell * 0.20] {
            ctx.begin_path();
            let _ = ctx.arc(cx, cy, radius, 0.0, std::f64::consts::TAU);
            ctx.stroke();
        }
    }

    let food_x = f64::from(game.food.x) * cell + cell / 2.0;
    let food_y = f64::from(game.food.y) * cell + cell / 2.0;
    ctx.begin_path();
    let _ = ctx.arc(food_x, food_y, cell * 0.32, 0.0, std::f64::consts::TAU);
    ctx.set_fill_style_str(palette.food);
    ctx.fill();

    // Golden bonus: shrinks on alternate ticks in its last 10 ticks so the
    // expiry reads as a blink.
    if let Some(bonus) = game.bonus {
        let bonus_x = f64::from(bonus.pos.x) * cell + cell / 2.0;
        let bonus_y = f64::from(bonus.pos.y) * cell + cell / 2.0;
        let radius = if bonus.ticks_left <= 10 && bonus.ticks_left % 2 == 0 {
            cell * 0.24
        } else {
            cell * 0.36
        };
        ctx.begin_path();
        let _ = ctx.arc(bonus_x, bonus_y, radius, 0.0, std::f64::consts::TAU);
        ctx.set_fill_style_str(palette.golden);
        ctx.fill();
        ctx.begin_path();
        let _ = ctx.arc(
            bonus_x - cell * 0.10,
            bonus_y - cell * 0.10,
            cell * 0.10,
            0.0,
            std::f64::consts::TAU,
        );
        ctx.set_fill_style_str(palette.golden_light);
        ctx.fill();
    }

    // Power-up: a rotating-looking diamond (static diamond) tinted by kind.
    if let Some(item) = game.powerup {
        let colour = palette.powerup_color(item.kind);
        let cx = f64::from(item.pos.x) * cell + cell / 2.0;
        let cy = f64::from(item.pos.y) * cell + cell / 2.0;
        let r = cell * 0.34;
        ctx.set_fill_style_str(colour);
        ctx.begin_path();
        ctx.move_to(cx, cy - r);
        ctx.line_to(cx + r, cy);
        ctx.line_to(cx, cy + r);
        ctx.line_to(cx - r, cy);
        ctx.close_path();
        ctx.fill();
    }

    // Tail first, so the head paints on top of it. The body colour is set
    // once; the head (last in this order) switches styles once. Positions
    // come from `interpolated_positions` (same-index follow-the-leader).
    let positions: Vec<(f64, f64)> = match interp {
        Some(interp) => interpolated_positions(&game.snake, interp),
        None => game
            .snake
            .iter()
            .map(|s| (f64::from(s.x), f64::from(s.y)))
            .collect(),
    };
    ctx.set_fill_style_str(palette.snake);
    for rev_index in 0..game.snake.len() {
        let is_head = rev_index + 1 == game.snake.len();
        if is_head {
            // Active effects tint the head: chili hot, ghost pale, slow-mo gold.
            ctx.set_fill_style_str(if game.chili_ticks_left > 0 {
                palette.food
            } else if game.ghost_ticks_left > 0 {
                palette.obstacle_edge
            } else if game.slow_ticks_left > 0 {
                palette.golden
            } else {
                palette.snake_head
            });
        }
        let inset = if is_head { 2.0 } else { 3.0 };
        let (cell_x, cell_y) = positions[game.snake.len() - 1 - rev_index];
        ctx.fill_rect(
            cell_x * cell + inset,
            cell_y * cell + inset,
            cell - inset * 2.0,
            cell - inset * 2.0,
        );
    }

    // Eyes on the head, offset toward the direction of travel.
    if let Some(&(head_x, head_y)) = positions.first() {
        let (dx, dy) = game.dir.delta();
        let (dx, dy) = (f64::from(dx), f64::from(dy));
        let (px, py) = (-dy, dx);
        let cx = head_x * cell + cell / 2.0;
        let cy = head_y * cell + cell / 2.0;
        ctx.set_fill_style_str(palette.bg);
        for side in [-1.0_f64, 1.0] {
            let eye_x = cx + dx * cell * 0.14 + px * side * cell * 0.16;
            let eye_y = cy + dy * cell * 0.14 + py * side * cell * 0.16;
            ctx.begin_path();
            let _ = ctx.arc(eye_x, eye_y, cell * 0.07, 0.0, std::f64::consts::TAU);
            ctx.fill();
        }
    }

    // Event particles on top, fading as they age.
    for particle in particles {
        let alpha = particle.alpha_at(now_ms);
        if alpha <= 0.0 {
            continue;
        }
        let (x, y) = particle.position_at(now_ms);
        ctx.set_global_alpha(alpha);
        ctx.set_fill_style_str(particle.color);
        ctx.fill_rect(x - 1.5, y - 1.5, 3.0, 3.0);
    }
    ctx.set_global_alpha(1.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_names_round_trip_and_unknown_is_midnight() {
        for theme in Theme::ALL {
            assert_eq!(Theme::from_name(theme.as_str()), theme);
            // Every palette paints the snake differently from the board.
            let palette = theme.palette();
            assert_ne!(palette.snake, palette.bg);
            assert_ne!(palette.food, palette.bg);
        }
        // Pin the persisted literals and the exact-match fallback behaviour.
        assert_eq!(Theme::Midnight.as_str(), "midnight");
        assert_eq!(Theme::Ocean.as_str(), "ocean");
        assert_eq!(Theme::Forest.as_str(), "forest");
        assert_eq!(Theme::Sunset.as_str(), "sunset");
        assert_eq!(Theme::Contrast.as_str(), "contrast");
        assert_eq!(Theme::from_name(""), Theme::Midnight);
        assert_eq!(Theme::from_name("OCEAN"), Theme::Midnight);
        assert_eq!(Theme::from_name(" ocean"), Theme::Midnight);
        assert_eq!(Theme::from_name("nope"), Theme::Midnight);
        assert_eq!(Theme::default(), Theme::Midnight);
    }

    #[test]
    fn palettes_are_internally_and_mutually_distinct() {
        let mut backgrounds = Vec::new();
        let mut snakes = Vec::new();
        for theme in Theme::ALL {
            let p = theme.palette();
            let colours = [
                p.bg,
                p.grid,
                p.snake,
                p.snake_head,
                p.food,
                p.obstacle,
                p.obstacle_edge,
                p.golden,
                p.golden_light,
                p.portal,
            ];
            for (i, a) in colours.iter().enumerate() {
                for b in &colours[i + 1..] {
                    assert_ne!(a, b, "{theme:?} palette reuses {a}");
                }
            }
            backgrounds.push(p.bg);
            snakes.push(p.snake);
        }
        for colours in [&backgrounds, &snakes] {
            let mut sorted = colours.clone();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(sorted.len(), colours.len());
        }
    }

    /// Whitespace-stripped CSS, so source-contract assertions survive
    /// reformatting of the stylesheet.
    fn squash(css: &str) -> String {
        css.chars().filter(|c| !c.is_whitespace()).collect()
    }

    #[test]
    fn css_defaults_are_midnight_and_themes_are_single_sourced() {
        // Palettes are the single source of truth (the app writes CSS vars
        // from them at runtime); `style/tailwind.css` carries only the
        // Midnight first-paint `:root` colour defaults (plus the
        // `@theme inline` bridge, keyframes and variant) and no per-theme
        // selectors.
        let css = include_str!("../style/tailwind.css");
        let midnight = Theme::Midnight.palette();
        for colour in [
            midnight.bg,
            midnight.grid,
            midnight.fg,
            midnight.muted,
            midnight.border,
            midnight.snake,
            midnight.golden,
        ] {
            assert!(css.contains(colour), "Midnight default {colour} missing");
        }
        assert!(
            !css.contains("[data-theme="),
            "per-theme CSS blocks must not reappear; palettes are single-sourced"
        );
    }

    #[test]
    fn css_vars_pin_the_palette_mapping() {
        assert_eq!(
            Theme::Midnight.palette().css_vars(),
            "--bg:#0f172a;--panel:#1e293b;--fg:#e2e8f0;--muted:#94a3b8;\
             --green:#22c55e;--golden:#fbbf24;--border:#334155"
        );
        assert_eq!(
            Theme::Contrast.palette().css_vars(),
            "--bg:#0b1220;--panel:#16233d;--fg:#e8eef7;--muted:#9db4d4;\
             --green:#38bdf8;--golden:#facc15;--border:#2b3f63"
        );
        // The stylesheet's :root assignments themselves are pinned
        // (whitespace-normalised, so reformatting the source is safe).
        let css = squash(include_str!("../style/tailwind.css"));
        for assignment in [
            "--bg:#0f172a;",
            "--panel:#1e293b;",
            "--fg:#e2e8f0;",
            "--muted:#94a3b8;",
            "--green:#22c55e;",
            "--golden:#fbbf24;",
            "--border:#334155;",
        ] {
            assert!(css.contains(assignment), "missing {assignment}");
        }
    }

    #[test]
    fn tailwind_entry_bridges_tokens_to_the_runtime_theme_vars() {
        // The generated page colours come from `@theme inline` tokens mapped
        // onto the runtime vars `Palette::css_vars` writes; pin the join,
        // the entry wiring, and the Trunk asset link so a scanner miss
        // cannot ship an unstyled page. (scripts/check-dist-css.py asserts
        // the same sentinels in the generated CSS in CI.)
        let css = squash(include_str!("../style/tailwind.css"));
        let vars = Theme::Midnight.palette().css_vars();
        for (token, var) in [
            ("--color-page", "--bg"),
            ("--color-panel", "--panel"),
            ("--color-ink", "--fg"),
            ("--color-muted", "--muted"),
            ("--color-accent", "--green"),
            ("--color-gold", "--golden"),
            ("--color-line", "--border"),
        ] {
            let mapping = format!("{token}:var({var});");
            assert!(css.contains(&mapping), "missing theme bridge {mapping}");
            assert!(vars.contains(var), "{var} missing from css_vars()");
        }
        for needle in [
            "@import\"tailwindcss\"source(none);",
            "@source\"../src/**/*.rs\";",
            "@source\"../index.html\";",
            "@themeinline",
            "--animate-shake:snaker-shake0.4s;",
            "@keyframessnaker-shake",
            "@custom-varianthandheld-landscape",
            "(orientation:landscape)",
            "max-height:820px",
            "pointer:coarse",
        ] {
            assert!(
                css.contains(needle),
                "missing {needle} in style/tailwind.css"
            );
        }
        let html = include_str!("../index.html");
        assert!(
            html.contains("rel=\"tailwind-css\""),
            "Trunk tailwind asset link missing from index.html"
        );
        assert!(
            html.contains("href=\"style/tailwind.css\""),
            "tailwind entry href missing from index.html"
        );
    }

    #[test]
    fn interpolated_cells_move_snap_and_clamp() {
        let from = Pos { x: 4, y: 4 };
        let to = Pos { x: 5, y: 4 };
        assert_eq!(interpolated_cell(Some(from), to, 0.0), (4.0, 4.0));
        assert_eq!(interpolated_cell(Some(from), to, 0.5), (4.5, 4.0));
        assert_eq!(interpolated_cell(Some(from), to, 1.0), (5.0, 4.0));
        // No previous cell: snap to current.
        assert_eq!(interpolated_cell(None, to, 0.5), (5.0, 4.0));
        // Wrap jump spans the board: snap instead of sliding across.
        assert_eq!(
            interpolated_cell(Some(Pos { x: 19, y: 4 }), Pos { x: 0, y: 4 }, 0.5),
            (0.0, 4.0)
        );
    }

    #[test]
    fn interpolated_positions_follow_same_index() {
        // Prev snake (head first): (4,4) (3,4) (2,4). After stepping
        // right without eating: (5,4) (4,4) (3,4). Each segment slides
        // from its own previous cell toward its current one.
        let prev = vec![Pos { x: 4, y: 4 }, Pos { x: 3, y: 4 }, Pos { x: 2, y: 4 }];
        let snake: VecDeque<Pos> = [Pos { x: 5, y: 4 }, Pos { x: 4, y: 4 }, Pos { x: 3, y: 4 }]
            .into_iter()
            .collect();
        let at_half = interpolated_positions(
            &snake,
            Interpolation {
                prev: &prev,
                progress: 0.5,
            },
        );
        assert_eq!(at_half, vec![(4.5, 4.0), (3.5, 4.0), (2.5, 4.0)]);
        let grown: VecDeque<Pos> = [
            Pos { x: 5, y: 4 },
            Pos { x: 4, y: 4 },
            Pos { x: 3, y: 4 },
            Pos { x: 2, y: 4 },
        ]
        .into_iter()
        .collect();
        let grown_half = interpolated_positions(
            &grown,
            Interpolation {
                prev: &prev,
                progress: 0.5,
            },
        );
        // New tail segment (index 3) has no same-index previous: snaps.
        assert_eq!(grown_half[3], (2.0, 4.0));
    }

    #[test]
    fn particle_bursts_move_fade_and_expire() {
        let mut particles = Particle::burst(100.0, 100.0, "#ffffff", 8, 1_000.0);
        assert_eq!(particles.len(), 8);
        assert!(particles.iter().all(|p| p.is_alive(1_000.0)));
        assert!(particles.iter().all(|p| p.alpha_at(1_000.0) == 1.0));

        let first = particles[0];
        let (x, y) = first.position_at(1_100.0);
        assert_ne!((x, y), (100.0, 100.0));
        let alpha = first.alpha_at(1_100.0);
        assert!(alpha > 0.0 && alpha < 1.0);

        // Far future: everything expired and pruned.
        prune_particles(&mut particles, 10_000.0);
        assert!(particles.is_empty());
        assert!(!first.is_alive(10_000.0));
        assert_eq!(first.alpha_at(10_000.0), 0.0);
    }

    #[test]
    fn particle_boundaries_are_exact() {
        let p = Particle {
            x: 0.0,
            y: 0.0,
            vx: 0.0,
            vy: 0.0,
            born_ms: 1_000.0,
            life_ms: 400.0,
            color: "#ffffff",
        };
        assert!(p.is_alive(1_000.0));
        assert!(p.is_alive(1_399.0));
        assert!(!p.is_alive(1_400.0));
        assert!(!p.is_alive(999.0));
        assert_eq!(p.alpha_at(999.0), 0.0);
        assert_eq!(p.alpha_at(1_200.0), 0.5);
        assert_eq!(p.position_at(999.0), (0.0, 0.0));

        let mut mixed = vec![
            p,
            Particle {
                born_ms: 1_300.0,
                ..p
            },
        ];
        prune_particles(&mut mixed, 1_400.0);
        assert_eq!(mixed.len(), 1);
        assert_eq!(mixed[0].born_ms, 1_300.0);
    }

    #[test]
    fn hidpi_scale_clamps_and_falls_back() {
        assert_eq!(hidpi_scale(0.0), 1.0);
        assert_eq!(hidpi_scale(-1.0), 1.0);
        assert_eq!(hidpi_scale(f64::NAN), 1.0);
        assert_eq!(hidpi_scale(f64::INFINITY), 1.0);
        assert_eq!(hidpi_scale(0.5), 1.0);
        assert_eq!(hidpi_scale(1.0), 1.0);
        assert_eq!(hidpi_scale(2.5), 2.5);
        assert_eq!(hidpi_scale(4.0), 3.0);
        assert_eq!(backing_size(480.0, 2.0), 960);
        assert_eq!(backing_size(480.0, 1.5), 720);
        assert_eq!(backing_size(480.0, 1.0), 480);
    }
}
