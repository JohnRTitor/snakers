//! Browser entry point: install a readable panic hook and mount the app.

mod achievements;
mod app;
mod draw;
mod game;
mod settings;

use leptos::mount::mount_to_body;

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(app::App);
}
