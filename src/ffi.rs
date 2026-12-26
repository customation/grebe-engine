// SPDX-License-Identifier: MIT
//! The C surface, declared once.
//!
//! Mirrors `grebe/src/bgdb_engine.h`, and the one function
//! `native/grebe_position.cpp` adds. A wrong field order here would not crash:
//! it would evaluate another board. So [`verify_layout`] compares every size
//! and offset with the ones Grebe's own `bgdb_layout` reports, as compiled into
//! this binary, and the engine refuses to start on a difference.

use std::mem::{offset_of, size_of};
use std::os::raw::{c_char, c_float, c_int};

pub const POINT_SLOTS: usize = 25;
pub const MAX_HOPS: usize = 4;
pub const PROBABILITIES: usize = 5;
pub const VERDICT_LEN: usize = 16;
const SUCCESSOR_LEN: usize = 27;
const MAX_PLAYS: usize = 4096;

/// `BGDB_ROOT_FILTER`: how many plays, best first by the static ranking, a
/// checker decision searches.
pub const ROOT_FILTER: usize = 8;

/// `BGDB_CUBE_*`: the two cube methods Grebe's rule uses.
pub const CUBE_METHOD_FULL: c_int = 2;
pub const CUBE_METHOD_LEAF: c_int = 3;
/// `BGDB_CHECKER_LEAF`, the engine's default checker method.
pub const CHECKER_METHOD_LEAF: c_int = 4;

/// `bgdb_pos.cube_owner`.
pub const CUBE_CENTERED: c_int = 0;
pub const CUBE_ON_ROLL: c_int = 1;
pub const CUBE_OPPONENT: c_int = -1;

/// `bgdb_pos`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Position {
    pub me: [u8; POINT_SLOTS],
    pub opp: [u8; POINT_SLOTS],
    pub me_bar: u8,
    pub opp_bar: u8,
    pub me_off: u8,
    pub opp_off: u8,
    pub cube_value: c_int,
    pub cube_owner: c_int,
    pub me_away: c_int,
    pub opp_away: c_int,
    pub crawford: c_int,
    pub jacoby: c_int,
    pub cube_efficiency: c_float,
}

/// `bgdb_play`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Play {
    pub hops: c_int,
    pub moves: [[i8; 2]; MAX_HOPS],
    pub successor: [c_char; SUCCESSOR_LEN],
    /// win, win gammon, win backgammon, lose gammon, lose backgammon.
    pub probabilities: [c_float; PROBABILITIES],
    pub cubeless_equity: c_float,
    pub cubeful_equity: c_float,
    /// The depth this play was searched at; 0 for a play outside the filter.
    pub eval_ply: c_int,
}

/// `bgdb_checker_result`.
#[repr(C)]
pub struct CheckerResult {
    pub count: c_int,
    pub plays: [Play; MAX_PLAYS],
    pub leaf_calls: u64,
}

/// `bgdb_cube_result`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CubeResult {
    pub probabilities: [c_float; PROBABILITIES],
    pub no_double: c_float,
    pub double_take: c_float,
    pub double_pass: c_float,
    pub verdict: [c_char; VERDICT_LEN],
    pub leaf_calls: u64,
}

/// `bgdb_engine`, which only the C side looks inside.
#[repr(C)]
pub struct RawEngine {
    _private: [u8; 0],
}

extern "C" {
    pub fn bgdb_open(weights: *const u8, len: usize) -> *mut RawEngine;
    pub fn bgdb_close(engine: *mut RawEngine);
    pub fn bgdb_set_bearoff(engine: *mut RawEngine, table: *const u8, len: usize) -> c_int;
    pub fn bgdb_set_options(
        engine: *mut RawEngine,
        simd: c_int,
        sparse: c_int,
        batch: c_int,
        tile: c_int,
        cube: c_int,
    ) -> c_int;
    pub fn bgdb_set_bearoff_ts(engine: *mut RawEngine, on: c_int) -> c_int;
    pub fn bgdb_set_checker_method(engine: *mut RawEngine, method: c_int) -> c_int;
    #[allow(clippy::too_many_arguments)]
    pub fn bgdb_eval_checker_part(
        engine: *mut RawEngine,
        position: *const Position,
        die1: c_int,
        die2: c_int,
        ply: c_int,
        full_width: c_int,
        rank_lo: c_int,
        rank_hi: c_int,
        out: *mut CheckerResult,
    ) -> c_int;
    /// `native/grebe_position.cpp`.
    pub fn grebe_eval_position(
        engine: *mut RawEngine,
        position: *const Position,
        ply: c_int,
        out: *mut CubeResult,
        may_double: *mut c_int,
    ) -> c_int;
    fn bgdb_layout(out: *mut i32) -> c_int;
}

/// What this file says the layouts are, in `bgdb_layout`'s order.
const LAYOUT: [(&str, usize); 33] = [
    ("bgdb_pos", size_of::<Position>()),
    ("bgdb_pos.me", offset_of!(Position, me)),
    ("bgdb_pos.opp", offset_of!(Position, opp)),
    ("bgdb_pos.me_bar", offset_of!(Position, me_bar)),
    ("bgdb_pos.opp_bar", offset_of!(Position, opp_bar)),
    ("bgdb_pos.me_off", offset_of!(Position, me_off)),
    ("bgdb_pos.opp_off", offset_of!(Position, opp_off)),
    ("bgdb_pos.cube_value", offset_of!(Position, cube_value)),
    ("bgdb_pos.cube_owner", offset_of!(Position, cube_owner)),
    ("bgdb_pos.me_away", offset_of!(Position, me_away)),
    ("bgdb_pos.opp_away", offset_of!(Position, opp_away)),
    ("bgdb_pos.crawford", offset_of!(Position, crawford)),
    ("bgdb_pos.jacoby", offset_of!(Position, jacoby)),
    ("bgdb_pos.cube_efficiency", offset_of!(Position, cube_efficiency)),
    ("bgdb_play", size_of::<Play>()),
    ("bgdb_play.nmoves", offset_of!(Play, hops)),
    ("bgdb_play.moves", offset_of!(Play, moves)),
    ("bgdb_play.successor", offset_of!(Play, successor)),
    ("bgdb_play.probs", offset_of!(Play, probabilities)),
    ("bgdb_play.cubeless_equity", offset_of!(Play, cubeless_equity)),
    ("bgdb_play.cubeful_equity", offset_of!(Play, cubeful_equity)),
    ("bgdb_play.eval_ply", offset_of!(Play, eval_ply)),
    ("bgdb_checker_result", size_of::<CheckerResult>()),
    ("bgdb_checker_result.nplays", offset_of!(CheckerResult, count)),
    ("bgdb_checker_result.plays", offset_of!(CheckerResult, plays)),
    ("bgdb_checker_result.leaf_calls", offset_of!(CheckerResult, leaf_calls)),
    ("bgdb_cube_result", size_of::<CubeResult>()),
    ("bgdb_cube_result.probs", offset_of!(CubeResult, probabilities)),
    ("bgdb_cube_result.no_double", offset_of!(CubeResult, no_double)),
    ("bgdb_cube_result.double_take", offset_of!(CubeResult, double_take)),
    ("bgdb_cube_result.double_pass", offset_of!(CubeResult, double_pass)),
    ("bgdb_cube_result.verdict", offset_of!(CubeResult, verdict)),
    ("bgdb_cube_result.leaf_calls", offset_of!(CubeResult, leaf_calls)),
];

/// `js/engine.mjs` hands `bgdb_layout` this many slots; so does this.
const LAYOUT_SLOTS: usize = 64;

pub fn verify_layout() -> Result<(), String> {
    let mut reported = [0i32; LAYOUT_SLOTS];
    // SAFETY: bgdb_layout writes fewer entries than the LAYOUT_SLOTS its own
    // JavaScript caller allocates.
    let count = unsafe { bgdb_layout(reported.as_mut_ptr()) };
    if count as usize != LAYOUT.len() {
        return Err(format!(
            "Grebe reports {count} layout entries and src/ffi.rs mirrors {}",
            LAYOUT.len()
        ));
    }
    for ((name, ours), theirs) in LAYOUT.iter().zip(reported) {
        if *ours != theirs as usize {
            return Err(format!("{name} is {theirs} in Grebe and {ours} in src/ffi.rs"));
        }
    }
    Ok(())
}
