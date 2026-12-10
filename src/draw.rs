//! Canvas painting: turn a [`Game`] snapshot into pixels.

use {
    crate::game::{CELL_PX, Game},
    wasm_bindgen::JsCast,
    web_sys::{CanvasRenderingContext2d, HtmlCanvasElement},
};

const BACKGROUND: &str = "#0f172a";
const GRID: &str = "#1e293b";
const SNAKE: &str = "#22c55e";
const SNAKE_HEAD: &str = "#86efac";
const FOOD: &str = "#ef4444";

/// Repaint the whole board from `game`.
pub fn draw(canvas: &HtmlCanvasElement, game: &Game) {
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

    ctx.set_fill_style_str(BACKGROUND);
    ctx.fill_rect(0.0, 0.0, width, height);

    ctx.set_stroke_style_str(GRID);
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

    let food_x = f64::from(game.food.x) * cell + cell / 2.0;
    let food_y = f64::from(game.food.y) * cell + cell / 2.0;
    ctx.begin_path();
    let _ = ctx.arc(food_x, food_y, cell * 0.32, 0.0, std::f64::consts::TAU);
    ctx.set_fill_style_str(FOOD);
    ctx.fill();

    // Tail first, so the head paints on top of it.
    for (index, segment) in game.snake.iter().rev().enumerate() {
        let is_head = index + 1 == game.snake.len();
        let inset = if is_head { 2.0 } else { 3.0 };
        ctx.set_fill_style_str(if is_head { SNAKE_HEAD } else { SNAKE });
        ctx.fill_rect(
            f64::from(segment.x) * cell + inset,
            f64::from(segment.y) * cell + inset,
            cell - inset * 2.0,
            cell - inset * 2.0,
        );
    }
}
