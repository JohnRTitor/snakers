//! Achievements: cumulative lifetime stats plus an engine that reports
//! newly unlocked achievements for each batch of game events. Pure (no
//! DOM, no storage) so the unlock rules are host-testable; persistence
//! lives in `settings`.

use crate::game::{Mode, StepEvent};

/// Lifetime totals across all rounds, persisted between visits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub total_foods: u32,
    pub total_golden: u32,
    pub best_multiplier: u32,
    pub finished: u32,
    pub wins: u32,
    pub maze_wins: u32,
    pub zen_wins: u32,
    pub total_powerups: u32,
}

impl Stats {
    /// Compact `key:value,...` form for `localStorage`.
    pub fn to_storage_string(self) -> String {
        format!(
            "foods:{},golden:{},mult:{},finished:{},wins:{},maze_wins:{},zen_wins:{},powerups:{}",
            self.total_foods,
            self.total_golden,
            self.best_multiplier,
            self.finished,
            self.wins,
            self.maze_wins,
            self.zen_wins,
            self.total_powerups
        )
    }

    /// Tolerant inverse: unknown keys and unparseable values are skipped.
    pub fn from_storage_string(raw: &str) -> Self {
        let mut stats = Stats::default();
        for part in raw.split(',') {
            let Some((key, value)) = part.split_once(':') else {
                continue;
            };
            let Ok(value) = value.trim().parse::<u32>() else {
                continue;
            };
            match key.trim() {
                "foods" => stats.total_foods = value,
                "golden" => stats.total_golden = value,
                "mult" => stats.best_multiplier = value,
                "finished" => stats.finished = value,
                "wins" => stats.wins = value,
                "maze_wins" => stats.maze_wins = value,
                "zen_wins" => stats.zen_wins = value,
                "powerups" => stats.total_powerups = value,
                _ => {}
            }
        }
        stats
    }
}

/// One achievement definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Achievement {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
}

impl Achievement {
    /// Every achievement, in panel order.
    pub const ALL: [Achievement; 11] = [
        Achievement {
            id: "first-bite",
            title: "First Bite",
            description: "Eat your first food",
        },
        Achievement {
            id: "snack-attack",
            title: "Snack Attack",
            description: "Eat 25 foods · lifetime",
        },
        Achievement {
            id: "golden-touch",
            title: "Golden Touch",
            description: "Eat a golden bonus",
        },
        Achievement {
            id: "golden-hoarder",
            title: "Golden Hoarder",
            description: "Eat 10 golden bonuses · lifetime",
        },
        Achievement {
            id: "combo-starter",
            title: "Combo Starter",
            description: "Reach a ×3 multiplier",
        },
        Achievement {
            id: "combo-master",
            title: "Combo Master",
            description: "Reach a ×5 multiplier",
        },
        Achievement {
            id: "powered-up",
            title: "Powered Up",
            description: "Collect a power-up",
        },
        Achievement {
            id: "winner",
            title: "Winner",
            description: "Fill the board and win a round",
        },
        Achievement {
            id: "maze-master",
            title: "Maze Master",
            description: "Win in Maze mode",
        },
        Achievement {
            id: "zenith",
            title: "Zenith",
            description: "Fill the board in Zen mode",
        },
        Achievement {
            id: "veteran",
            title: "Veteran",
            description: "Finish 25 rounds",
        },
    ];

    pub fn by_id(id: &str) -> Option<Achievement> {
        Achievement::ALL.iter().copied().find(|a| a.id == id)
    }

    fn is_unlocked_for(self, stats: &Stats) -> bool {
        match self.id {
            "first-bite" => stats.total_foods >= 1,
            "snack-attack" => stats.total_foods >= 25,
            "golden-touch" => stats.total_golden >= 1,
            "golden-hoarder" => stats.total_golden >= 10,
            "combo-starter" => stats.best_multiplier >= 3,
            "combo-master" => stats.best_multiplier >= 5,
            "powered-up" => stats.total_powerups >= 1,
            "winner" => stats.wins >= 1,
            "maze-master" => stats.maze_wins >= 1,
            "zenith" => stats.zen_wins >= 1,
            "veteran" => stats.finished >= 25,
            _ => false,
        }
    }
}

/// Tracks lifetime stats and already-unlocked achievement ids, reporting
/// each achievement once, at the moment it unlocks.
#[derive(Clone, Debug)]
pub struct AchievementEngine {
    pub stats: Stats,
    pub unlocked: Vec<String>,
}

impl AchievementEngine {
    pub fn new(stats: Stats, unlocked: Vec<String>) -> Self {
        Self { stats, unlocked }
    }

    pub fn is_unlocked(&self, id: &str) -> bool {
        self.unlocked.iter().any(|u| u == id)
    }

    /// Fold one tick's events (in the given mode) into the stats and return
    /// any achievements unlocked by them.
    pub fn on_events(&mut self, events: &[StepEvent], mode: Mode) -> Vec<Achievement> {
        for event in events {
            match event {
                StepEvent::AteFood { multiplier, .. } => {
                    self.stats.total_foods = self.stats.total_foods.saturating_add(1);
                    self.stats.best_multiplier = self.stats.best_multiplier.max(*multiplier);
                }
                StepEvent::AteBonus { multiplier, .. } => {
                    self.stats.total_golden = self.stats.total_golden.saturating_add(1);
                    self.stats.best_multiplier = self.stats.best_multiplier.max(*multiplier);
                }
                StepEvent::BonusExpired
                | StepEvent::PowerUpExpired
                | StepEvent::Teleported { .. } => {}
                StepEvent::PowerUpCollected { .. } => {
                    self.stats.total_powerups = self.stats.total_powerups.saturating_add(1);
                }
                StepEvent::Died => {
                    self.stats.finished = self.stats.finished.saturating_add(1);
                }
                StepEvent::Won => {
                    self.stats.finished = self.stats.finished.saturating_add(1);
                    self.stats.wins = self.stats.wins.saturating_add(1);
                    match mode {
                        Mode::Maze => {
                            self.stats.maze_wins = self.stats.maze_wins.saturating_add(1);
                        }
                        Mode::Zen => {
                            self.stats.zen_wins = self.stats.zen_wins.saturating_add(1);
                        }
                        _ => {}
                    }
                }
            }
        }
        let mut newly = Vec::new();
        for achievement in Achievement::ALL {
            if !self.is_unlocked(achievement.id) && achievement.is_unlocked_for(&self.stats) {
                self.unlocked.push(achievement.id.to_string());
                newly.push(achievement);
            }
        }
        newly
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh_engine() -> AchievementEngine {
        AchievementEngine::new(Stats::default(), Vec::new())
    }

    #[test]
    fn first_food_unlocks_first_bite_only_once() {
        let mut engine = fresh_engine();
        let food = StepEvent::AteFood {
            points: 10,
            multiplier: 1,
        };
        let newly = engine.on_events(&[food], Mode::Classic);
        assert_eq!(newly.len(), 1);
        assert_eq!(newly[0].id, "first-bite");
        assert_eq!(engine.on_events(&[food], Mode::Classic), Vec::new());
        assert_eq!(engine.stats.total_foods, 2);
    }

    #[test]
    fn golden_and_combo_achievements_unlock() {
        let mut engine = fresh_engine();
        let newly = engine.on_events(
            &[StepEvent::AteBonus {
                points: 250,
                multiplier: 5,
            }],
            Mode::Classic,
        );
        let ids: Vec<&str> = newly.iter().map(|a| a.id).collect();
        assert_eq!(ids, vec!["golden-touch", "combo-starter", "combo-master"]);
        let newly = engine.on_events(
            &[StepEvent::PowerUpCollected {
                kind: crate::game::PowerKind::Ghost,
            }],
            Mode::Classic,
        );
        assert!(newly.iter().any(|a| a.id == "powered-up"));
        assert_eq!(engine.stats.total_powerups, 1);
        assert_eq!(engine.stats.best_multiplier, 5);
    }

    #[test]
    fn golden_hoarder_needs_ten_golden() {
        let mut engine = fresh_engine();
        let golden = StepEvent::AteBonus {
            points: 50,
            multiplier: 1,
        };
        for _ in 0..9 {
            engine.on_events(&[golden], Mode::Classic);
        }
        assert!(!engine.is_unlocked("golden-hoarder"));
        let newly = engine.on_events(&[golden], Mode::Classic);
        assert!(newly.iter().any(|a| a.id == "golden-hoarder"));
    }

    #[test]
    fn mode_wins_unlock_their_achievements() {
        let mut engine = fresh_engine();
        let ids: Vec<&str> = engine
            .on_events(&[StepEvent::Won], Mode::Maze)
            .iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(ids, vec!["winner", "maze-master"]);

        let mut engine = fresh_engine();
        let ids: Vec<&str> = engine
            .on_events(&[StepEvent::Won], Mode::Zen)
            .iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(ids, vec!["winner", "zenith"]);

        let mut engine = fresh_engine();
        let ids: Vec<&str> = engine
            .on_events(&[StepEvent::Won], Mode::Classic)
            .iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(ids, vec!["winner"]);
        assert_eq!(engine.stats.wins, 1);
        assert_eq!(engine.stats.finished, 1);
        assert_eq!(engine.stats.maze_wins, 0);
        assert_eq!(engine.stats.zen_wins, 0);
    }

    #[test]
    fn pre_unlocked_and_seeded_stats_are_honoured() {
        // first-bite already unlocked with 24 lifetime foods: the next food
        // unlocks only snack-attack (no re-report of first-bite).
        let mut engine = AchievementEngine::new(
            Stats {
                total_foods: 24,
                ..Stats::default()
            },
            vec!["first-bite".to_string()],
        );
        let ids: Vec<&str> = engine
            .on_events(
                &[StepEvent::AteFood {
                    points: 10,
                    multiplier: 1,
                }],
                Mode::Classic,
            )
            .iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(ids, vec!["snack-attack"]);

        // Seeded at 24 with nothing unlocked: one food unlocks both, in
        // ALL order.
        let mut engine = AchievementEngine::new(
            Stats {
                total_foods: 24,
                ..Stats::default()
            },
            Vec::new(),
        );
        let ids: Vec<&str> = engine
            .on_events(
                &[StepEvent::AteFood {
                    points: 10,
                    multiplier: 1,
                }],
                Mode::Classic,
            )
            .iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(ids, vec!["first-bite", "snack-attack"]);
    }

    #[test]
    fn stats_saturate_at_max_instead_of_wrapping() {
        let mut engine = AchievementEngine::new(
            Stats {
                total_foods: u32::MAX,
                finished: u32::MAX,
                wins: u32::MAX,
                ..Stats::default()
            },
            Vec::new(),
        );
        engine.on_events(
            &[
                StepEvent::AteFood {
                    points: 10,
                    multiplier: 1,
                },
                StepEvent::Died,
                StepEvent::Won,
            ],
            Mode::Classic,
        );
        assert_eq!(engine.stats.total_foods, u32::MAX);
        assert_eq!(engine.stats.finished, u32::MAX);
        assert_eq!(engine.stats.wins, u32::MAX);
    }

    #[test]
    fn veteran_unlocks_on_the_twenty_fifth_finished_round() {
        let mut engine = fresh_engine();
        for _ in 0..24 {
            engine.on_events(&[StepEvent::Died], Mode::Classic);
        }
        assert!(!engine.is_unlocked("veteran"));
        let newly = engine.on_events(&[StepEvent::Died], Mode::Classic);
        assert!(newly.iter().any(|a| a.id == "veteran"));
        assert_eq!(engine.stats.finished, 25);
        assert_eq!(engine.stats.wins, 0);
    }

    #[test]
    fn stats_storage_round_trips_and_tolerates_junk() {
        let stats = Stats {
            total_foods: 42,
            total_golden: 3,
            best_multiplier: 4,
            finished: 9,
            wins: 2,
            maze_wins: 1,
            zen_wins: 0,
            total_powerups: 20,
        };
        // Literal pin: renaming a key on both sides must not pass silently.
        assert_eq!(
            stats.to_storage_string(),
            "foods:42,golden:3,mult:4,finished:9,wins:2,maze_wins:1,zen_wins:0,powerups:20"
        );
        assert_eq!(
            Stats::from_storage_string(&stats.to_storage_string()),
            stats
        );
        // Pre-powerups stored format parses with total_powerups = 0.
        assert_eq!(
            Stats::from_storage_string(
                "foods:42,golden:3,mult:4,finished:9,wins:2,maze_wins:1,zen_wins:0"
            ),
            Stats {
                total_powerups: 0,
                ..stats
            }
        );
        assert_eq!(Stats::from_storage_string(""), Stats::default());
        assert_eq!(Stats::from_storage_string("junk"), Stats::default());
        let partial = Stats::from_storage_string("foods:7,bogus:1,golden:x,wins:2");
        assert_eq!(partial.total_foods, 7);
        assert_eq!(partial.total_golden, 0);
        assert_eq!(partial.wins, 2);
    }

    #[test]
    fn achievement_ids_are_unique_and_lookup_works() {
        let mut ids: Vec<&str> = Achievement::ALL.iter().map(|a| a.id).collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count);
        assert_eq!(Achievement::by_id("zenith").unwrap().title, "Zenith");
        assert_eq!(Achievement::by_id("nope"), None);
    }
}
