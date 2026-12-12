//! Pure Snake rules: no DOM, no browser APIs, so every rule here is testable
//! with a plain `cargo test` on the host.

use std::collections::VecDeque;

/// Playfield width in cells.
pub const COLS: i32 = 20;
/// Playfield height in cells.
pub const ROWS: i32 = 20;
/// Size of one cell, in canvas pixels.
pub const CELL_PX: i32 = 24;
/// Slowest slider setting.
pub const MIN_SPEED: u32 = 1;
/// Fastest slider setting.
pub const MAX_SPEED: u32 = 10;
/// Speed the game starts at.
pub const DEFAULT_SPEED: u32 = 5;
/// How often the game clock checks whether a step is due.
pub const FRAME_MS: u64 = 20;
/// Points awarded for each food eaten.
pub const SCORE_PER_FOOD: u32 = 10;
/// Points awarded for the golden bonus food (before the combo multiplier).
pub const GOLDEN_SCORE: u32 = 50;
/// Ticks a golden bonus food stays on the board before it expires.
pub const GOLDEN_TTL_TICKS: u32 = 60;
/// A golden bonus food appears after every this-many normal foods.
pub const GOLDEN_EVERY: u32 = 5;
/// Ticks the combo chain survives without eating.
pub const COMBO_WINDOW_TICKS: u32 = 60;
/// Highest multiplier a combo chain can reach.
pub const COMBO_MAX_MULTIPLIER: u32 = 5;
/// Extra speed levels the ramp can add on top of the base speed.
pub const MAX_RAMP_BONUS: u32 = 3;
/// Normal foods eaten per ramp level.
pub const FOODS_PER_RAMP_LEVEL: u32 = 5;
/// Number of Maze obstacle layouts (see `obstacles_for_layout`).
pub const MAZE_LAYOUT_COUNT: usize = 3;
/// A power-up appears after every this-many normal foods (when none is live).
pub const POWERUP_EVERY: u32 = 3;
/// Ticks a power-up stays on the board before it expires.
pub const POWERUP_TTL_TICKS: u32 = 80;
/// Ticks the slow-mo effect lasts once collected.
pub const SLOWMO_TICKS: u32 = 100;
/// Ticks the ghost effect lasts once collected.
pub const GHOST_TICKS: u32 = 80;
/// Ticks the chili effect lasts once collected.
pub const CHILI_TICKS: u32 = 60;
/// Extra speed levels while the chili effect is active.
pub const CHILI_SPEED_BONUS: u32 = 3;

/// Board size and ruleset for a [`Game`]. The grid defaults are the ones the
/// app ships with; tests use smaller boards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameConfig {
    pub cols: i32,
    pub rows: i32,
    pub mode: Mode,
    /// Base speed (slider) before the ramp; clamped to the slider range.
    pub base_speed: u32,
    /// Maze layout variant (0, 1 or 2; values wrap modulo 3). Ignored
    /// outside Maze mode.
    pub maze_layout: usize,
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            cols: COLS,
            rows: ROWS,
            mode: Mode::Classic,
            base_speed: DEFAULT_SPEED,
            maze_layout: 0,
        }
    }
}

/// What kind of round this is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Walls and your own body kill. The original rules.
    #[default]
    Classic,
    /// Leaving one edge re-enters on the opposite side. Your body still kills.
    Wrap,
    /// Classic-style rules plus one of three fixed obstacle layouts and a
    /// portal pair.
    Maze,
    /// No way to die: edges wrap and your own body is harmless.
    Zen,
}

impl Mode {
    /// Every mode, in selector order (also the `1`–`4` keyboard order).
    pub const ALL: [Mode; 4] = [Mode::Classic, Mode::Wrap, Mode::Maze, Mode::Zen];

    /// Stable name used for persistence.
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Classic => "classic",
            Mode::Wrap => "wrap",
            Mode::Maze => "maze",
            Mode::Zen => "zen",
        }
    }

    /// Inverse of [`Mode::as_str`]; unknown names fall back to Classic.
    pub fn from_name(name: &str) -> Self {
        match name {
            "wrap" => Mode::Wrap,
            "maze" => Mode::Maze,
            "zen" => Mode::Zen,
            _ => Mode::Classic,
        }
    }

    /// Short label for the mode selector.
    pub fn label(self) -> &'static str {
        match self {
            Mode::Classic => "Classic",
            Mode::Wrap => "Wrap",
            Mode::Maze => "Maze",
            Mode::Zen => "Zen",
        }
    }

    /// Whether leaving one edge re-enters on the opposite side.
    pub fn wraps(self) -> bool {
        matches!(self, Mode::Wrap | Mode::Zen)
    }

    /// Whether running into your own body is harmless.
    pub fn passes_through_self(self) -> bool {
        matches!(self, Mode::Zen)
    }
}

/// The temporary golden bonus food: worth [`GOLDEN_SCORE`] points, gone once
/// `ticks_left` steps pass without it being eaten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BonusFood {
    pub pos: Pos,
    pub ticks_left: u32,
}

/// A temporary effect granted by collecting a power-up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerKind {
    /// Halve the effective speed for a while.
    SlowMo,
    /// Pass through your own body and maze walls for a while.
    Ghost,
    /// +3 effective speed levels for a while.
    Chili,
}

impl PowerKind {
    /// Every kind, in spawn-pick order.
    pub const ALL: [PowerKind; 3] = [PowerKind::SlowMo, PowerKind::Ghost, PowerKind::Chili];

    /// Short label for the HUD badge.
    pub fn label(self) -> &'static str {
        match self {
            PowerKind::SlowMo => "Slow-mo",
            PowerKind::Ghost => "Ghost",
            PowerKind::Chili => "Chili!",
        }
    }
}

/// A power-up waiting on the board: gone once `ticks_left` steps pass
/// without it being collected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerUpItem {
    pub kind: PowerKind,
    pub pos: Pos,
    pub ticks_left: u32,
}

/// Something that happened during one [`Game::step`]. The shell reacts to
/// these (sound, recording, achievements) instead of diffing snapshots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepEvent {
    /// Normal food eaten: `points` scored at `multiplier`.
    AteFood { points: u32, multiplier: u32 },
    /// Golden bonus eaten: `points` scored at `multiplier`.
    AteBonus { points: u32, multiplier: u32 },
    /// A live golden bonus expired this tick.
    BonusExpired,
    /// A waiting power-up expired this tick.
    PowerUpExpired,
    /// A power-up was collected (no growth, no points — just its effect).
    PowerUpCollected { kind: PowerKind },
    /// The head entered a portal and exited at its pair.
    Teleported { from: Pos, to: Pos },
    /// The round ended without filling the board.
    Died,
    /// The round ended by filling every playable cell.
    Won,
}

/// Milliseconds per step at `speed` (1 = slowest, 10 = fastest).
pub fn tick_ms(speed: u32) -> u64 {
    let speed = u64::from(speed.clamp(MIN_SPEED, MAX_SPEED));
    // 240 ms at speed 1 down to 60 ms at speed 10.
    260 - speed * 20
}

/// A direction of travel, or a requested turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    /// Unit step in this direction.
    pub fn delta(self) -> (i32, i32) {
        match self {
            Dir::Up => (0, -1),
            Dir::Down => (0, 1),
            Dir::Left => (-1, 0),
            Dir::Right => (1, 0),
        }
    }

    fn opposite(self) -> Self {
        match self {
            Dir::Up => Dir::Down,
            Dir::Down => Dir::Up,
            Dir::Left => Dir::Right,
            Dir::Right => Dir::Left,
        }
    }
}

/// A cell on the playfield.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pos {
    pub x: i32,
    pub y: i32,
}

/// What the round is doing right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ready,
    Playing,
    Paused,
    GameOver,
}

/// Small deterministic PRNG (xorshift64*). Deterministic seeds are what make
/// food placement testable.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

/// One round of Snake.
#[derive(Clone, Debug)]
pub struct Game {
    /// Segments from head (front) to tail (back).
    pub snake: VecDeque<Pos>,
    pub dir: Dir,
    /// The ordinary food cell; always present while the board has a free cell.
    pub food: Pos,
    /// The golden bonus food, when one is on the board.
    pub bonus: Option<BonusFood>,
    /// The power-up waiting on the board, when one is.
    pub powerup: Option<PowerUpItem>,
    /// Ticks of slow-mo remaining (0 = inactive).
    pub slow_ticks_left: u32,
    /// Ticks of ghost remaining (0 = inactive).
    pub ghost_ticks_left: u32,
    /// Ticks of chili remaining (0 = inactive).
    pub chili_ticks_left: u32,
    /// Maze layout variant in use (0, 1 or 2).
    pub maze_layout: usize,
    /// The portal pair (Maze only; empty otherwise).
    pub portals: Vec<Pos>,
    /// Snake cells from just before the most recent step (head first),
    /// for render interpolation. Empty before the first step of a round.
    pub prev_snake: Vec<Pos>,
    pub score: u32,
    pub status: Status,
    pub cols: i32,
    pub rows: i32,
    pub mode: Mode,
    /// Fixed wall cells (Maze mode only; empty otherwise).
    pub obstacles: Vec<Pos>,
    /// Slider speed before the ramp bonus.
    pub base_speed: u32,
    /// Normal foods eaten this round; drives the ramp and the golden cadence.
    pub foods_eaten: u32,
    /// Length of the current eat chain (0 = no chain live).
    pub combo: u32,
    /// Ticks until `combo` resets to 0.
    pub combo_ticks_left: u32,
    queue: VecDeque<Dir>,
    rng: Rng,
}

impl Game {
    /// A round built from a [`GameConfig`]. `cols` must be at least 4 and
    /// `rows` at least 1 so the starting snake fits; Maze additionally needs
    /// at least 6×6 for its layout; the board is capped at 10,000 cells.
    pub fn with_config(config: GameConfig, seed: u64) -> Self {
        assert!(
            config.cols >= 4 && config.rows >= 1,
            "the playfield must fit the starting snake"
        );
        assert!(
            config.mode != Mode::Maze || (config.cols >= 6 && config.rows >= 6),
            "Maze needs at least a 6x6 board for its layout"
        );
        assert!(
            i64::from(config.cols) * i64::from(config.rows) <= 10_000,
            "the board is capped at 10000 cells"
        );
        let mut rng = Rng::new(seed);
        let snake = starting_snake(config.cols, config.rows);
        let maze_layout = config.maze_layout % MAZE_LAYOUT_COUNT;
        let obstacles = obstacles_for_layout(config.mode, config.cols, config.rows, maze_layout);
        let portals = portal_cells_for(config.mode, config.cols, config.rows, &obstacles, &snake);
        let mut occupied: Vec<Pos> = snake.iter().copied().collect();
        occupied.extend(obstacles.iter().copied());
        occupied.extend(portals.iter().copied());
        let food = random_free_cell(&mut rng, &occupied, config.cols, config.rows)
            .expect("a fresh board has free cells");
        Self {
            snake,
            dir: Dir::Right,
            food,
            bonus: None,
            powerup: None,
            slow_ticks_left: 0,
            ghost_ticks_left: 0,
            chili_ticks_left: 0,
            maze_layout,
            portals,
            prev_snake: Vec::new(),
            score: 0,
            status: Status::Ready,
            cols: config.cols,
            rows: config.rows,
            mode: config.mode,
            obstacles,
            base_speed: config.base_speed.clamp(MIN_SPEED, MAX_SPEED),
            foods_eaten: 0,
            combo: 0,
            combo_ticks_left: 0,
            queue: VecDeque::new(),
            rng,
        }
    }

    /// Switch mode and reset to `Ready` (obstacles, food and combo rebuilt).
    /// Board size and Maze layout are preserved.
    pub fn configure_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.reset();
    }

    /// Set the slider speed, clamped to the slider range.
    pub fn set_base_speed(&mut self, speed: u32) {
        self.base_speed = speed.clamp(MIN_SPEED, MAX_SPEED);
    }

    /// Speed levels added by the ramp for `foods_eaten` normal foods.
    fn ramp_bonus(foods_eaten: u32) -> u32 {
        (foods_eaten / FOODS_PER_RAMP_LEVEL).min(MAX_RAMP_BONUS)
    }

    /// The speed the clock should tick at: base speed plus the ramp (and
    /// any chili surge), clamped to the slider range, halved while slow-mo
    /// is active.
    pub fn effective_speed(&self) -> u32 {
        let mut speed = self
            .base_speed
            .saturating_add(Self::ramp_bonus(self.foods_eaten));
        if self.chili_ticks_left > 0 {
            speed = speed.saturating_add(CHILI_SPEED_BONUS);
        }
        let speed = speed.clamp(MIN_SPEED, MAX_SPEED);
        if self.slow_ticks_left > 0 {
            (speed / 2).max(MIN_SPEED)
        } else {
            speed
        }
    }

    /// Multiplier the next eat scores at (1 when no chain is live).
    pub fn multiplier(&self) -> u32 {
        if self.combo == 0 {
            1
        } else {
            self.combo.min(COMBO_MAX_MULTIPLIER)
        }
    }

    /// Pause a round in progress; a no-op in every other status. Used when
    /// the tab loses focus so the snake does not die unattended.
    pub fn pause(&mut self) {
        if self.status == Status::Playing {
            self.status = Status::Paused;
        }
    }

    /// End the round without dying or winning (used by Zen's manual
    /// save-and-finish). A no-op unless a round is in progress.
    pub fn finish(&mut self) {
        if matches!(self.status, Status::Playing | Status::Paused) {
            self.status = Status::GameOver;
        }
    }

    /// Space or the overlay button: start, pause/resume, or play again.
    pub fn primary_action(&mut self) {
        match self.status {
            Status::Ready => self.status = Status::Playing,
            Status::Playing => self.status = Status::Paused,
            Status::Paused => self.status = Status::Playing,
            Status::GameOver => self.restart(),
        }
    }

    /// Reset the round and start playing immediately.
    pub fn restart(&mut self) {
        self.reset();
        self.status = Status::Playing;
    }

    /// Queue a turn, returning whether it was accepted. Reversing into
    /// yourself is ignored, and the check is against the last *queued*
    /// direction so two fast presses cannot combine into a 180° turn. The
    /// return value lets input handlers skip reactive updates for no-ops.
    pub fn turn(&mut self, dir: Dir) -> bool {
        if self.status == Status::GameOver {
            return false;
        }
        let reference = self.queue.back().copied().unwrap_or(self.dir);
        if dir == reference || dir == reference.opposite() {
            return false;
        }
        if self.queue.len() < 2 {
            self.queue.push_back(dir);
            return true;
        }
        false
    }

    /// Advance one tick, returning everything that happened. Does nothing
    /// (and reports nothing) unless the round is playing.
    pub fn step(&mut self) -> Vec<StepEvent> {
        if self.status != Status::Playing {
            return Vec::new();
        }
        let mut events = Vec::new();
        self.prev_snake = self.snake.iter().copied().collect();
        if let Some(next) = self.queue.pop_front() {
            self.dir = next;
        }

        let head = *self.snake.front().expect("the snake is never empty");
        let (dx, dy) = self.dir.delta();
        let mut next = Pos {
            x: head.x + dx,
            y: head.y + dy,
        };

        if self.mode.wraps() {
            next.x = next.x.rem_euclid(self.cols);
            next.y = next.y.rem_euclid(self.rows);
        } else if next.x < 0 || next.y < 0 || next.x >= self.cols || next.y >= self.rows {
            self.status = Status::GameOver;
            events.push(StepEvent::Died);
            return events;
        }

        if self.obstacles.contains(&next) && self.ghost_ticks_left == 0 {
            self.status = Status::GameOver;
            events.push(StepEvent::Died);
            return events;
        }

        // On a single-row/column wrapping board the wrapped step lands back
        // on the head cell: there is nowhere to move this tick.
        if next == head {
            return events;
        }

        // Entering a portal exits at its pair, still heading the same way.
        // (Portals only exist in Maze mode; spawns avoid portals, so the
        // exit is not food — but it can be the snake's body, which the
        // collision check below still applies. The event is reported even
        // when that check is lethal.)
        if self.portals.len() == 2 && self.portals.contains(&next) {
            let dest = if next == self.portals[0] {
                self.portals[1]
            } else {
                self.portals[0]
            };
            if dest == head {
                return events;
            }
            events.push(StepEvent::Teleported {
                from: next,
                to: dest,
            });
            next = dest;
        }

        let eating_food = next == self.food;
        let eating_bonus = self.bonus.is_some_and(|bonus| bonus.pos == next);
        let eating_powerup = self.powerup.is_some_and(|item| item.pos == next);
        let eating = eating_food || eating_bonus;
        // The tail vacates its cell this tick unless the snake is growing, so
        // moving into it is legal. Zen and ghost ignore the body entirely.
        if !self.mode.passes_through_self() && self.ghost_ticks_left == 0 {
            let blocking = if eating {
                self.snake.len() - 1
            } else {
                self.snake.len().saturating_sub(2)
            };
            if self.snake.iter().skip(1).take(blocking).any(|p| *p == next) {
                self.status = Status::GameOver;
                events.push(StepEvent::Died);
                return events;
            }
        }

        self.snake.push_front(next);
        if eating {
            let points = self.register_eat(if eating_food {
                SCORE_PER_FOOD
            } else {
                GOLDEN_SCORE
            });
            events.push(if eating_food {
                StepEvent::AteFood {
                    points,
                    multiplier: self.multiplier(),
                }
            } else {
                StepEvent::AteBonus {
                    points,
                    multiplier: self.multiplier(),
                }
            });
            if eating_bonus {
                self.bonus = None;
            }
            if eating_food {
                self.foods_eaten += 1;
            }
            // Covering every playable cell wins, by either kind of food.
            // (`is_board_full` counts distinct cells: Maze obstacles are
            // unoccupiable, and Zen may overlap itself.)
            if self.is_board_full() {
                self.status = Status::GameOver;
                events.push(StepEvent::Won);
                return events;
            }
            let mut spawned_bonus = false;
            let mut spawned_powerup = false;
            if eating_food {
                // Replacement food: if the only free distinct cells are
                // held by a live bonus, power-up or portal, promote one to
                // normal food rather than ending the round — it stays
                // edible (a portal food is eaten by exiting onto it) and
                // the board can still be completed. With no such cell the
                // playable board is complete (handled above); end the round.
                match self.spawn_free_cell() {
                    Some(food) => self.food = food,
                    None => {
                        if let Some(bonus) = self.bonus.take() {
                            self.food = bonus.pos;
                        } else if let Some(item) = self.powerup.take() {
                            self.food = item.pos;
                        } else if let Some(portal) = self.portals.first().copied() {
                            self.food = portal;
                        } else {
                            self.status = Status::GameOver;
                            events.push(StepEvent::Died);
                            return events;
                        }
                    }
                }
                if self.foods_eaten % GOLDEN_EVERY == 0 && self.bonus.is_none() {
                    // `spawn_free_cell` also avoids the new `food` cell.
                    if let Some(pos) = self.spawn_free_cell() {
                        self.bonus = Some(BonusFood {
                            pos,
                            ticks_left: GOLDEN_TTL_TICKS,
                        });
                        spawned_bonus = true;
                    }
                }
                if self.foods_eaten % POWERUP_EVERY == 0 && self.powerup.is_none() {
                    // `spawn_free_cell` also avoids the new `food` cell.
                    if let Some(pos) = self.spawn_free_cell() {
                        let kind = PowerKind::ALL[self.rng.below(PowerKind::ALL.len())];
                        self.powerup = Some(PowerUpItem {
                            kind,
                            pos,
                            ticks_left: POWERUP_TTL_TICKS,
                        });
                        spawned_powerup = true;
                    }
                }
            }
            // The golden countdown runs even on ticks that eat normal food,
            // but a bonus spawned this tick keeps its full TTL until the next.
            if !eating_bonus && !spawned_bonus && self.tick_bonus() {
                events.push(StepEvent::BonusExpired);
            }
            if !spawned_powerup && self.tick_powerup() {
                events.push(StepEvent::PowerUpExpired);
            }
            self.tick_effects(None);
        } else {
            self.snake.pop_back();
            let mut granted: Option<PowerKind> = None;
            if eating_powerup {
                if let Some(item) = self.powerup.take() {
                    self.grant_powerup(item.kind);
                    events.push(StepEvent::PowerUpCollected { kind: item.kind });
                    granted = Some(item.kind);
                }
            }
            if self.tick_bonus() {
                events.push(StepEvent::BonusExpired);
            }
            if self.tick_powerup() {
                events.push(StepEvent::PowerUpExpired);
            }
            self.tick_combo();
            self.tick_effects(granted);
        }
        events
    }

    /// Score one eat: extend the chain, refresh its window, add points at the
    /// chain multiplier. Returns the points awarded.
    fn register_eat(&mut self, base_points: u32) -> u32 {
        self.combo += 1;
        self.combo_ticks_left = COMBO_WINDOW_TICKS;
        let points = base_points.saturating_mul(self.multiplier());
        self.score = self.score.saturating_add(points);
        points
    }

    fn tick_combo(&mut self) {
        if self.combo_ticks_left > 0 {
            self.combo_ticks_left -= 1;
            if self.combo_ticks_left == 0 {
                self.combo = 0;
            }
        }
    }

    /// Count the golden bonus down one tick; true when it expired.
    fn tick_bonus(&mut self) -> bool {
        let expired = match &mut self.bonus {
            Some(bonus) => {
                bonus.ticks_left = bonus.ticks_left.saturating_sub(1);
                bonus.ticks_left == 0
            }
            None => false,
        };
        if expired {
            self.bonus = None;
        }
        expired
    }

    /// Count a waiting power-up down one tick; true when it expired.
    fn tick_powerup(&mut self) -> bool {
        let expired = match &mut self.powerup {
            Some(item) => {
                item.ticks_left = item.ticks_left.saturating_sub(1);
                item.ticks_left == 0
            }
            None => false,
        };
        if expired {
            self.powerup = None;
        }
        expired
    }

    /// Start a collected power-up's effect at its full duration.
    fn grant_powerup(&mut self, kind: PowerKind) {
        match kind {
            PowerKind::SlowMo => self.slow_ticks_left = SLOWMO_TICKS,
            PowerKind::Ghost => self.ghost_ticks_left = GHOST_TICKS,
            PowerKind::Chili => self.chili_ticks_left = CHILI_TICKS,
        }
    }

    /// Count active effects down one tick (except one granted this tick).
    fn tick_effects(&mut self, granted: Option<PowerKind>) {
        if granted != Some(PowerKind::SlowMo) {
            self.slow_ticks_left = self.slow_ticks_left.saturating_sub(1);
        }
        if granted != Some(PowerKind::Ghost) {
            self.ghost_ticks_left = self.ghost_ticks_left.saturating_sub(1);
        }
        if granted != Some(PowerKind::Chili) {
            self.chili_ticks_left = self.chili_ticks_left.saturating_sub(1);
        }
    }

    /// A random cell avoiding the snake, obstacles, portals, the current
    /// food cell and any live bonus/power-up. Some exclusions are redundant
    /// for particular callers (e.g. the just-eaten food is already the
    /// head), but harmless.
    fn spawn_free_cell(&mut self) -> Option<Pos> {
        let mut occupied: Vec<Pos> = self.snake.iter().copied().collect();
        occupied.extend(self.obstacles.iter().copied());
        occupied.extend(self.portals.iter().copied());
        occupied.push(self.food);
        if let Some(bonus) = self.bonus {
            occupied.push(bonus.pos);
        }
        if let Some(item) = self.powerup {
            occupied.push(item.pos);
        }
        random_free_cell(&mut self.rng, &occupied, self.cols, self.rows)
    }

    /// True when every playable (non-obstacle) cell is covered by the
    /// snake. Counts *distinct playable* snake cells: Zen overlaps itself,
    /// and Ghost can occupy obstacle cells, neither of which may
    /// double-count. The length pre-check makes this O(1) for almost
    /// every eat (the sort only runs near a full board).
    fn is_board_full(&self) -> bool {
        let total = (i64::from(self.cols) * i64::from(self.rows)) as usize;
        let playable = total - self.obstacles.len();
        if self.snake.len() < playable {
            return false;
        }
        let mut cells: Vec<Pos> = self
            .snake
            .iter()
            .copied()
            .filter(|p| !self.obstacles.contains(p))
            .collect();
        cells.sort_by_key(|p| (p.y, p.x));
        cells.dedup();
        cells.len() >= playable
    }

    /// True when the game ended because the snake filled the board.
    pub fn is_won(&self) -> bool {
        self.status == Status::GameOver && self.is_board_full()
    }

    fn reset(&mut self) {
        self.snake = starting_snake(self.cols, self.rows);
        self.dir = Dir::Right;
        self.queue.clear();
        self.score = 0;
        self.bonus = None;
        self.powerup = None;
        self.slow_ticks_left = 0;
        self.ghost_ticks_left = 0;
        self.chili_ticks_left = 0;
        self.combo = 0;
        self.combo_ticks_left = 0;
        self.foods_eaten = 0;
        self.obstacles = obstacles_for_layout(self.mode, self.cols, self.rows, self.maze_layout);
        self.portals = portal_cells_for(
            self.mode,
            self.cols,
            self.rows,
            &self.obstacles,
            &self.snake,
        );
        self.prev_snake.clear();
        self.status = Status::Ready;
        if let Some(food) = self.spawn_free_cell() {
            self.food = food;
        }
    }
}

fn starting_snake(cols: i32, rows: i32) -> VecDeque<Pos> {
    let head = Pos {
        x: cols / 2,
        y: rows / 2,
    };
    (0..3)
        .map(|i| Pos {
            x: head.x - i,
            y: head.y,
        })
        .collect()
}

/// The fixed obstacle cells for `mode` on a `cols`×`rows` board (empty
/// unless the mode is Maze), in one of three layouts (values wrap mod 3):
/// 0 = cross bars with centre gaps, 1 = four 2×2 pillars, 2 = a hollow
/// ring with a gap in the middle of each side. Layouts are built from board
/// fractions and never touch the starting snake's cells.
fn obstacles_for_layout(mode: Mode, cols: i32, rows: i32, layout: usize) -> Vec<Pos> {
    if mode != Mode::Maze {
        return Vec::new();
    }
    let mid_x = cols / 2;
    let mid_y = rows / 2;
    // Never wall off the starting snake, even on boards too small for the
    // fractional layout to stay clear of its row.
    let start: Vec<Pos> = (0..3)
        .map(|i| Pos {
            x: mid_x - i,
            y: mid_y,
        })
        .collect();
    let mut obstacles: Vec<Pos> = Vec::new();
    let push = |p: Pos, obstacles: &mut Vec<Pos>| {
        if p.x >= 0
            && p.y >= 0
            && p.x < cols
            && p.y < rows
            && !start.contains(&p)
            && !obstacles.contains(&p)
        {
            obstacles.push(p);
        }
    };
    match layout % MAZE_LAYOUT_COUNT {
        1 => {
            for &cx in &[cols / 4, 3 * cols / 4] {
                for &cy in &[rows / 4, 3 * rows / 4] {
                    for dy in 0..2 {
                        for dx in 0..2 {
                            push(
                                Pos {
                                    x: cx + dx,
                                    y: cy + dy,
                                },
                                &mut obstacles,
                            );
                        }
                    }
                }
            }
        }
        2 => {
            // A ring inset differently from layout 0's bars (which would
            // otherwise trace the identical perimeter set).
            let (x0, x1) = (cols / 5, 4 * cols / 5);
            let (y0, y1) = (rows / 5, 4 * rows / 5);
            for x in x0..=x1 {
                if x != mid_x {
                    push(Pos { x, y: y0 }, &mut obstacles);
                    push(Pos { x, y: y1 }, &mut obstacles);
                }
            }
            for y in y0..=y1 {
                if y != mid_y {
                    push(Pos { x: x0, y }, &mut obstacles);
                    push(Pos { x: x1, y }, &mut obstacles);
                }
            }
        }
        _ => {
            for &y in &[rows / 4, 3 * rows / 4] {
                for x in cols / 4..=3 * cols / 4 {
                    if x != mid_x {
                        push(Pos { x, y }, &mut obstacles);
                    }
                }
            }
            for &x in &[cols / 4, 3 * cols / 4] {
                for y in rows / 4..=3 * rows / 4 {
                    if y != mid_y {
                        push(Pos { x, y }, &mut obstacles);
                    }
                }
            }
        }
    }
    obstacles
}

/// The portal pair for a Maze board: the playable cells nearest the two
/// opposite inner corners (empty outside Maze, or if fewer than two
/// playable cells exist).
fn portal_cells_for(
    mode: Mode,
    cols: i32,
    rows: i32,
    obstacles: &[Pos],
    snake: &VecDeque<Pos>,
) -> Vec<Pos> {
    if mode != Mode::Maze {
        return Vec::new();
    }
    let free: Vec<Pos> = (0..rows)
        .flat_map(|y| (0..cols).map(move |x| Pos { x, y }))
        .filter(|p| !obstacles.contains(p) && !snake.contains(p))
        .collect();
    if free.len() < 2 {
        return Vec::new();
    }
    let anchors = [
        Pos { x: 1, y: 1 },
        Pos {
            x: cols - 2,
            y: rows - 2,
        },
    ];
    let mut chosen: Vec<Pos> = Vec::new();
    for anchor in anchors {
        if let Some(best) = free
            .iter()
            .filter(|p| !chosen.contains(p))
            .min_by_key(|p| (p.x - anchor.x).pow(2) + (p.y - anchor.y).pow(2))
        {
            chosen.push(*best);
        }
    }
    chosen
}

/// Pick a uniformly random cell not in `occupied`. Two allocation-free
/// scans: count the free cells, then walk to the picked index in row-major
/// order. Duplicates in `occupied` are harmless.
pub fn random_free_cell(rng: &mut Rng, occupied: &[Pos], cols: i32, rows: i32) -> Option<Pos> {
    let free_count = (0..rows)
        .flat_map(|y| (0..cols).map(move |x| Pos { x, y }))
        .filter(|cell| !occupied.contains(cell))
        .count();
    if free_count == 0 {
        return None;
    }
    let mut pick = rng.below(free_count);
    for y in 0..rows {
        for x in 0..cols {
            let cell = Pos { x, y };
            if occupied.contains(&cell) {
                continue;
            }
            if pick == 0 {
                return Some(cell);
            }
            pick -= 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> Game {
        Game::with_config(
            GameConfig {
                cols: 8,
                rows: 8,
                ..GameConfig::default()
            },
            42,
        )
    }

    fn head(g: &Game) -> Pos {
        *g.snake.front().unwrap()
    }

    #[test]
    fn new_game_starts_ready_with_three_segments_and_food_off_the_snake() {
        let g = game();
        assert_eq!(g.status, Status::Ready);
        assert_eq!(g.snake.len(), 3);
        assert_eq!(g.score, 0);
        assert!(!g.snake.contains(&g.food));
    }

    #[test]
    fn does_not_move_before_starting_or_while_paused() {
        let mut g = game();
        let before = head(&g);
        g.step();
        assert_eq!(head(&g), before);

        g.primary_action(); // start
        g.step();
        assert_ne!(head(&g), before);

        g.primary_action(); // pause
        let paused = head(&g);
        g.step();
        assert_eq!(head(&g), paused);
        assert_eq!(g.status, Status::Paused);
    }

    #[test]
    fn moves_one_cell_in_the_current_direction() {
        let mut g = game();
        g.status = Status::Playing;
        let h = head(&g);
        g.step();
        assert_eq!(head(&g), Pos { x: h.x + 1, y: h.y });
    }

    #[test]
    fn ignores_a_direct_reversal() {
        let mut g = game();
        g.status = Status::Playing;
        g.turn(Dir::Left);
        g.step();
        assert_eq!(g.dir, Dir::Right);
    }

    #[test]
    fn two_quick_turns_queue_instead_of_reversing() {
        let mut g = game();
        g.status = Status::Playing;
        g.turn(Dir::Up);
        g.turn(Dir::Left); // legal after Up, a reversal relative to the current Right
        g.step();
        assert_eq!(g.dir, Dir::Up);
        g.step();
        assert_eq!(g.dir, Dir::Left);
    }

    #[test]
    fn every_direct_reversal_is_ignored() {
        for (current, reverse) in [
            (Dir::Up, Dir::Down),
            (Dir::Down, Dir::Up),
            (Dir::Left, Dir::Right),
            (Dir::Right, Dir::Left),
        ] {
            let mut g = game();
            g.status = Status::Playing;
            g.dir = current;
            g.turn(reverse);
            g.step();
            assert_eq!(g.dir, current, "{current:?} -> {reverse:?} must be ignored");
        }
    }

    #[test]
    fn queued_turns_cannot_fold_into_a_reversal() {
        let mut g = game();
        g.status = Status::Playing;
        // Facing Right: Up queued, then Down reverses the *queued* Up and
        // must be rejected (not folded into Right -> Up -> Down).
        g.turn(Dir::Up);
        g.turn(Dir::Down);
        g.step();
        assert_eq!(g.dir, Dir::Up);
        g.step();
        assert_eq!(g.dir, Dir::Up);
    }

    #[test]
    fn a_third_rapid_input_is_dropped_at_the_queue_cap() {
        let mut g = game();
        g.status = Status::Playing;
        g.turn(Dir::Up);
        g.turn(Dir::Left);
        g.turn(Dir::Down); // legal after Left, but the queue holds two
        g.step();
        assert_eq!(g.dir, Dir::Up);
        g.step();
        assert_eq!(g.dir, Dir::Left);
        g.step();
        assert_eq!(g.dir, Dir::Left, "the third turn was dropped");
    }

    #[test]
    fn restart_clears_queued_turns() {
        let mut g = game();
        g.status = Status::Playing;
        g.turn(Dir::Up);
        g.restart();
        g.step();
        assert_eq!(g.dir, Dir::Right);
    }

    #[test]
    fn turns_do_not_queue_after_game_over() {
        let mut g = game();
        g.status = Status::GameOver;
        assert!(!g.turn(Dir::Up));
        assert!(!g.turn(Dir::Down));
        // `dir` never changes from queuing alone, so check the queue itself.
        assert!(g.queue.is_empty());
        assert_eq!(g.dir, Dir::Right);
    }

    #[test]
    fn repeated_same_direction_does_not_consume_the_queue() {
        let mut g = game();
        g.status = Status::Playing;
        assert!(!g.turn(Dir::Right)); // same as current
        assert!(g.turn(Dir::Up));
        assert!(!g.turn(Dir::Up)); // same as queued
        assert!(g.turn(Dir::Left)); // the slot was not wasted
        g.step();
        assert_eq!(g.dir, Dir::Up);
        g.step();
        assert_eq!(g.dir, Dir::Left);
    }

    #[test]
    fn a_rejected_reversal_does_not_consume_queue_capacity() {
        let mut g = game();
        g.status = Status::Playing;
        assert!(g.turn(Dir::Up));
        assert!(!g.turn(Dir::Down)); // reversal of the queued Up
        assert!(g.turn(Dir::Left)); // must still fit
        g.step();
        assert_eq!(g.dir, Dir::Up);
        g.step();
        assert_eq!(g.dir, Dir::Left);
    }

    #[test]
    fn pause_neither_moves_nor_loses_the_queued_turn() {
        let mut g = game();
        g.status = Status::Playing;
        g.primary_action(); // pause
        let before = head(&g);
        g.turn(Dir::Up);
        assert_eq!(g.step(), Vec::new());
        assert_eq!(head(&g), before);
        g.primary_action(); // resume
        g.step();
        assert_eq!(g.dir, Dir::Up);
    }

    #[test]
    fn eating_grows_the_snake_and_scores() {
        let mut g = game();
        g.status = Status::Playing;
        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        let len = g.snake.len();
        g.step();
        assert_eq!(g.snake.len(), len + 1);
        assert_eq!(g.score, SCORE_PER_FOOD);
        assert!(!g.snake.contains(&g.food));
    }

    #[test]
    fn hitting_a_wall_ends_the_game() {
        let mut g = game();
        g.status = Status::Playing;
        g.snake.clear();
        g.snake.push_back(Pos {
            x: g.cols - 1,
            y: 0,
        });
        g.step();
        assert_eq!(g.status, Status::GameOver);
    }

    #[test]
    fn hitting_the_body_ends_the_game() {
        let mut g = game();
        g.status = Status::Playing;
        g.dir = Dir::Down;
        g.snake.clear();
        for p in [
            Pos { x: 4, y: 4 },
            Pos { x: 4, y: 5 },
            Pos { x: 5, y: 5 },
            Pos { x: 5, y: 4 },
        ] {
            g.snake.push_back(p);
        }
        assert_eq!(g.step(), vec![StepEvent::Died]);
        assert_eq!(g.status, Status::GameOver);
    }

    #[test]
    fn moving_into_the_vacating_tail_is_legal() {
        let mut g = game();
        g.status = Status::Playing;
        g.dir = Dir::Right;
        g.food = Pos { x: 0, y: 0 };
        g.snake.clear();
        for p in [
            Pos { x: 4, y: 4 },
            Pos { x: 4, y: 5 },
            Pos { x: 5, y: 5 },
            Pos { x: 5, y: 4 },
        ] {
            g.snake.push_back(p);
        }
        g.step();
        assert_eq!(g.status, Status::Playing);
        assert_eq!(head(&g), Pos { x: 5, y: 4 });
    }

    #[test]
    fn food_never_spawns_on_the_snake() {
        let g = game();
        let mut rng = Rng::new(7);
        let occupied: Vec<Pos> = g.snake.iter().copied().collect();
        for _ in 0..100 {
            let food = random_free_cell(&mut rng, &occupied, g.cols, g.rows).unwrap();
            assert!(!g.snake.contains(&food));
        }
    }

    fn config_game(mode: Mode) -> Game {
        Game::with_config(
            GameConfig {
                cols: 8,
                rows: 8,
                mode,
                ..GameConfig::default()
            },
            42,
        )
    }

    #[test]
    fn mode_names_round_trip_and_unknown_is_classic() {
        for mode in Mode::ALL {
            assert_eq!(Mode::from_name(mode.as_str()), mode);
        }
        // Pin the persisted literals: renaming both directions together must
        // not silently orphan stored settings/leaderboards.
        assert_eq!(Mode::Classic.as_str(), "classic");
        assert_eq!(Mode::Wrap.as_str(), "wrap");
        assert_eq!(Mode::Maze.as_str(), "maze");
        assert_eq!(Mode::Zen.as_str(), "zen");
        assert_eq!(Mode::from_name(""), Mode::Classic);
        assert_eq!(Mode::from_name("OCEAN"), Mode::Classic);
        assert_eq!(Mode::from_name(" ocean"), Mode::Classic);
        assert_eq!(Mode::from_name("nope"), Mode::Classic);
        assert_eq!(GameConfig::default().mode, Mode::Classic);
        assert_eq!(GameConfig::default().base_speed, DEFAULT_SPEED);
    }

    #[test]
    fn wrap_mode_wraps_around_the_edges() {
        let mut g = config_game(Mode::Wrap);
        g.status = Status::Playing;
        g.dir = Dir::Right;
        g.food = Pos { x: 0, y: 0 };
        g.snake.clear();
        g.snake.push_back(Pos {
            x: g.cols - 1,
            y: 3,
        });
        g.step();
        assert_eq!(g.status, Status::Playing);
        assert_eq!(head(&g), Pos { x: 0, y: 3 });

        g.dir = Dir::Up;
        g.snake.clear();
        g.snake.push_back(Pos { x: 2, y: 0 });
        g.step();
        assert_eq!(
            head(&g),
            Pos {
                x: 2,
                y: g.rows - 1
            }
        );

        g.dir = Dir::Left;
        g.snake.clear();
        g.snake.push_back(Pos { x: 0, y: 2 });
        g.step();
        assert_eq!(
            head(&g),
            Pos {
                x: g.cols - 1,
                y: 2
            }
        );

        g.dir = Dir::Down;
        g.snake.clear();
        g.snake.push_back(Pos {
            x: 2,
            y: g.rows - 1,
        });
        g.step();
        assert_eq!(head(&g), Pos { x: 2, y: 0 });
    }

    #[test]
    fn maze_mode_has_obstacles_clear_of_the_snake_and_food() {
        let g = config_game(Mode::Maze);
        assert!(!g.obstacles.is_empty());
        for obstacle in &g.obstacles {
            assert!(!g.snake.contains(obstacle));
            assert_ne!(*obstacle, g.food);
        }
        assert!(config_game(Mode::Classic).obstacles.is_empty());
        assert!(config_game(Mode::Wrap).obstacles.is_empty());
        assert!(config_game(Mode::Zen).obstacles.is_empty());
    }

    #[test]
    fn hitting_an_obstacle_ends_the_game() {
        let mut g = config_game(Mode::Maze);
        g.status = Status::Playing;
        let obstacle = *g.obstacles.first().unwrap();
        g.snake.clear();
        g.snake.push_back(Pos {
            x: obstacle.x - 1,
            y: obstacle.y,
        });
        g.dir = Dir::Right;
        g.food = Pos { x: 0, y: 0 };
        assert_eq!(g.step(), vec![StepEvent::Died]);
        assert_eq!(g.status, Status::GameOver);
    }

    #[test]
    fn food_never_spawns_on_obstacles() {
        let g = config_game(Mode::Maze);
        let mut rng = Rng::new(11);
        let mut occupied: Vec<Pos> = g.snake.iter().copied().collect();
        occupied.extend(g.obstacles.iter().copied());
        for _ in 0..100 {
            let cell = random_free_cell(&mut rng, &occupied, g.cols, g.rows).unwrap();
            assert!(!g.obstacles.contains(&cell));
        }
    }

    #[test]
    fn zen_mode_survives_its_own_body_and_the_edges() {
        let mut g = config_game(Mode::Zen);
        g.status = Status::Playing;
        g.dir = Dir::Down;
        g.food = Pos { x: 0, y: 0 };
        g.snake.clear();
        for p in [
            Pos { x: 4, y: 4 },
            Pos { x: 4, y: 5 },
            Pos { x: 5, y: 5 },
            Pos { x: 5, y: 4 },
        ] {
            g.snake.push_back(p);
        }
        g.step();
        assert_eq!(g.status, Status::Playing);

        g.snake.clear();
        g.snake.push_back(Pos {
            x: g.cols - 1,
            y: 2,
        });
        g.dir = Dir::Right;
        g.step();
        assert_eq!(g.status, Status::Playing);
        assert_eq!(head(&g), Pos { x: 0, y: 2 });
    }

    #[test]
    fn golden_food_spawns_after_every_fifth_food() {
        let mut g = game();
        g.status = Status::Playing;
        g.foods_eaten = GOLDEN_EVERY - 1;
        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        let bonus = g.bonus.expect("the fifth food spawns a golden bonus");
        assert_eq!(bonus.ticks_left, GOLDEN_TTL_TICKS);
        assert!(!g.snake.contains(&bonus.pos));
        assert_ne!(bonus.pos, g.food);
    }

    #[test]
    fn eating_golden_food_scores_the_bonus_and_clears_it() {
        let mut g = game();
        g.status = Status::Playing;
        let h = head(&g);
        let target = Pos { x: h.x + 1, y: h.y };
        g.food = Pos { x: 0, y: 0 };
        g.bonus = Some(BonusFood {
            pos: target,
            ticks_left: GOLDEN_TTL_TICKS,
        });
        let len = g.snake.len();
        g.step();
        assert_eq!(g.bonus, None);
        assert_eq!(g.snake.len(), len + 1);
        assert_eq!(g.score, GOLDEN_SCORE);
    }

    #[test]
    fn golden_food_expires() {
        let mut g = game();
        g.status = Status::Playing;
        g.food = Pos { x: 0, y: 0 };
        g.bonus = Some(BonusFood {
            pos: Pos { x: 0, y: 1 },
            ticks_left: 1,
        });
        g.step();
        assert_eq!(g.bonus, None);
    }

    #[test]
    fn chained_eats_raise_the_multiplier() {
        let mut g = game();
        g.status = Status::Playing;
        assert_eq!(g.multiplier(), 1);

        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        assert_eq!(g.score, SCORE_PER_FOOD);
        assert_eq!(g.combo, 1);

        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        assert_eq!(g.combo, 2);
        assert_eq!(g.multiplier(), 2);
        assert_eq!(g.score, SCORE_PER_FOOD + 2 * SCORE_PER_FOOD);
    }

    #[test]
    fn combo_expires_after_its_window() {
        let mut g = game();
        g.status = Status::Playing;
        g.food = Pos { x: 0, y: 0 };
        g.combo = 3;
        g.combo_ticks_left = 1;
        g.step();
        assert_eq!(g.combo, 0);
        assert_eq!(g.combo_ticks_left, 0);
        assert_eq!(g.multiplier(), 1);
    }

    #[test]
    fn speed_ramp_adds_levels_and_stays_in_range() {
        let mut g = game();
        g.base_speed = 5;
        g.foods_eaten = 0;
        assert_eq!(g.effective_speed(), 5);
        g.foods_eaten = 4;
        assert_eq!(g.effective_speed(), 5);
        g.foods_eaten = FOODS_PER_RAMP_LEVEL;
        assert_eq!(g.effective_speed(), 6);
        g.foods_eaten = 9;
        assert_eq!(g.effective_speed(), 6);
        g.foods_eaten = 14;
        assert_eq!(g.effective_speed(), 7);
        g.foods_eaten = 15;
        assert_eq!(g.effective_speed(), 8);
        g.foods_eaten = 10_000;
        assert_eq!(g.effective_speed(), 5 + MAX_RAMP_BONUS);

        g.base_speed = MAX_SPEED;
        assert_eq!(g.effective_speed(), MAX_SPEED);
        g.set_base_speed(0);
        assert_eq!(g.base_speed, MIN_SPEED);
        g.set_base_speed(99);
        assert_eq!(g.base_speed, MAX_SPEED);
    }

    #[test]
    fn pause_only_pauses_a_round_in_progress() {
        let mut g = game();
        g.pause();
        assert_eq!(g.status, Status::Ready);
        g.status = Status::Playing;
        g.pause();
        assert_eq!(g.status, Status::Paused);
        g.pause();
        assert_eq!(g.status, Status::Paused);
        g.status = Status::GameOver;
        g.pause();
        assert_eq!(g.status, Status::GameOver);
    }

    #[test]
    fn restart_clears_combo_bonus_and_ramp_progress() {
        let mut g = config_game(Mode::Maze);
        g.status = Status::Playing;
        g.score = 120;
        g.combo = 4;
        g.combo_ticks_left = 30;
        g.foods_eaten = 9;
        g.bonus = Some(BonusFood {
            pos: Pos { x: 0, y: 0 },
            ticks_left: 10,
        });
        g.restart();
        assert_eq!(g.score, 0);
        assert_eq!(g.combo, 0);
        assert_eq!(g.combo_ticks_left, 0);
        assert_eq!(g.foods_eaten, 0);
        assert_eq!(g.bonus, None);
        assert!(!g.obstacles.is_empty());
    }

    #[test]
    fn configure_mode_rebuilds_obstacles_and_returns_to_ready() {
        let mut g = config_game(Mode::Classic);
        g.status = Status::Playing;
        g.score = 90;
        g.combo = 3;
        g.combo_ticks_left = 12;
        g.foods_eaten = 7;
        g.bonus = Some(BonusFood {
            pos: Pos { x: 0, y: 0 },
            ticks_left: 5,
        });
        g.configure_mode(Mode::Maze);
        assert_eq!(g.score, 0);
        assert_eq!(g.combo, 0);
        assert_eq!(g.combo_ticks_left, 0);
        assert_eq!(g.foods_eaten, 0);
        assert_eq!(g.bonus, None);
        assert!(!g.snake.contains(&g.food));
        assert!(!g.obstacles.contains(&g.food));
        assert_eq!(g.mode, Mode::Maze);
        assert_eq!(g.status, Status::Ready);
        assert!(!g.obstacles.is_empty());
        g.configure_mode(Mode::Wrap);
        assert_eq!(g.mode, Mode::Wrap);
        assert!(g.obstacles.is_empty());
        assert!(g.mode.wraps());
    }

    #[test]
    fn filling_the_board_is_a_win() {
        let mut g = Game::with_config(
            GameConfig {
                cols: 4,
                rows: 3,
                ..GameConfig::default()
            },
            9,
        );
        g.status = Status::Playing;
        g.dir = Dir::Right;
        let free = Pos { x: 3, y: 2 };
        let head = Pos { x: 2, y: 2 };
        g.food = free;
        g.snake.clear();
        g.snake.push_back(head);
        for y in 0..3 {
            for x in 0..4 {
                let p = Pos { x, y };
                if p != free && p != head {
                    g.snake.push_back(p);
                }
            }
        }
        assert_eq!(g.snake.len(), 11);
        g.step();
        assert_eq!(g.status, Status::GameOver);
        assert!(g.is_won());
    }

    #[test]
    fn speed_maps_to_monotonic_tick_times() {
        assert!(tick_ms(MIN_SPEED) > tick_ms(DEFAULT_SPEED));
        assert!(tick_ms(DEFAULT_SPEED) > tick_ms(MAX_SPEED));
        assert_eq!(tick_ms(0), tick_ms(MIN_SPEED));
        assert_eq!(tick_ms(99), tick_ms(MAX_SPEED));
        assert_eq!(tick_ms(MAX_SPEED), 60);
    }

    #[test]
    fn restart_resets_score_and_snake() {
        let mut g = game();
        g.status = Status::Playing;
        g.score = 120;
        g.snake.pop_back();
        g.restart();
        assert_eq!(g.score, 0);
        assert_eq!(g.snake.len(), 3);
        assert_eq!(g.status, Status::Playing);
    }

    #[test]
    fn maze_filling_every_playable_cell_is_a_win() {
        let mut g = Game::with_config(
            GameConfig {
                cols: 6,
                rows: 6,
                mode: Mode::Maze,
                ..GameConfig::default()
            },
            5,
        );
        g.status = Status::Playing;
        g.dir = Dir::Right;
        // Find a playable food cell whose left neighbour is also playable
        // (and which is not a portal, or the head would teleport off it).
        let cell = |x: i32, y: i32| Pos { x, y };
        let target = (0..g.rows)
            .flat_map(|y| (1..g.cols).map(move |x| cell(x, y)))
            .find(|p| {
                !g.obstacles.contains(p)
                    && !g.portals.contains(p)
                    && !g.obstacles.contains(&cell(p.x - 1, p.y))
            })
            .expect("the maze has a playable cell with a playable left neighbour");
        let head_pos = cell(target.x - 1, target.y);
        g.food = target;
        g.snake.clear();
        g.snake.push_back(head_pos);
        for y in 0..g.rows {
            for x in 0..g.cols {
                let p = cell(x, y);
                if p != target && p != head_pos && !g.obstacles.contains(&p) {
                    g.snake.push_back(p);
                }
            }
        }
        assert_eq!(
            g.step(),
            vec![
                StepEvent::AteFood {
                    points: SCORE_PER_FOOD,
                    multiplier: 1
                },
                StepEvent::Won
            ]
        );
        assert_eq!(g.status, Status::GameOver);
        assert!(g.is_won());
    }

    #[test]
    fn eating_food_with_live_golden_on_last_free_cell_does_not_end_the_game() {
        let mut g = Game::with_config(
            GameConfig {
                cols: 4,
                rows: 3,
                ..GameConfig::default()
            },
            9,
        );
        g.status = Status::Playing;
        g.dir = Dir::Right;
        let food = Pos { x: 3, y: 2 };
        let bonus_pos = Pos { x: 3, y: 1 };
        let head_pos = Pos { x: 2, y: 2 };
        g.food = food;
        g.bonus = Some(BonusFood {
            pos: bonus_pos,
            ticks_left: 30,
        });
        g.snake.clear();
        g.snake.push_back(head_pos);
        for y in 0..3 {
            for x in 0..4 {
                let p = Pos { x, y };
                if p != food && p != bonus_pos && p != head_pos {
                    g.snake.push_back(p);
                }
            }
        }
        assert_eq!(
            g.step(),
            vec![StepEvent::AteFood {
                points: SCORE_PER_FOOD,
                multiplier: 1
            }]
        );
        // The bonus cell is promoted to normal food; the round continues.
        assert_eq!(g.status, Status::Playing);
        assert_eq!(g.food, bonus_pos);
        assert_eq!(g.bonus, None);
        g.dir = Dir::Up;
        g.step();
        assert_eq!(g.status, Status::GameOver);
        assert!(g.is_won());
    }

    #[test]
    fn zen_snake_length_with_duplicates_is_not_a_win() {
        let mut g = Game::with_config(
            GameConfig {
                cols: 4,
                rows: 3,
                mode: Mode::Zen,
                ..GameConfig::default()
            },
            9,
        );
        g.status = Status::Playing;
        g.dir = Dir::Right;
        let free = Pos { x: 0, y: 0 };
        let food = Pos { x: 3, y: 2 };
        let head_pos = Pos { x: 2, y: 2 };
        g.food = food;
        g.snake.clear();
        g.snake.push_back(head_pos);
        for y in 0..3 {
            for x in 0..4 {
                let p = Pos { x, y };
                if p != food && p != free && p != head_pos {
                    g.snake.push_back(p);
                }
            }
        }
        g.snake.push_back(Pos { x: 1, y: 1 }); // duplicate segment
        assert_eq!(g.snake.len(), 11);
        g.step();
        // Length is now the whole board (12) but one cell is still free.
        assert_eq!(g.snake.len(), 12);
        assert_eq!(g.status, Status::Playing);
        assert!(!g.is_won());
    }

    #[test]
    fn combo_multiplier_caps_at_times_five() {
        assert_eq!(Game::with_config(GameConfig::default(), 1).multiplier(), 1);
        let mut g = game();
        for (combo, expected) in [(0_u32, 1_u32), (1, 1), (5, 5), (6, 5), (u32::MAX, 5)] {
            g.combo = combo;
            assert_eq!(g.multiplier(), expected);
        }

        g.combo = 4;
        g.combo_ticks_left = 30;
        g.status = Status::Playing;
        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        assert_eq!(g.combo, 5);
        assert_eq!(g.score, 50);
        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        assert_eq!(g.combo, 6);
        assert_eq!(g.multiplier(), 5);
        assert_eq!(g.score, 100);
    }

    #[test]
    fn golden_eat_uses_combo_multiplier_and_does_not_count_toward_ramp() {
        let mut g = game();
        g.status = Status::Playing;
        g.combo = 4;
        g.combo_ticks_left = 30;
        g.foods_eaten = 3;
        let speed_before = g.effective_speed();
        let h = head(&g);
        g.food = Pos { x: 0, y: 0 };
        g.bonus = Some(BonusFood {
            pos: Pos { x: h.x + 1, y: h.y },
            ticks_left: GOLDEN_TTL_TICKS,
        });
        g.step();
        assert_eq!(g.combo, 5);
        assert_eq!(g.score, 250);
        assert_eq!(g.foods_eaten, 3);
        assert_eq!(g.effective_speed(), speed_before);
    }

    #[test]
    fn fifth_food_does_not_replace_a_live_golden() {
        let mut g = game();
        g.status = Status::Playing;
        g.foods_eaten = GOLDEN_EVERY - 1;
        let bonus_pos = Pos { x: 0, y: 0 };
        g.bonus = Some(BonusFood {
            pos: bonus_pos,
            ticks_left: 30,
        });
        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        let bonus = g.bonus.expect("the live golden is untouched");
        assert_eq!(bonus.pos, bonus_pos);
        assert_eq!(bonus.ticks_left, 29);
        assert_ne!(g.food, bonus_pos);
    }

    #[test]
    fn golden_respawns_on_tenth_food() {
        let mut g = game();
        g.status = Status::Playing;
        g.foods_eaten = 9;
        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        assert!(g.bonus.is_some());
    }

    #[test]
    fn maze_spawns_clear_of_snake_obstacles_and_each_other() {
        let mut g = config_game(Mode::Maze);
        g.status = Status::Playing;
        g.foods_eaten = GOLDEN_EVERY - 1;
        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        let bonus = g.bonus.expect("fifth food spawns a golden");
        assert!(!g.snake.contains(&bonus.pos));
        assert!(!g.obstacles.contains(&bonus.pos));
        assert_ne!(bonus.pos, g.food);
        assert!(!g.obstacles.contains(&g.food));
        assert!(!g.snake.contains(&g.food));
    }

    #[test]
    fn random_free_cell_returns_the_only_free_cell_and_none_when_full() {
        let only = Pos { x: 1, y: 1 };
        let occupied: Vec<Pos> = (0..3)
            .flat_map(|y| (0..4).map(move |x| Pos { x, y }))
            .filter(|p| *p != only)
            .collect();
        for seed in 0..10 {
            let mut rng = Rng::new(seed);
            assert_eq!(random_free_cell(&mut rng, &occupied, 4, 3), Some(only));
        }
        let full: Vec<Pos> = (0..3)
            .flat_map(|y| (0..4).map(move |x| Pos { x, y }))
            .collect();
        let mut rng = Rng::new(3);
        assert_eq!(random_free_cell(&mut rng, &full, 4, 3), None);
    }

    #[test]
    fn wrap_mode_dies_on_its_own_body() {
        let mut g = config_game(Mode::Wrap);
        g.status = Status::Playing;
        g.dir = Dir::Down;
        g.food = Pos { x: 0, y: 0 };
        g.snake.clear();
        for p in [
            Pos { x: 4, y: 4 },
            Pos { x: 4, y: 5 },
            Pos { x: 5, y: 5 },
            Pos { x: 5, y: 4 },
        ] {
            g.snake.push_back(p);
        }
        assert_eq!(g.step(), vec![StepEvent::Died]);
        assert_eq!(g.status, Status::GameOver);
    }

    #[test]
    fn maze_mode_dies_at_the_wall() {
        let mut g = config_game(Mode::Maze);
        g.status = Status::Playing;
        g.dir = Dir::Right;
        g.food = Pos { x: 0, y: 0 };
        g.snake.clear();
        g.snake.push_back(Pos {
            x: g.cols - 1,
            y: 0,
        });
        g.step();
        assert_eq!(g.status, Status::GameOver);
    }

    #[test]
    fn wrap_mode_eating_across_the_seam_grows_and_scores() {
        let mut g = config_game(Mode::Wrap);
        g.status = Status::Playing;
        g.dir = Dir::Right;
        g.snake.clear();
        g.snake.push_back(Pos { x: 7, y: 3 });
        g.food = Pos { x: 0, y: 3 };
        g.step();
        assert_eq!(g.status, Status::Playing);
        assert_eq!(head(&g), Pos { x: 0, y: 3 });
        assert_eq!(g.snake.len(), 2);
        assert_eq!(g.score, SCORE_PER_FOOD);
    }

    #[test]
    fn combo_survives_until_window_fully_lapses_and_refreshes_on_eat() {
        let mut g = game();
        g.status = Status::Playing;
        g.food = Pos { x: 0, y: 0 };
        g.combo = 2;
        g.combo_ticks_left = 2;
        g.step();
        assert_eq!(g.combo, 2);
        assert_eq!(g.combo_ticks_left, 1);

        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        assert_eq!(g.combo, 3);
        assert_eq!(g.combo_ticks_left, COMBO_WINDOW_TICKS);
    }

    #[test]
    fn golden_ttl_counts_down_but_survives_above_zero() {
        let mut g = game();
        g.status = Status::Playing;
        g.food = Pos { x: 0, y: 0 };
        g.bonus = Some(BonusFood {
            pos: Pos { x: 0, y: 1 },
            ticks_left: 2,
        });
        g.step();
        assert_eq!(
            g.bonus,
            Some(BonusFood {
                pos: Pos { x: 0, y: 1 },
                ticks_left: 1
            })
        );
    }

    #[test]
    fn with_config_clamps_base_speed() {
        let low = Game::with_config(
            GameConfig {
                base_speed: 0,
                ..GameConfig::default()
            },
            1,
        );
        assert_eq!(low.base_speed, MIN_SPEED);
        let high = Game::with_config(
            GameConfig {
                base_speed: 99,
                ..GameConfig::default()
            },
            1,
        );
        assert_eq!(high.base_speed, MAX_SPEED);
    }

    #[test]
    fn score_saturates_instead_of_overflowing() {
        let mut g = game();
        g.status = Status::Playing;
        g.score = u32::MAX;
        g.combo = 5;
        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        assert_eq!(g.score, u32::MAX);
    }

    #[test]
    fn single_row_wrap_board_does_not_duplicate_the_head() {
        let mut g = Game::with_config(
            GameConfig {
                cols: 8,
                rows: 1,
                mode: Mode::Wrap,
                ..GameConfig::default()
            },
            42,
        );
        g.status = Status::Playing;
        g.dir = Dir::Up;
        g.food = Pos { x: 0, y: 0 };
        g.snake.clear();
        g.snake.push_back(Pos { x: 4, y: 0 });
        assert_eq!(g.step(), Vec::<StepEvent>::new());
        assert_eq!(g.status, Status::Playing);
        assert_eq!(g.snake.len(), 1);
        assert_eq!(head(&g), Pos { x: 4, y: 0 });
    }

    #[test]
    #[should_panic]
    fn too_narrow_board_panics() {
        let _ = Game::with_config(
            GameConfig {
                cols: 3,
                rows: 8,
                ..GameConfig::default()
            },
            1,
        );
    }

    #[test]
    #[should_panic]
    fn tiny_maze_board_panics() {
        let _ = Game::with_config(
            GameConfig {
                cols: 4,
                rows: 1,
                mode: Mode::Maze,
                ..GameConfig::default()
            },
            1,
        );
    }

    #[test]
    fn step_reports_nothing_when_not_playing_or_merely_moving() {
        let mut g = game();
        assert_eq!(g.step(), Vec::<StepEvent>::new());
        g.status = Status::Playing;
        g.food = Pos { x: 0, y: 0 };
        assert_eq!(g.step(), Vec::<StepEvent>::new());
        g.status = Status::Paused;
        assert_eq!(g.step(), Vec::<StepEvent>::new());
    }

    #[test]
    fn step_reports_eats_with_points_and_multiplier() {
        let mut g = game();
        g.status = Status::Playing;
        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        assert_eq!(
            g.step(),
            vec![StepEvent::AteFood {
                points: SCORE_PER_FOOD,
                multiplier: 1
            }]
        );
        let h = head(&g);
        g.food = Pos { x: 0, y: 0 };
        g.bonus = Some(BonusFood {
            pos: Pos { x: h.x + 1, y: h.y },
            ticks_left: GOLDEN_TTL_TICKS,
        });
        assert_eq!(
            g.step(),
            vec![StepEvent::AteBonus {
                points: 2 * GOLDEN_SCORE,
                multiplier: 2
            }]
        );
    }

    #[test]
    fn step_reports_bonus_expiry() {
        let mut g = game();
        g.status = Status::Playing;
        g.food = Pos { x: 0, y: 0 };
        g.bonus = Some(BonusFood {
            pos: Pos { x: 0, y: 1 },
            ticks_left: 1,
        });
        assert_eq!(g.step(), vec![StepEvent::BonusExpired]);
    }

    #[test]
    fn step_reports_death_and_win() {
        let mut g = game();
        g.status = Status::Playing;
        g.snake.clear();
        g.snake.push_back(Pos {
            x: g.cols - 1,
            y: 0,
        });
        assert_eq!(g.step(), vec![StepEvent::Died]);

        let mut g = Game::with_config(
            GameConfig {
                cols: 4,
                rows: 3,
                ..GameConfig::default()
            },
            9,
        );
        g.status = Status::Playing;
        g.dir = Dir::Right;
        let free = Pos { x: 3, y: 2 };
        let head_pos = Pos { x: 2, y: 2 };
        g.food = free;
        g.snake.clear();
        g.snake.push_back(head_pos);
        for y in 0..3 {
            for x in 0..4 {
                let p = Pos { x, y };
                if p != free && p != head_pos {
                    g.snake.push_back(p);
                }
            }
        }
        assert_eq!(
            g.step(),
            vec![
                StepEvent::AteFood {
                    points: SCORE_PER_FOOD,
                    multiplier: 1
                },
                StepEvent::Won
            ]
        );
        assert!(g.is_won());
    }

    #[test]
    fn powerup_spawns_after_every_third_food() {
        let mut g = game();
        g.status = Status::Playing;
        g.foods_eaten = POWERUP_EVERY - 1;
        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        let item = g.powerup.expect("third food spawns a power-up");
        assert_eq!(item.ticks_left, POWERUP_TTL_TICKS);
        assert!(!g.snake.contains(&item.pos));
        assert_ne!(item.pos, g.food);
    }

    #[test]
    fn collecting_slowmo_grants_the_effect_without_growth_or_score() {
        let mut g = game();
        g.status = Status::Playing;
        g.food = Pos { x: 0, y: 0 };
        let h = head(&g);
        g.powerup = Some(PowerUpItem {
            kind: PowerKind::SlowMo,
            pos: Pos { x: h.x + 1, y: h.y },
            ticks_left: POWERUP_TTL_TICKS,
        });
        let len = g.snake.len();
        let events = g.step();
        assert_eq!(
            events,
            vec![StepEvent::PowerUpCollected {
                kind: PowerKind::SlowMo
            }]
        );
        assert_eq!(g.powerup, None);
        assert_eq!(g.slow_ticks_left, SLOWMO_TICKS);
        assert_eq!(g.snake.len(), len);
        assert_eq!(g.score, 0);
        assert_eq!(g.effective_speed(), 2);
    }

    #[test]
    fn ghost_passes_through_body_and_obstacles() {
        let mut g = game();
        g.status = Status::Playing;
        g.ghost_ticks_left = 10;
        g.dir = Dir::Down;
        g.food = Pos { x: 0, y: 0 };
        g.snake.clear();
        for p in [
            Pos { x: 4, y: 4 },
            Pos { x: 4, y: 5 },
            Pos { x: 5, y: 5 },
            Pos { x: 5, y: 4 },
        ] {
            g.snake.push_back(p);
        }
        g.step();
        assert_eq!(g.status, Status::Playing);
        assert_eq!(head(&g), Pos { x: 4, y: 5 });

        let mut g = config_game(Mode::Maze);
        g.status = Status::Playing;
        g.ghost_ticks_left = 10;
        g.food = Pos { x: 0, y: 0 };
        let obstacle = *g.obstacles.first().unwrap();
        g.snake.clear();
        g.snake.push_back(Pos {
            x: obstacle.x - 1,
            y: obstacle.y,
        });
        g.dir = Dir::Right;
        g.step();
        assert_eq!(g.status, Status::Playing);
        assert_eq!(head(&g), obstacle);
    }

    #[test]
    fn chili_and_slowmo_adjust_effective_speed() {
        let mut g = game();
        g.base_speed = 8;
        g.chili_ticks_left = 10;
        assert_eq!(g.effective_speed(), MAX_SPEED);
        g.base_speed = 5;
        assert_eq!(g.effective_speed(), 8);
        g.slow_ticks_left = 10;
        assert_eq!(g.effective_speed(), 4);
        g.base_speed = 8;
        assert_eq!(g.effective_speed(), 5);
    }

    #[test]
    fn effects_and_powerup_items_expire() {
        let mut g = game();
        g.status = Status::Playing;
        g.food = Pos { x: 0, y: 0 };
        g.slow_ticks_left = 1;
        g.powerup = Some(PowerUpItem {
            kind: PowerKind::Chili,
            pos: Pos { x: 0, y: 1 },
            ticks_left: 1,
        });
        let speed_before = g.effective_speed();
        assert_eq!(speed_before, 2);
        g.step();
        assert_eq!(g.slow_ticks_left, 0);
        assert_eq!(g.powerup, None);
        assert_eq!(g.effective_speed(), DEFAULT_SPEED);
    }

    #[test]
    fn maze_portals_exist_and_teleport_the_head() {
        let mut g = config_game(Mode::Maze);
        assert_eq!(g.portals.len(), 2);
        assert_ne!(g.portals[0], g.portals[1]);
        for portal in &g.portals {
            assert!(!g.obstacles.contains(portal));
            assert!(!g.snake.contains(portal));
            assert_ne!(*portal, g.food);
        }
        assert!(config_game(Mode::Classic).portals.is_empty());

        let entry = *g
            .portals
            .iter()
            .find(|p| p.x > 0 && !g.obstacles.contains(&Pos { x: p.x - 1, y: p.y }))
            .expect("a portal with a free left neighbour");
        let dest = if entry == g.portals[0] {
            g.portals[1]
        } else {
            g.portals[0]
        };
        let head_pos = Pos {
            x: entry.x - 1,
            y: entry.y,
        };
        g.food = (0..g.rows)
            .flat_map(|y| (0..g.cols).map(move |x| Pos { x, y }))
            .find(|p| {
                !g.obstacles.contains(p) && !g.portals.contains(p) && *p != head_pos && *p != entry
            })
            .unwrap();
        g.status = Status::Playing;
        g.dir = Dir::Right;
        g.snake.clear();
        g.snake.push_back(head_pos);
        let events = g.step();
        assert_eq!(g.status, Status::Playing);
        assert_eq!(head(&g), dest);
        assert!(events.contains(&StepEvent::Teleported {
            from: entry,
            to: dest
        }));
    }

    #[test]
    fn maze_layouts_differ_ring_has_gaps_and_layout_wraps() {
        let layout_game = |layout: usize| {
            Game::with_config(
                GameConfig {
                    cols: 8,
                    rows: 8,
                    mode: Mode::Maze,
                    maze_layout: layout,
                    ..GameConfig::default()
                },
                42,
            )
        };
        let l0 = layout_game(0);
        let l1 = layout_game(1);
        let l2 = layout_game(2);
        for g in [&l0, &l1, &l2] {
            assert!(!g.obstacles.is_empty());
            for obstacle in &g.obstacles {
                assert!(!g.snake.contains(obstacle));
                assert_ne!(*obstacle, g.food);
            }
        }
        assert_ne!(l0.obstacles, l1.obstacles);
        assert_ne!(l0.obstacles, l2.obstacles);
        // Ring gaps at the midpoints of the top and left sides (8x8).
        assert!(!l2.obstacles.contains(&Pos { x: 4, y: 2 }));
        assert!(!l2.obstacles.contains(&Pos { x: 2, y: 4 }));
        // Layout indices wrap modulo 3.
        assert_eq!(layout_game(4).obstacles, l1.obstacles);
    }

    #[test]
    fn restart_clears_powerup_and_effects_and_rebuilds_portals() {
        let mut g = config_game(Mode::Maze);
        g.powerup = Some(PowerUpItem {
            kind: PowerKind::Chili,
            pos: Pos { x: 0, y: 0 },
            ticks_left: 9,
        });
        g.slow_ticks_left = 5;
        g.ghost_ticks_left = 5;
        g.chili_ticks_left = 5;
        g.restart();
        assert_eq!(g.powerup, None);
        assert_eq!(g.slow_ticks_left, 0);
        assert_eq!(g.ghost_ticks_left, 0);
        assert_eq!(g.chili_ticks_left, 0);
        assert_eq!(g.portals.len(), 2);
    }

    #[test]
    fn collecting_each_powerup_kind_grants_its_literal_duration() {
        // (kind, timer field value after collect, label)
        let cases = [
            (PowerKind::SlowMo, 100, "Slow-mo"),
            (PowerKind::Ghost, 80, "Ghost"),
            (PowerKind::Chili, 60, "Chili!"),
        ];
        for (kind, expected_ticks, label) in cases {
            assert_eq!(kind.label(), label);
            let mut g = game();
            g.status = Status::Playing;
            g.food = Pos { x: 0, y: 0 };
            let h = head(&g);
            g.powerup = Some(PowerUpItem {
                kind,
                pos: Pos { x: h.x + 1, y: h.y },
                ticks_left: POWERUP_TTL_TICKS,
            });
            let events = g.step();
            assert_eq!(events, vec![StepEvent::PowerUpCollected { kind }]);
            let ticks = match kind {
                PowerKind::SlowMo => g.slow_ticks_left,
                PowerKind::Ghost => g.ghost_ticks_left,
                PowerKind::Chili => g.chili_ticks_left,
            };
            assert_eq!(ticks, expected_ticks, "{kind:?}");
            assert_eq!(g.snake.len(), 3);
            assert_eq!(g.score, 0);
        }
        // Chili collection raises effective speed this tick (5 + 3).
        let mut g = game();
        g.status = Status::Playing;
        g.food = Pos { x: 0, y: 0 };
        let h = head(&g);
        g.powerup = Some(PowerUpItem {
            kind: PowerKind::Chili,
            pos: Pos { x: h.x + 1, y: h.y },
            ticks_left: POWERUP_TTL_TICKS,
        });
        g.step();
        assert_eq!(g.effective_speed(), 8);
    }

    #[test]
    fn third_food_does_not_replace_a_live_powerup() {
        let mut g = game();
        g.status = Status::Playing;
        g.foods_eaten = 2;
        let live_pos = Pos { x: 0, y: 0 };
        g.powerup = Some(PowerUpItem {
            kind: PowerKind::Ghost,
            pos: live_pos,
            ticks_left: 30,
        });
        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        let item = g.powerup.expect("the live power-up survives");
        assert_eq!(item.kind, PowerKind::Ghost);
        assert_eq!(item.pos, live_pos);
        // It ticked down on the eating tick.
        assert_eq!(item.ticks_left, 29);
    }

    #[test]
    fn powerup_kinds_vary_with_the_seed() {
        let mut kinds = Vec::new();
        for seed in 0..60_u64 {
            let mut g = Game::with_config(GameConfig::default(), seed);
            g.status = Status::Playing;
            g.foods_eaten = 2;
            let h = head(&g);
            g.food = Pos { x: h.x + 1, y: h.y };
            g.step();
            if let Some(item) = g.powerup {
                kinds.push(item.kind);
            }
        }
        for kind in PowerKind::ALL {
            assert!(kinds.contains(&kind), "{kind:?} never spawned");
        }
    }

    #[test]
    fn fifteenth_food_spawns_golden_and_powerup_together() {
        let mut g = game();
        g.status = Status::Playing;
        g.foods_eaten = 14;
        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        let bonus = g.bonus.expect("golden at food 15");
        let item = g.powerup.expect("power-up at food 15");
        assert_ne!(bonus.pos, item.pos);
        assert_ne!(bonus.pos, g.food);
        assert_ne!(item.pos, g.food);
    }

    #[test]
    fn all_effects_tick_down_and_regrant_resets_duration() {
        let mut g = game();
        g.status = Status::Playing;
        g.food = Pos { x: 0, y: 0 };
        g.slow_ticks_left = 1;
        g.ghost_ticks_left = 1;
        g.chili_ticks_left = 1;
        g.step();
        assert_eq!(g.slow_ticks_left, 0);
        assert_eq!(g.ghost_ticks_left, 0);
        assert_eq!(g.chili_ticks_left, 0);

        // Re-granting while active resets to the full duration.
        let mut g = game();
        g.status = Status::Playing;
        g.food = Pos { x: 0, y: 0 };
        g.ghost_ticks_left = 5;
        let h = head(&g);
        g.powerup = Some(PowerUpItem {
            kind: PowerKind::Ghost,
            pos: Pos { x: h.x + 1, y: h.y },
            ticks_left: POWERUP_TTL_TICKS,
        });
        g.step();
        assert_eq!(g.ghost_ticks_left, 80);

        // Effects also tick down on eating ticks.
        let mut g = game();
        g.status = Status::Playing;
        g.slow_ticks_left = 5;
        let h = head(&g);
        g.food = Pos { x: h.x + 1, y: h.y };
        g.step();
        assert_eq!(g.slow_ticks_left, 4);
    }

    #[test]
    fn powerup_on_last_free_cell_is_promoted_not_a_death() {
        let mut g = Game::with_config(
            GameConfig {
                cols: 4,
                rows: 3,
                ..GameConfig::default()
            },
            9,
        );
        g.status = Status::Playing;
        g.dir = Dir::Right;
        let food = Pos { x: 3, y: 2 };
        let powerup_pos = Pos { x: 3, y: 1 };
        let head_pos = Pos { x: 2, y: 2 };
        g.food = food;
        g.powerup = Some(PowerUpItem {
            kind: PowerKind::Ghost,
            pos: powerup_pos,
            ticks_left: 30,
        });
        g.snake.clear();
        g.snake.push_back(head_pos);
        for y in 0..3 {
            for x in 0..4 {
                let p = Pos { x, y };
                if p != food && p != powerup_pos && p != head_pos {
                    g.snake.push_back(p);
                }
            }
        }
        let events = g.step();
        assert_eq!(
            events,
            vec![StepEvent::AteFood {
                points: SCORE_PER_FOOD,
                multiplier: 1
            }]
        );
        assert_eq!(g.status, Status::Playing);
        assert_eq!(g.food, powerup_pos);
        assert_eq!(g.powerup, None);
    }

    #[test]
    fn portals_on_last_free_cells_become_food_not_death() {
        // 6x6 Maze: fill every playable cell except the two portals and
        // the target food; eating it leaves only portal cells free.
        let mut g = Game::with_config(
            GameConfig {
                cols: 6,
                rows: 6,
                mode: Mode::Maze,
                ..GameConfig::default()
            },
            5,
        );
        g.status = Status::Playing;
        g.dir = Dir::Right;
        let cell = |x: i32, y: i32| Pos { x, y };
        let target = (0..g.rows)
            .flat_map(|y| (1..g.cols).map(move |x| cell(x, y)))
            .find(|p| {
                !g.obstacles.contains(p)
                    && !g.portals.contains(p)
                    && !g.obstacles.contains(&cell(p.x - 1, p.y))
            })
            .expect("a playable non-portal target");
        let head_pos = cell(target.x - 1, target.y);
        g.food = target;
        g.snake.clear();
        g.snake.push_back(head_pos);
        for y in 0..g.rows {
            for x in 0..g.cols {
                let p = cell(x, y);
                if p != target
                    && p != head_pos
                    && !g.obstacles.contains(&p)
                    && !g.portals.contains(&p)
                {
                    g.snake.push_back(p);
                }
            }
        }
        let events = g.step();
        assert_eq!(g.status, Status::Playing);
        assert!(!events.contains(&StepEvent::Died));
        assert!(g.portals.contains(&g.food));
    }

    #[test]
    fn teleport_into_body_dies_after_reporting_the_teleport() {
        let mut g = config_game(Mode::Maze);
        let entry = g.portals[0];
        let dest = g.portals[1];
        let head_pos = Pos {
            x: entry.x - 1,
            y: entry.y,
        };
        g.food = (0..g.rows)
            .flat_map(|y| (0..g.cols).map(move |x| Pos { x, y }))
            .find(|p| !g.obstacles.contains(p) && !g.portals.contains(p) && *p != head_pos)
            .unwrap();
        g.status = Status::Playing;
        g.dir = Dir::Right;
        g.snake.clear();
        g.snake.push_back(head_pos);
        g.snake.push_back(Pos {
            x: 0,
            y: g.rows - 1,
        });
        g.snake.push_back(dest);
        g.snake.push_back(Pos {
            x: g.cols - 1,
            y: 0,
        });
        let events = g.step();
        assert_eq!(
            events,
            vec![
                StepEvent::Teleported {
                    from: entry,
                    to: dest
                },
                StepEvent::Died
            ]
        );
        assert_eq!(g.status, Status::GameOver);
        assert_eq!(head(&g), head_pos);
    }

    #[test]
    fn ghost_teleport_into_body_survives() {
        let mut g = config_game(Mode::Maze);
        g.ghost_ticks_left = 10;
        let entry = g.portals[0];
        let dest = g.portals[1];
        let head_pos = Pos {
            x: entry.x - 1,
            y: entry.y,
        };
        g.food = (0..g.rows)
            .flat_map(|y| (0..g.cols).map(move |x| Pos { x, y }))
            .find(|p| !g.obstacles.contains(p) && !g.portals.contains(p) && *p != head_pos)
            .unwrap();
        g.status = Status::Playing;
        g.dir = Dir::Right;
        g.snake.clear();
        g.snake.push_back(head_pos);
        g.snake.push_back(dest);
        g.snake.push_back(Pos { x: 0, y: 0 });
        let events = g.step();
        assert_eq!(g.status, Status::Playing);
        assert_eq!(head(&g), dest);
        assert!(events.contains(&StepEvent::Teleported {
            from: entry,
            to: dest
        }));
    }

    #[test]
    fn portal_exit_onto_current_head_is_a_noop_step() {
        let mut g = config_game(Mode::Maze);
        let head_pos = Pos { x: 4, y: 4 };
        g.portals = vec![Pos { x: 5, y: 4 }, head_pos];
        g.food = Pos { x: 0, y: 0 };
        g.status = Status::Playing;
        g.dir = Dir::Right;
        g.snake.clear();
        g.snake.push_back(head_pos);
        assert_eq!(g.step(), Vec::<StepEvent>::new());
        assert_eq!(g.status, Status::Playing);
        assert_eq!(head(&g), head_pos);
    }

    #[test]
    fn maze_layouts_are_distinct_sets_with_pinned_cells() {
        let layout_game = |layout: usize, cols: i32, rows: i32| {
            Game::with_config(
                GameConfig {
                    cols,
                    rows,
                    mode: Mode::Maze,
                    maze_layout: layout,
                    ..GameConfig::default()
                },
                42,
            )
        };
        let sorted = |mut v: Vec<Pos>| {
            v.sort_by_key(|p| (p.y, p.x));
            v
        };
        let l0 = layout_game(0, 8, 8);
        let l1 = layout_game(1, 8, 8);
        let l2 = layout_game(2, 8, 8);
        assert_ne!(sorted(l0.obstacles.clone()), sorted(l1.obstacles.clone()));
        assert_ne!(sorted(l0.obstacles.clone()), sorted(l2.obstacles.clone()));
        assert_ne!(sorted(l1.obstacles.clone()), sorted(l2.obstacles.clone()));
        // Pillars: 2x2 blocks anchored at the quarter points.
        for p in [Pos { x: 2, y: 2 }, Pos { x: 3, y: 3 }, Pos { x: 6, y: 6 }] {
            assert!(l1.obstacles.contains(&p), "pillar missing {p:?}");
        }
        // Ring at fifths: corners present, midpoint gaps open.
        assert!(l2.obstacles.contains(&Pos { x: 1, y: 1 }));
        assert!(l2.obstacles.contains(&Pos { x: 6, y: 6 }));
        assert!(!l2.obstacles.contains(&Pos { x: 4, y: 1 }));
        assert!(!l2.obstacles.contains(&Pos { x: 1, y: 4 }));
        // Portal placement pinned at 8x8 layout 0.
        assert_eq!(l0.portals, vec![Pos { x: 1, y: 1 }, Pos { x: 7, y: 6 }]);
    }

    #[test]
    fn maze_layouts_hold_invariants_across_sizes() {
        for &size in &[6, 7, 8, 15, 20, 25, 30] {
            for layout in 0..MAZE_LAYOUT_COUNT {
                let g = Game::with_config(
                    GameConfig {
                        cols: size,
                        rows: size,
                        mode: Mode::Maze,
                        maze_layout: layout,
                        ..GameConfig::default()
                    },
                    42,
                );
                assert_eq!(g.maze_layout, layout);
                let mut sorted = g.obstacles.clone();
                sorted.sort_by_key(|p| (p.y, p.x));
                let mut deduped = sorted.clone();
                deduped.dedup();
                assert_eq!(sorted, deduped, "duplicate obstacles {size} L{layout}");
                for obstacle in &g.obstacles {
                    assert!(obstacle.x >= 0 && obstacle.x < size);
                    assert!(obstacle.y >= 0 && obstacle.y < size);
                    assert!(!g.snake.contains(obstacle));
                    assert_ne!(*obstacle, g.food);
                }
                assert_eq!(g.portals.len(), 2, "{size} L{layout}");
                assert_ne!(g.portals[0], g.portals[1]);
                for portal in &g.portals {
                    assert!(!g.obstacles.contains(portal));
                    assert!(!g.snake.contains(portal));
                    assert_ne!(*portal, g.food);
                }
            }
        }
        // The shipped defaults are pinned literally.
        assert_eq!(COLS, 20);
        assert_eq!(ROWS, 20);
    }

    #[test]
    fn maze_spawns_avoid_portals_across_seeds() {
        for seed in 0..100_u64 {
            let g = Game::with_config(
                GameConfig {
                    cols: 8,
                    rows: 8,
                    mode: Mode::Maze,
                    ..GameConfig::default()
                },
                seed,
            );
            assert!(!g.portals.contains(&g.food), "seed {seed}");
        }
        for seed in 0..30_u64 {
            let mut g = Game::with_config(
                GameConfig {
                    cols: 8,
                    rows: 8,
                    mode: Mode::Maze,
                    ..GameConfig::default()
                },
                seed,
            );
            g.status = Status::Playing;
            g.foods_eaten = 4;
            let h = head(&g);
            g.food = Pos { x: h.x + 1, y: h.y };
            g.step();
            if let Some(bonus) = g.bonus {
                assert!(!g.portals.contains(&bonus.pos), "seed {seed}");
            }
            let mut g = Game::with_config(
                GameConfig {
                    cols: 8,
                    rows: 8,
                    mode: Mode::Maze,
                    ..GameConfig::default()
                },
                seed,
            );
            g.status = Status::Playing;
            g.foods_eaten = 2;
            let h = head(&g);
            g.food = Pos { x: h.x + 1, y: h.y };
            g.step();
            if let Some(item) = g.powerup {
                assert!(!g.portals.contains(&item.pos), "seed {seed}");
            }
        }
    }

    #[test]
    fn step_records_prev_snake_for_interpolation() {
        let mut g = game();
        assert!(g.prev_snake.is_empty());
        g.status = Status::Playing;
        g.food = Pos { x: 0, y: 0 };
        let before: Vec<Pos> = g.snake.iter().copied().collect();
        g.step();
        assert_eq!(g.prev_snake, before);
        g.restart();
        assert!(g.prev_snake.is_empty());
    }

    #[test]
    fn finish_ends_a_round_in_progress_only() {
        let mut g = game();
        g.finish();
        assert_eq!(g.status, Status::Ready);
        g.status = Status::Playing;
        g.finish();
        assert_eq!(g.status, Status::GameOver);
        g.finish();
        assert_eq!(g.status, Status::GameOver);
    }
}
