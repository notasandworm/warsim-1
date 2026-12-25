//! Single source of truth for gameplay balance, terrain/naval tuning, combat,
//! Macro AI weights, and map generation constants.

// --- Economy & Build Queue ---

pub const STARTING_GOLD: f32 = 120.0;
pub const BASE_CAPITAL_GOLD_PER_SEC: f32 = 3.5;
pub const MINE_MAX_GOLD_PER_SEC: f32 = 5.5;
pub const MINE_RAMP_DURATION_SEC: f32 = 10.0;
pub const TRAIN_INTERVAL_SEC: f32 = 0.45;
pub const REINFORCE_TIER1_MULT: f32 = 0.60;
pub const REINFORCE_TIER2_MULT: f32 = 0.85;
pub const REINFORCE_TIER3_MULT: f32 = 1.15;
pub const CONTESTED_REINFORCE_SPEED_MULT: f32 = 0.50;
pub const ROAD_BUILD_COST: f32 = 40.0;
pub const ROAD_BUILD_TIME_SEC: f32 = 5.0;
pub const PORT_BUILD_COST: f32 = 200.0;
pub const PORT_BUILD_TIME_SEC: f32 = 14.0;
pub const PORT_RAZED_ON_CAPTURE: bool = true;
pub const FORT_BUILD_COST: f32 = 180.0;
pub const FORT_BUILD_TIME_SEC: f32 = 28.0;
pub const FORT_UPKEEP_PER_SEC: f32 = 1.5;
pub const FORT_MAX_PER_NATION: usize = 3;
pub const FORT_MIN_HOP_DISTANCE: u32 = 2;
pub const FORT_RAZED_ON_CAPTURE: bool = true;
/// Soldier auto-training speed multiplier while an active build timer is counting down.
/// Saving Gold for a queued build still pauses training 100%; set to 0.0 for full pause during construction.
pub const BUILD_ACTIVE_TRAIN_SPEED_MULT: f32 = 0.35;
pub const SOLDIER_UPKEEP_PER_SEC: f32 = 0.08;

// --- Population Cap ---

pub const POP_CAP_BASE: usize = 40;
pub const POP_CAP_PER_REGION: usize = 10;
pub const POP_CAP_SOFT_MAX: usize = 280;

// --- Army & Orders ---

pub const STARTING_ARMIES: usize = 1;
pub const MAX_ARMIES: usize = 2;
pub const SPLIT_MIN_SOLDIERS: u16 = 8;
pub const MOVE_DISENGAGE_DURATION: f32 = 2.0;
pub const STRONGHOLD_SNAP_RADIUS: f32 = 36.0;
pub const INTERCEPT_CLUSTER_RADIUS: f32 = 140.0;
pub const INTERCEPT_CLUSTER_BREAK_RADIUS: f32 = 280.0;
pub const INTERCEPT_REPATH_DIST: f32 = 40.0;
pub const INTERCEPT_REPATH_COOLDOWN: f32 = 0.5;

// --- Soldier & Micro Combat ---

pub const TRAIN_BATCH_SIZE: u16 = 4;
pub const MANIPLE_CAPACITY: u16 = 8;
pub const VISUAL_SOLDIERS_PER_POP: u16 = 5;
pub const MANIPLE_FRONT_COLS: u16 = 8;
pub const MANIPLE_SOLDIER_SIZE: f32 = 1.9;
pub const MANIPLE_COL_SPACING: f32 = 2.5;
pub const MANIPLE_ROW_SPACING: f32 = 2.4;
pub const MANIPLE_FACING_TURN_RATE: f32 = 8.0;
pub const MANIPLE_MERGE_RADIUS: f32 = 34.0;
pub const MANIPLE_MERGE_STRIDE_TICKS: u64 = 30;
pub const SOLDIER_COST: f32 = 6.0;
pub const SOLDIER_MAX_HP: f32 = 45.0;
pub const SOLDIER_MOVE_SPEED: f32 = 50.0;
pub const SOLDIER_ATTACK_DAMAGE: f32 = 9.0;
pub const SOLDIER_ATTACK_RANGE: f32 = 20.0;
pub const SOLDIER_ATTACK_COOLDOWN: f32 = 0.80;
pub const SOLDIER_AGGRO_RADIUS: f32 = 76.0;
pub const UNSUPPLIED_DAMAGE_MULTIPLIER: f32 = 0.75;
pub const UNSUPPLIED_SIEGE_MULTIPLIER: f32 = 0.50;
pub const SUPPLY_RESERVE_MAX_SEC: f32 = 12.0;
pub const SUPPLY_RESERVE_REFILL_RATE: f32 = 2.0;
pub const STARVING_DAMAGE_MULTIPLIER: f32 = 0.60;
pub const STARVING_MOVE_SPEED_MULT: f32 = 0.75;
pub const STARVING_SIEGE_MULTIPLIER: f32 = 0.25;
pub const STARVING_ATTRITION_HP_PER_SEC: f32 = 1.2;
pub const MAX_CHASE_DISTANCE: f32 = 96.0;
pub const HOLD_MARCH_AGGRO_RADIUS: f32 = 26.0;
pub const HOLD_MARCH_DROP_RADIUS: f32 = 30.0;
pub const HOLD_DEFEND_AGGRO_RADIUS: f32 = 56.0;
pub const HOLD_DEFEND_LEASH_RADIUS: f32 = 64.0;
pub const CHASE_ENGAGE_TIMEOUT: f32 = 2.5;
pub const CHASE_ORIGIN_LEASH: f32 = 110.0;
pub const SEPARATION_DIAMETER: f32 = 18.5;
pub const SEPARATION_PUSH_STRENGTH: f32 = 46.0;
pub const BANNER_HOLD_RADIUS: f32 = 42.0;
pub const BANNER_SETTLE_RADIUS: f32 = 12.0;
pub const BANNER_SETTLE_SPEED_MULT: f32 = 0.35;
pub const MELEE_DISENGAGE_RANGE_MULT: f32 = 1.25;
pub const TARGET_ACQUIRE_STRIDE_TICKS: u64 = 10;

// --- Strongholds, Siege & Match Rules ---

pub const SIEGE_RADIUS: f32 = 44.0;
pub const SIEGE_DPS_PER_UNIT: f32 = 4.5;
pub const SIEGE_DPS_CAP: f32 = 36.0;
pub const STRONGHOLD_REGEN_DURATION: f32 = 20.0;
pub const STRONGHOLD_CAPTURE_HP_RATIO: f32 = 0.30;
pub const NEUTRAL_STRONGHOLD_HP: f32 = 60.0;
pub const DEFAULT_STRONGHOLD_MAX_HP: f32 = 150.0;
pub const FORT_STRONGHOLD_MAX_HP: f32 = 300.0;
pub const CAPITAL_MAX_HP: f32 = 450.0;
pub const UNSUPPLIED_STRONGHOLD_SIEGE_TAKEN_MULT: f32 = 1.50;
pub const CAPITULATION_REGION_RATIO: f32 = 0.15;
pub const EXPANSION_OVER_NEUTRAL_RATIO: f32 = 1.0 / 3.0;

// --- Terrain, Overlays & Naval/Disembark ---

/// Global multiplier scaling natural land terrain (`Forest`, `Hills`) speed, combat,
/// and path-cost deviations around neutral `1.0`.
/// `0.0` disables natural terrain modifiers while keeping Roads, Water, and Cliffs/Rivers intact.
pub const TERRAIN_EFFECT_SCALE: f32 = 1.0;

pub const PLAINS_PATH_COST: u32 = 10;
pub const PLAINS_MOVE_SPEED_MULT: f32 = 1.0;
pub const PLAINS_DAMAGE_DEALT_MULT: f32 = 1.0;
pub const PLAINS_DAMAGE_TAKEN_MULT: f32 = 1.0;

pub const FOREST_PATH_COST: u32 = 14;
pub const FOREST_MOVE_SPEED_MULT: f32 = 0.75;
pub const FOREST_DAMAGE_DEALT_MULT: f32 = 1.0;
pub const FOREST_DAMAGE_TAKEN_MULT: f32 = 0.80;

pub const HILLS_PATH_COST: u32 = 13;
pub const HILLS_MOVE_SPEED_MULT: f32 = 0.80;
pub const HILLS_DAMAGE_DEALT_MULT: f32 = 1.20;
pub const HILLS_DAMAGE_TAKEN_MULT: f32 = 1.0;

pub const IMPASSABLE_PATH_COST: u32 = u32::MAX;
pub const IMPASSABLE_MOVE_SPEED_MULT: f32 = 0.0;

pub const ROAD_PATH_COST: u32 = 7;
pub const ROAD_MOVE_SPEED_MULT: f32 = 1.30;

pub const BRIDGE_PATH_COST: u32 = 10;
pub const BRIDGE_MOVE_SPEED_MULT: f32 = 1.0;
pub const BRIDGE_WIDTH_CELLS: usize = 5;

pub const SHALLOW_WATER_PATH_COST: u32 = 26;
pub const SHALLOW_WATER_MOVE_SPEED_MULT: f32 = 0.55;
pub const DEEP_WATER_PATH_COST: u32 = 36;
pub const DEEP_WATER_MOVE_SPEED_MULT: f32 = 0.50;
pub const WATER_DAMAGE_DEALT_MULT: f32 = 0.40;
pub const WATER_DAMAGE_TAKEN_MULT: f32 = 1.60;

pub const DISEMBARK_DEBUFF_DURATION: f32 = 2.5;
pub const DISEMBARK_MOVE_SPEED_MULT: f32 = 0.80;
pub const DISEMBARK_DAMAGE_DEALT_MULT: f32 = 0.80;
pub const DISEMBARK_DAMAGE_TAKEN_MULT: f32 = 1.25;
/// Multiplier applied to supply reserve drain while a unit is embarked on water.
/// `0.0` pauses reserve drain at sea; `1.0` uses the full land drain rate.
pub const EMBARKED_SUPPLY_DRAIN_MULT: f32 = 0.0;
pub const MIN_MOVE_SPEED_MULT: f32 = 0.35;
pub const MIN_DAMAGE_DEALT_MULT: f32 = 0.30;
pub const MIN_DAMAGE_TAKEN_MULT: f32 = 0.40;
pub const MAX_DAMAGE_TAKEN_MULT: f32 = 1.75;

pub const WALL_ADJACENT_PENALTY: u32 = 20;

// --- Macro AI Scoring, Thresholds & Personalities ---

pub const AI_TICK_INTERVALS: [f32; 4] = [1.55, 1.70, 1.85, 2.00];
/// Base `(aggression, greed, opportunism)` multipliers assigned across AI factions.
pub const AI_BASE_PERSONALITIES: [(f32, f32, f32); 4] = [
    (1.05, 1.00, 1.00),
    (1.25, 0.90, 1.15),
    (0.90, 1.30, 1.05),
    (1.00, 1.05, 1.30),
];
pub const AI_PERSONALITY_JITTER: f32 = 0.10;
pub const AI_PERSONALITY_MIN: f32 = 0.50;

pub const AI_HOP_DISTANCE_WEIGHT: f32 = 1.5;
pub const AI_UNREACHABLE_HOPS: f32 = 16.0;
pub const AI_TARGET_COMMIT_BONUS: f32 = 14.0;
pub const AI_SIEGE_COMMIT_BONUS: f32 = 16.0;
pub const AI_SIEGE_COMMIT_HP_RATIO: f32 = 0.95;
pub const AI_AMPHIBIOUS_PENALTY: f32 = 18.0;
pub const AI_SUPPLY_CUTOFF_REGION_BONUS: f32 = 7.0;
pub const AI_SUPPLY_CUTOFF_MINE_BONUS: f32 = 12.0;
pub const AI_SUPPLY_CUTOFF_MAX_BONUS: f32 = 28.0;

pub const AI_DEFEND_THREAT_BASE: f32 = 35.0;
pub const AI_DEFEND_ENEMY_UNIT_WEIGHT: f32 = 3.5;
pub const AI_DEFEND_CAPITAL_BONUS: f32 = 65.0;
pub const AI_DEFEND_MINE_BONUS: f32 = 30.0;
pub const AI_DEFEND_FORT_BONUS: f32 = 25.0;
pub const AI_DEFEND_BORDER_BASE: f32 = 8.0;
pub const AI_DEFEND_BORDER_MINE_BONUS: f32 = 12.0;

pub const AI_NEUTRAL_MINE_SCORE: f32 = 48.0;
pub const AI_NEUTRAL_CAPITAL_SCORE: f32 = 30.0;
pub const AI_NEUTRAL_STANDARD_SCORE: f32 = 28.0;
pub const AI_ENEMY_CAPITAL_SCORE: f32 = 56.0;
pub const AI_ENEMY_MINE_GREED_WEIGHT: f32 = 42.0;
pub const AI_ENEMY_MINE_AGGRO_WEIGHT: f32 = 10.0;
pub const AI_ENEMY_STANDARD_SCORE: f32 = 22.0;
pub const AI_OPPORTUNISM_BONUS: f32 = 18.0;
pub const AI_OFFENSE_RATIO_WEIGHT: f32 = 16.0;
pub const AI_OFFENSE_FORCE_RATIO_BONUS_CAP: f32 = 24.0;
pub const AI_OFFENSE_OUTNUMBERED_PENALTY_CAP: f32 = 22.0;
pub const AI_OFFENSE_LOCAL_COMMIT_WEIGHT: f32 = 0.4;
pub const AI_OFFENSE_LOCAL_COMMIT_CAP: f32 = 8.0;

pub const AI_DEFEND_TRIGGER_ENEMIES: u16 = 8;
pub const AI_DEFEND_STATE_MULT: f32 = 1.35;
pub const AI_EXPAND_NEUTRAL_BONUS: f32 = 12.0;
pub const AI_ATTACK_ENEMY_BONUS: f32 = 10.0;
pub const AI_REGROUP_ENTER_POP_RATIO: f32 = 0.20;
pub const AI_REGROUP_ENTER_MIN_SOLDIERS: u16 = 20;
pub const AI_REGROUP_EXIT_POP_RATIO: f32 = 0.35;
pub const AI_REGROUP_EXIT_MIN_SOLDIERS: u16 = 36;
pub const AI_OPENING_MUSTER_SOLDIERS: u16 = 20;
pub const AI_REINFORCE_ENTER_RATIO: f32 = 0.50;
pub const AI_REINFORCE_EXIT_RATIO: f32 = 0.85;
pub const AI_REINFORCE_MIN_GOLD: f32 = 24.0;
pub const AI_REINFORCE_FINISH_SIEGE_HP_RATIO: f32 = 0.50;
pub const AI_AMPHIBIOUS_MIN_SOLDIERS: u16 = 32;
pub const AI_AMPHIBIOUS_ABORT_MIN_SOLDIERS: u16 = 12;
pub const AI_AMPHIBIOUS_ABORT_SURVIVOR_RATIO: f32 = 0.35;
pub const AI_AMPHIBIOUS_ABORT_OUTNUMBER_RATIO: f32 = 2.0;
pub const AI_AMPHIBIOUS_ABORT_COOLDOWN_SEC: f32 = 10.0;
pub const AI_NAVAL_DETECT_RADIUS: f32 = 220.0;
pub const AI_STARVING_FINISH_SIEGE_HP_RATIO: f32 = 0.35;

pub const AI_FALLBACK_MAX_UNITS: u16 = 6;
pub const AI_FALLBACK_OUTNUMBER_RATIO: u16 = 2;
pub const AI_MIN_SPLIT_SOLDIERS: u16 = 24;
pub const AI_FORT_MIN_FRONT_HOPS: u32 = 3;
pub const AI_FORT_GOLD_RESERVE: f32 = 180.0;
pub const AI_ROAD_GOLD_RESERVE: f32 = 80.0;
pub const AI_ROAD_MIN_SOLDIERS: u16 = 24;

// --- Map Generation ---

pub const BARRIER_RATIO: f32 = 0.20;
pub const RIVER_PROBABILITY: f32 = 0.70;
pub const FOREST_BLOB_COUNT: usize = 20;
pub const HILLS_BLOB_COUNT: usize = 14;
pub const MINE_RATIO: f32 = 0.28;
