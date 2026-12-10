//! Canvas painting: turn a [`Game`] snapshot into pixels.

use {
    crate::game::{CELL_PX, Game},
    wasm_bindgen::JsCast,
    web_sys::{CanvasRenderingContext2d, HtmlCanvasElement},
};

/// Colour theme for the canvas. Midnight is the plain `:root` defaults in
/// `style/main.css`; the other themes override via `:root[data-theme="…"]`
/// blocks mirroring `bg`, `grid`/`panel`, `snake`/`--green` and `golden`.
/// Keep the two in sync (a test asserts the mirror).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Midnight,
    Ocean,
    Forest,
    Sunset,
}

/// One theme's canvas colours.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: &'static str,
    pub grid: &'static str,
    pub snake: &'static str,
    pub snake_head: &'static str,
    pub food: &'static str,
    pub obstacle: &'static str,
    pub obstacle_edge: &'static str,
    pub golden: &'static str,
    pub golden_light: &'static str,
}

impl Theme {
    /// Every theme, in selector order.
    pub const ALL: [Theme; 4] = [Theme::Midnight, Theme::Ocean, Theme::Forest, Theme::Sunset];

    /// Stable name used for persistence and the CSS `data-theme` attribute.
    pub fn as_str(self) -> &'static str {
        match self {
            Theme::Midnight => "midnight",
            Theme::Ocean => "ocean",
            Theme::Forest => "forest",
            Theme::Sunset => "sunset",
        }
    }

    /// Inverse of [`Theme::as_str`]; unknown names fall back to Midnight.
    pub fn from_name(name: &str) -> Self {
        match name {
            "ocean" => Theme::Ocean,
            "forest" => Theme::Forest,
            "sunset" => Theme::Sunset,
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
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            Theme::Midnight => Palette {
                bg: "#0f172a",
                grid: "#1e293b",
                snake: "#22c55e",
                snake_head: "#86efac",
                food: "#ef4444",
                obstacle: "#475569",
                obstacle_edge: "#94a3b8",
                golden: "#fbbf24",
                golden_light: "#fde68a",
            },
            Theme::Ocean => Palette {
                bg: "#082f3a",
                grid: "#0e3a47",
                snake: "#2dd4bf",
                snake_head: "#99f6e4",
                food: "#fb7185",
                obstacle: "#155e6b",
                obstacle_edge: "#67e8f9",
                golden: "#fbbf24",
                golden_light: "#fde68a",
            },
            Theme::Forest => Palette {
                bg: "#14210f",
                grid: "#1e3315",
                snake: "#84cc16",
                snake_head: "#d9f99d",
                food: "#f97316",
                obstacle: "#3f6212",
                obstacle_edge: "#a3e635",
                golden: "#facc15",
                golden_light: "#fef08a",
            },
            Theme::Sunset => Palette {
                bg: "#2b1020",
                grid: "#3d1629",
                snake: "#f472b6",
                snake_head: "#fbcfe8",
                food: "#fb923c",
                obstacle: "#5b2333",
                obstacle_edge: "#fda4af",
                golden: "#fde047",
                golden_light: "#fef9c3",
            },
        }
    }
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

/// Repaint the whole board from `game` in `theme`.
pub fn draw(canvas: &HtmlCanvasElement, game: &Game, theme: Theme) {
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
    // it is applied after any resize, on every repaint.)
    let scale = hidpi_scale(web_sys::window().map_or(1.0, |w| w.device_pixel_ratio()));
    let backing_w = backing_size(width, scale);
    let backing_h = backing_size(height, scale);
    if backing_w > 0 && canvas.width() != backing_w {
        canvas.set_width(backing_w);
    }
    if backing_h > 0 && canvas.height() != backing_h {
        canvas.set_height(backing_h);
    }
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

    // Tail first, so the head paints on top of it. The body colour is set
    // once; the head (last in this order) switches styles once.
    ctx.set_fill_style_str(palette.snake);
    for (index, segment) in game.snake.iter().rev().enumerate() {
        let is_head = index + 1 == game.snake.len();
        if is_head {
            ctx.set_fill_style_str(palette.snake_head);
        }
        let inset = if is_head { 2.0 } else { 3.0 };
        ctx.fill_rect(
            f64::from(segment.x) * cell + inset,
            f64::from(segment.y) * cell + inset,
            cell - inset * 2.0,
            cell - inset * 2.0,
        );
    }

    // Eyes on the head, offset toward the direction of travel.
    if let Some(head) = game.snake.front() {
        let (dx, dy) = game.dir.delta();
        let (dx, dy) = (f64::from(dx), f64::from(dy));
        let (px, py) = (-dy, dx);
        let cx = f64::from(head.x) * cell + cell / 2.0;
        let cy = f64::from(head.y) * cell + cell / 2.0;
        ctx.set_fill_style_str(palette.bg);
        for side in [-1.0_f64, 1.0] {
            let eye_x = cx + dx * cell * 0.14 + px * side * cell * 0.16;
            let eye_y = cy + dy * cell * 0.14 + py * side * cell * 0.16;
            ctx.begin_path();
            let _ = ctx.arc(eye_x, eye_y, cell * 0.07, 0.0, std::f64::consts::TAU);
            ctx.fill();
        }
    }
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

    #[test]
    fn css_mirrors_the_palettes() {
        let css = include_str!("../style/main.css");
        for theme in Theme::ALL {
            let p = theme.palette();
            assert!(css.contains(p.bg), "{theme:?} bg missing from CSS");
            assert!(
                css.contains(p.grid),
                "{theme:?} grid/panel missing from CSS"
            );
            assert!(
                css.contains(p.snake),
                "{theme:?} snake/green missing from CSS"
            );
            assert!(css.contains(p.golden), "{theme:?} golden missing from CSS");
            if theme != Theme::Midnight {
                let selector = format!(":root[data-theme=\"{}\"]", theme.as_str());
                assert!(css.contains(&selector), "missing {selector}");
            }
        }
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
