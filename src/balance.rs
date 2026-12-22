// Economy
pub const BASE_CAPITAL_GOLD_PER_SEC: f32 = 3.5;
pub const MINE_MAX_GOLD_PER_SEC: f32 = 8.0;
pub const MINE_RAMP_DURATION_SEC: f32 = 10.0;
pub const POP_CAP_BASE: usize = 60;
pub const POP_CAP_PER_REGION: usize = 20;
pub const POP_CAP_SOFT_MAX: usize = 280;
pub const TRAIN_INTERVAL_SEC: f32 = 0.45;

// Army
pub const STARTING_GOLD: f32 = 120.0;
pub const STARTING_ARMIES: usize = 2;
pub const MOVE_DISENGAGE_DURATION: f32 = 2.0;
pub const STRONGHOLD_SNAP_RADIUS: f32 = 36.0;
pub const INTERCEPT_CLUSTER_RADIUS: f32 = 140.0;
pub const INTERCEPT_CLUSTER_BREAK_RADIUS: f32 = 280.0;
pub const INTERCEPT_REPATH_DIST: f32 = 40.0;
pub const INTERCEPT_REPATH_COOLDOWN: f32 = 0.5;

// Soldier
pub const SQUAD_SIZE: u16 = 4;
pub const SOLDIER_COST: f32 = 5.0;
pub const SOLDIER_MAX_HP: f32 = 45.0;
pub const SOLDIER_MOVE_SPEED: f32 = 50.0;
pub const SOLDIER_ATTACK_DAMAGE: f32 = 9.0;
pub const SOLDIER_ATTACK_RANGE: f32 = 12.0;
pub const SOLDIER_ATTACK_COOLDOWN: f32 = 0.80;
pub const SOLDIER_AGGRO_RADIUS: f32 = 76.0;

// Combat
pub const UNSUPPLIED_DAMAGE_MULTIPLIER: f32 = 0.75;
pub const MAX_CHASE_DISTANCE: f32 = 96.0;
pub const HOLD_MARCH_AGGRO_RADIUS: f32 = 26.0;
pub const HOLD_MARCH_DROP_RADIUS: f32 = 30.0;
pub const HOLD_DEFEND_AGGRO_RADIUS: f32 = 56.0;
pub const HOLD_DEFEND_LEASH_RADIUS: f32 = 64.0;
pub const CHASE_ENGAGE_TIMEOUT: f32 = 2.5;
pub const CHASE_ORIGIN_LEASH: f32 = 110.0;
pub const SIEGE_RADIUS: f32 = 44.0;
pub const SIEGE_DPS_PER_UNIT: f32 = 4.5;
pub const SIEGE_DPS_CAP: f32 = 36.0;
pub const STRONGHOLD_REGEN_DURATION: f32 = 20.0;
pub const STRONGHOLD_CAPTURE_HP_RATIO: f32 = 0.30;
pub const DEFAULT_STRONGHOLD_MAX_HP: f32 = 100.0;
pub const CAPITAL_MAX_HP: f32 = 200.0;

// AI
pub const CAPITULATION_REGION_RATIO: f32 = 0.15;
pub const NEUTRAL_STRONGHOLD_HP: f32 = 60.0;
pub const AI_HOP_DISTANCE_WEIGHT: f32 = 1.5;
pub const AI_UNREACHABLE_HOPS: f32 = 16.0;
pub const AI_TARGET_COMMIT_BONUS: f32 = 14.0;
pub const AI_SIEGE_COMMIT_BONUS: f32 = 16.0;
pub const AI_AMPHIBIOUS_PENALTY: f32 = 18.0;
pub const AI_SUPPLY_CUTOFF_REGION_BONUS: f32 = 7.0;
pub const AI_SUPPLY_CUTOFF_MINE_BONUS: f32 = 12.0;
pub const AI_SUPPLY_CUTOFF_MAX_BONUS: f32 = 28.0;

// Map generation
pub const BARRIER_RATIO: f32 = 0.20;
pub const RIVER_PROBABILITY: f32 = 0.70;
pub const CAPITAL_HP: f32 = 200.0;
pub const NEUTRAL_HP: f32 = 60.0;
pub const FOREST_BLOB_COUNT: usize = 20;
pub const HILLS_BLOB_COUNT: usize = 14;
pub const ROAD_EXTRA_EDGE_SHARE: f32 = 0.15;
pub const MINE_RATIO: f32 = 0.42;
