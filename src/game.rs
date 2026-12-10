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
    fn delta(self) -> (i32, i32) {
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
    pub food: Pos,
    pub score: u32,
    pub status: Status,
    pub cols: i32,
    pub rows: i32,
    queue: VecDeque<Dir>,
    rng: Rng,
}

impl Game {
    /// `cols` must be at least 4 and `rows` at least 1 so the starting snake fits.
    pub fn new(cols: i32, rows: i32, seed: u64) -> Self {
        assert!(
            cols >= 4 && rows >= 1,
            "the playfield must fit the starting snake"
        );
        let mut rng = Rng::new(seed);
        let snake = starting_snake(cols, rows);
        let food =
            random_free_cell(&mut rng, &snake, cols, rows).expect("a fresh board has free cells");
        Self {
            snake,
            dir: Dir::Right,
            food,
            score: 0,
            status: Status::Ready,
            cols,
            rows,
            queue: VecDeque::new(),
            rng,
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

    /// Queue a turn. Reversing into yourself is ignored, and the check is
    /// against the last *queued* direction so two fast presses cannot combine
    /// into a 180° turn.
    pub fn turn(&mut self, dir: Dir) {
        if self.status == Status::GameOver {
            return;
        }
        let reference = self.queue.back().copied().unwrap_or(self.dir);
        if dir == reference || dir == reference.opposite() {
            return;
        }
        if self.queue.len() < 2 {
            self.queue.push_back(dir);
        }
    }

    /// Advance one tick. Does nothing unless the round is playing.
    pub fn step(&mut self) {
        if self.status != Status::Playing {
            return;
        }
        if let Some(next) = self.queue.pop_front() {
            self.dir = next;
        }

        let head = *self.snake.front().expect("the snake is never empty");
        let (dx, dy) = self.dir.delta();
        let next = Pos {
            x: head.x + dx,
            y: head.y + dy,
        };

        if next.x < 0 || next.y < 0 || next.x >= self.cols || next.y >= self.rows {
            self.status = Status::GameOver;
            return;
        }

        let eating = next == self.food;
        // The tail vacates its cell this tick unless the snake is growing, so
        // moving into it is legal.
        let blocking = if eating {
            self.snake.len() - 1
        } else {
            self.snake.len().saturating_sub(2)
        };
        if self.snake.iter().skip(1).take(blocking).any(|p| *p == next) {
            self.status = Status::GameOver;
            return;
        }

        self.snake.push_front(next);
        if eating {
            self.score += SCORE_PER_FOOD;
            // No free cell left means the board is full, which is a win.
            let Some(food) = random_free_cell(&mut self.rng, &self.snake, self.cols, self.rows)
            else {
                self.status = Status::GameOver;
                return;
            };
            self.food = food;
        } else {
            self.snake.pop_back();
        }
    }

    /// True when the game ended because the snake filled the board.
    pub fn is_won(&self) -> bool {
        self.status == Status::GameOver
            && self.snake.len() as i64 == i64::from(self.cols) * i64::from(self.rows)
    }

    fn reset(&mut self) {
        self.snake = starting_snake(self.cols, self.rows);
        self.dir = Dir::Right;
        self.queue.clear();
        self.score = 0;
        self.status = Status::Ready;
        if let Some(food) = random_free_cell(&mut self.rng, &self.snake, self.cols, self.rows) {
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

/// Pick a uniformly random cell not occupied by the snake.
pub fn random_free_cell(
    rng: &mut Rng,
    occupied: &VecDeque<Pos>,
    cols: i32,
    rows: i32,
) -> Option<Pos> {
    let total = (cols * rows) as usize;
    let free = total.checked_sub(occupied.len())?;
    if free == 0 {
        return None;
    }
    let mut pick = rng.below(free);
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
        Game::new(8, 8, 42)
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
        g.step();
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
        for _ in 0..100 {
            let food = random_free_cell(&mut rng, &g.snake, g.cols, g.rows).unwrap();
            assert!(!g.snake.contains(&food));
        }
    }

    #[test]
    fn filling_the_board_is_a_win() {
        let mut g = Game::new(4, 3, 9);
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
}
