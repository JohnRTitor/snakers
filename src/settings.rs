//! Persistence: `localStorage` access plus the pure parsing/recording
//! logic over the stored strings. Everything here degrades to defaults on
//! missing/corrupt values or unavailable storage.

use {
    crate::{
        achievements::{Achievement, Stats},
        draw::Theme,
        game::{COLS, DEFAULT_SPEED, MAX_SPEED, MIN_SPEED, Mode},
    },
    web_sys::Storage,
};

const BEST_KEY: &str = "snakers.best";
const SPEED_KEY: &str = "snakers.speed";
const MODE_KEY: &str = "snakers.mode";
const BOARD_KEY: &str = "snakers.board";
const MUTE_KEY: &str = "snakers.muted";
const PAD_KEY: &str = "snakers.pad";
/// Pre-joystick show/hide boolean, read once for continuity.
const LEGACY_DPAD_KEY: &str = "snakers.dpad";
const THEME_KEY: &str = "snakers.theme";
const STATS_KEY: &str = "snakers.stats";
const UNLOCKED_KEY: &str = "snakers.achievements";

fn storage() -> Option<Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

fn storage_get(key: &str) -> Option<String> {
    storage().and_then(|s| s.get_item(key).ok().flatten())
}

fn storage_set(key: &str, value: &str) -> bool {
    let Some(storage) = storage() else {
        return false;
    };
    storage.set_item(key, value).is_ok()
}

fn storage_remove(key: &str) {
    let Some(storage) = storage() else {
        return;
    };
    let _ = storage.remove_item(key);
}

// ---------------------------------------------------------------------------
// Leaderboards (per mode, plus per-date daily boards share the format)

/// How many scores a leaderboard keeps.
const LEADERBOARD_LEN: usize = 5;

fn leaderboard_key(mode: Mode) -> String {
    format!("snakers.leaderboard.{}", mode.as_str())
}

fn daily_key(date: &str) -> String {
    format!("snakers.daily.{date}")
}

fn normalize_scores(mut scores: Vec<u32>) -> Vec<u32> {
    scores.sort_unstable_by(|a, b| b.cmp(a));
    scores.truncate(LEADERBOARD_LEN);
    scores
}

/// `scores` with `score` inserted, best first, capped at the top 5.
pub fn insert_top5(scores: &[u32], score: u32) -> Vec<u32> {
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

pub fn load_leaderboard(mode: Mode) -> Vec<u32> {
    storage_get(&leaderboard_key(mode))
        .map(|raw| parse_leaderboard(&raw))
        .unwrap_or_default()
}

pub fn save_leaderboard(mode: Mode, scores: &[u32]) -> bool {
    storage_set(&leaderboard_key(mode), &format_leaderboard(scores))
}

pub fn load_daily_leaderboard(date: &str) -> Vec<u32> {
    storage_get(&daily_key(date))
        .map(|raw| parse_leaderboard(&raw))
        .unwrap_or_default()
}

pub fn save_daily_leaderboard(date: &str, scores: &[u32]) -> bool {
    storage_set(&daily_key(date), &format_leaderboard(scores))
}

// ---------------------------------------------------------------------------
// Daily challenge dates: one local calendar date drives the seed, the mode
// rotation (via its epoch-day count) and the leaderboard key, so the three
// can never disagree about which day it is.

/// Today's local date parts: (year, month 0-based, day of month).
pub fn today_parts() -> (i32, i32, i32) {
    let date = js_sys::Date::new_0();
    (
        date.get_full_year() as i32,
        date.get_month() as i32,
        date.get_date() as i32,
    )
}

/// Format date parts as `YYYY-MM-DD` (`month0` is 0-based, as JS reports).
pub fn format_ymd(year: i32, month0: i32, day: i32) -> String {
    format!("{year:04}-{:02}-{day:02}", month0 + 1)
}

/// Days since 1970-01-01 for a local calendar date (`month0` 0-based), via
/// Howard Hinnant's days-from-civil algorithm.
pub fn epoch_days_from_ymd(year: i32, month0: i32, day: i32) -> i64 {
    let mut y = i64::from(year);
    let m = i64::from(month0) + 1;
    if m <= 2 {
        y -= 1;
    }
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Stable seed for a date string (FNV-1a over its bytes).
pub fn daily_seed_for(date: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in date.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The daily mode rotates Classic → Wrap → Maze by epoch day.
pub fn daily_mode_for_epoch_days(epoch_days: u64) -> Mode {
    [Mode::Classic, Mode::Wrap, Mode::Maze][(epoch_days % 3) as usize]
}

/// Exactly-once recording of finished rounds into a top 5. Pure: callers
/// invoke `record_round` once when a round ends (from the step-event
/// dispatch, or the Zen manual save) and persist what it returns.
#[derive(Default)]
pub struct ScoreRecorder {
    last_key: Option<(Mode, u32, u32)>,
}

impl ScoreRecorder {
    /// Re-arm for a new round (called while a round is playing, before it
    /// can finish, so an identical score in a later round records again).
    pub fn begin_round(&mut self) {
        self.last_key = None;
    }

    /// Record a finished non-zero round: returns the updated board and
    /// whether the score beats the previous top. Recording the same round
    /// twice returns `None` the second time. The `mode` is the finished
    /// round's own mode, so a score can never land on the wrong board.
    pub fn record_round(
        &mut self,
        mode: Mode,
        score: u32,
        foods_eaten: u32,
        board: &[u32],
    ) -> Option<(Vec<u32>, bool)> {
        let key = (mode, score, foods_eaten);
        if score == 0 || self.last_key == Some(key) {
            return None;
        }
        self.last_key = Some(key);
        let previous_top = board.first().copied().unwrap_or(0);
        Some((insert_top5(board, score), score > previous_top))
    }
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
pub fn migrate_legacy_best() {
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

// ---------------------------------------------------------------------------
// Lifetime stats + unlocked achievements

pub fn load_stats() -> Stats {
    storage_get(STATS_KEY)
        .map(|raw| Stats::from_storage_string(&raw))
        .unwrap_or_default()
}

pub fn save_stats(stats: &Stats) -> bool {
    storage_set(STATS_KEY, &stats.to_storage_string())
}

/// Parse a stored unlocked-id list: only known achievement ids survive,
/// deduplicated, so a corrupt multi-megabyte value cannot amplify into
/// unbounded retained strings (the streaming-parse discipline used for
/// leaderboards).
fn parse_unlocked(raw: &str) -> Vec<String> {
    let mut unlocked: Vec<String> = Vec::new();
    for part in raw.split(',') {
        let id = part.trim();
        if Achievement::by_id(id).is_some() && !unlocked.iter().any(|u| u == id) {
            unlocked.push(id.to_string());
        }
    }
    unlocked
}

pub fn load_unlocked() -> Vec<String> {
    storage_get(UNLOCKED_KEY)
        .map(|raw| parse_unlocked(&raw))
        .unwrap_or_default()
}

pub fn save_unlocked(unlocked: &[String]) -> bool {
    storage_set(UNLOCKED_KEY, &unlocked.join(","))
}

// ---------------------------------------------------------------------------
// Simple persisted settings, with tolerant parsers

fn parse_muted(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| v == "1")
}

fn format_muted(muted: bool) -> &'static str {
    if muted { "1" } else { "0" }
}

pub fn load_muted() -> bool {
    parse_muted(storage_get(MUTE_KEY).as_deref())
}

pub fn save_muted(muted: bool) -> bool {
    storage_set(MUTE_KEY, format_muted(muted))
}

/// Resolve the stored steering-aid choice, preferring the current key and
/// falling back to the legacy show/hide boolean ("1" = D-pad, "0" = off).
fn resolve_pad_mode(pad: Option<String>, legacy: Option<String>) -> Option<String> {
    pad.or_else(|| {
        legacy.map(|raw| if raw == "1" { "dpad" } else { "off" }.to_string())
    })
}

/// The steering aid the player last chose ("dpad", "stick" or "off"), or
/// `None` when they never chose (touch devices then default to the D-pad,
/// see `app::App`).
pub fn load_pad_mode() -> Option<String> {
    resolve_pad_mode(storage_get(PAD_KEY), storage_get(LEGACY_DPAD_KEY))
}

pub fn save_pad_mode(mode: &str) -> bool {
    storage_set(PAD_KEY, mode)
}

pub fn load_theme() -> Theme {
    storage_get(THEME_KEY)
        .map(|v| Theme::from_name(&v))
        .unwrap_or_default()
}

pub fn save_theme(theme: Theme) -> bool {
    storage_set(THEME_KEY, theme.as_str())
}

fn parse_speed(raw: Option<&str>) -> u32 {
    raw.and_then(|v| v.parse().ok())
        .map(|v: u32| v.clamp(MIN_SPEED, MAX_SPEED))
        .unwrap_or(DEFAULT_SPEED)
}

pub fn load_speed() -> u32 {
    parse_speed(storage_get(SPEED_KEY).as_deref())
}

pub fn save_speed(speed: u32) -> bool {
    storage_set(SPEED_KEY, &speed.to_string())
}

pub fn load_mode() -> Mode {
    storage_get(MODE_KEY)
        .map(|v| Mode::from_name(&v))
        .unwrap_or_default()
}

pub fn save_mode(mode: Mode) -> bool {
    storage_set(MODE_KEY, mode.as_str())
}

/// Square board sizes the selector offers (cells per side).
pub const BOARD_SIZES: [i32; 4] = [15, 20, 25, 30];

fn parse_board_size(raw: Option<&str>) -> i32 {
    match raw.and_then(|v| v.parse::<i32>().ok()) {
        Some(size) if BOARD_SIZES.contains(&size) => size,
        _ => COLS,
    }
}

pub fn load_board_size() -> i32 {
    parse_board_size(storage_get(BOARD_KEY).as_deref())
}

pub fn save_board_size(size: i32) -> bool {
    storage_set(BOARD_KEY, &size.to_string())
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
        assert_eq!(daily_key("2026-12-11"), "snakers.daily.2026-12-11");
    }

    #[test]
    fn recorder_records_a_finished_round_exactly_once() {
        let mut recorder = ScoreRecorder::default();
        let board = vec![10];
        assert_eq!(
            recorder.record_round(Mode::Classic, 50, 3, &board),
            Some((vec![50, 10], true))
        );
        assert_eq!(recorder.record_round(Mode::Classic, 50, 3, &board), None);
        assert_eq!(recorder.record_round(Mode::Classic, 50, 3, &board), None);
    }

    #[test]
    fn recorder_records_identical_score_again_after_begin_round() {
        let mut recorder = ScoreRecorder::default();
        let (board, _) = recorder.record_round(Mode::Classic, 50, 3, &[10]).unwrap();
        recorder.begin_round();
        assert_eq!(
            recorder.record_round(Mode::Classic, 50, 3, &board),
            Some((vec![50, 50, 10], false))
        );
    }

    #[test]
    fn recorder_ignores_zero_scores_and_ties_are_not_new_best() {
        let mut recorder = ScoreRecorder::default();
        assert_eq!(recorder.record_round(Mode::Classic, 0, 0, &[]), None);
        assert_eq!(recorder.record_round(Mode::Classic, 0, 0, &[]), None);
        assert_eq!(
            recorder.record_round(Mode::Classic, 50, 1, &[50, 10]),
            Some((vec![50, 50, 10], false))
        );
        let mut fresh = ScoreRecorder::default();
        assert_eq!(
            fresh.record_round(Mode::Zen, 10, 1, &[]),
            Some((vec![10], true))
        );
    }

    #[test]
    fn recorder_consumes_a_below_top5_score_once() {
        let mut recorder = ScoreRecorder::default();
        let board = vec![50, 40, 30, 20, 10];
        assert_eq!(
            recorder.record_round(Mode::Classic, 10, 1, &board),
            Some((board.clone(), false))
        );
        assert_eq!(recorder.record_round(Mode::Classic, 10, 1, &board), None);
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
        assert_eq!(migrate_legacy_value(None, &[50]), (vec![50], false, false));
    }

    #[test]
    fn parse_board_size_only_accepts_offered_sizes() {
        assert_eq!(BOARD_SIZES, [15, 20, 25, 30]);
        for size in BOARD_SIZES {
            assert_eq!(parse_board_size(Some(&size.to_string())), size);
        }
        for raw in ["12", "0", "-15", "abc", "", "20.0"] {
            assert_eq!(parse_board_size(Some(raw)), 20, "{raw:?}");
        }
        assert_eq!(parse_board_size(None), 20);
    }

    #[test]
    fn parse_unlocked_keeps_only_known_ids_once() {
        assert_eq!(
            parse_unlocked("first-bite, winner ,first-bite,nope,,zenith"),
            vec!["first-bite", "winner", "zenith"]
        );
        assert_eq!(parse_unlocked(""), Vec::<String>::new());
        let giant = "junk,".repeat(10_000);
        assert_eq!(parse_unlocked(&giant), Vec::<String>::new());
    }

    #[test]
    fn daily_seed_is_pinned_and_date_sensitive() {
        assert_eq!(daily_seed_for(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(daily_seed_for("2026-12-11"), 1_755_869_818_764_064_242);
        assert_ne!(daily_seed_for("2026-12-11"), daily_seed_for("2026-12-12"));
        assert_ne!(daily_seed_for("2026-01-11"), daily_seed_for("2026-12-11"));
        // 336 distinct dates in 2026 all seed differently.
        let mut seeds: Vec<u64> = (1..=12)
            .flat_map(|month| (1..=28).map(move |day| format_ymd(2026, month - 1, day)))
            .map(|date| daily_seed_for(&date))
            .collect();
        let count = seeds.len();
        seeds.sort_unstable();
        seeds.dedup();
        assert_eq!(seeds.len(), count);
    }

    #[test]
    fn daily_mode_rotates_by_epoch_day() {
        assert_eq!(daily_mode_for_epoch_days(0), Mode::Classic);
        assert_eq!(daily_mode_for_epoch_days(1), Mode::Wrap);
        assert_eq!(daily_mode_for_epoch_days(2), Mode::Maze);
        assert_eq!(daily_mode_for_epoch_days(3), Mode::Classic);
        assert_eq!(daily_mode_for_epoch_days(20_798), Mode::Maze);
    }

    #[test]
    fn epoch_days_and_format_ymd_are_pinned() {
        assert_eq!(epoch_days_from_ymd(1970, 0, 1), 0);
        assert_eq!(epoch_days_from_ymd(2000, 0, 1), 10_957);
        assert_eq!(epoch_days_from_ymd(2024, 1, 29), 19_782);
        assert_eq!(epoch_days_from_ymd(2026, 11, 11), 20_798);
        assert_eq!(format_ymd(2026, 0, 5), "2026-01-05");
        assert_eq!(format_ymd(2026, 11, 31), "2026-12-31");
        assert_eq!(format_ymd(999, 0, 1), "0999-01-01");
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

    /// The current key wins; the legacy boolean is only a fallback so an
    /// existing show/hide choice survives the joystick upgrade.
    #[test]
    fn pad_mode_prefers_the_current_key_and_migrates_the_legacy_boolean() {
        assert_eq!(
            resolve_pad_mode(Some("stick".into()), None),
            Some("stick".into())
        );
        assert_eq!(
            resolve_pad_mode(Some("off".into()), Some("1".into())),
            Some("off".into())
        );
        assert_eq!(
            resolve_pad_mode(None, Some("1".into())),
            Some("dpad".into())
        );
        assert_eq!(resolve_pad_mode(None, Some("0".into())), Some("off".into()));
        assert_eq!(resolve_pad_mode(None, None), None);
        assert_eq!(PAD_KEY, "snakers.pad");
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
}
