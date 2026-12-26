// SPDX-License-Identifier: MIT
//! Asking Grebe a question the way Grebe asks itself.
//!
//! The C engine applies no rule of its own about depth, cube efficiency or cube
//! method; Grebe's JavaScript API does (`grebe/js/grebe.mjs`, `localRequest.js`,
//! `cubeEfficiency.mjs`, `localGate.js`), and the strength its author publishes
//! is the strength of the two together. [`Request`] is that rule. The golden
//! answers in `grebe/test/` were recorded through the JavaScript, and
//! `tests` holds this file to them bit for bit.

use std::ffi::CStr;
use std::os::raw::c_int;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bep_protocol::gnubg_ids::{Board, CubeOwner, MatchContext};

use crate::ffi;

/// The two data files, beside the executable, under Grebe's own names.
const WEIGHTS: &str = "puretd-prob5-512-512-256-256.bin";
const BEAROFF: &str = "bearoff-os6-u16.bin";
/// A directory to read them from instead.
const DATA_ENV: &str = "GREBE_DATA";
/// How many threads one checker decision may use, instead of one per processor.
const THREADS_ENV: &str = "GREBE_THREADS";

/// Grebe answers a table ending from one score's table and rebuilds it for any
/// other, a second's work, and the two sides of a match are two scores. Its
/// author's advice is a pair of engines, one per side (`tableSlot`).
const TABLE_CORES: usize = 2;

const POINTS: usize = 24;
const HOME_POINTS: usize = 6;
const MOVER_BAR: usize = 25;
const OPPONENT_BAR: usize = 0;

/// The two-sided bearoff table's class: this many checkers a side at most.
const TABLE_CHECKERS: i32 = 6;
/// The Kazaross-XG2 table's edge. Grebe prices a longer score as 25-away;
/// this engine refuses it, because that is the price of another score.
const LONGEST_AWAY: u32 = 25;
/// HedgeHog's CUBE_MAX_VALUE.
const LARGEST_CUBE: u32 = 64;

/// `X_CONTACT`, `X_CUBE` and `X_BEAR_OFF` in cubeEfficiency.mjs.
const EFFICIENCY_CHECKER: f32 = 0.76;
const EFFICIENCY_CUBE: f32 = 0.66;
const EFFICIENCY_CUBE_BEAR_OFF: f32 = 0.70;

/// Grebe's tiers (`GREBE_TIERS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Quick,
    Smart,
}

/// `gatePhase` in localGate.js.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Contact,
    Race,
    BearOff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Question {
    Checker,
    Cube,
}

pub fn phase(board: &Board) -> Phase {
    // Each side's checker with the furthest to go, the bar being furthest.
    let mover = if board[MOVER_BAR] > 0 {
        Some(MOVER_BAR)
    } else {
        (1..=POINTS).rev().find(|point| board[*point] > 0)
    };
    let opponent = if board[OPPONENT_BAR] > 0 {
        Some(OPPONENT_BAR)
    } else {
        (1..=POINTS).find(|point| board[*point] < 0)
    };
    if let (Some(mover), Some(opponent)) = (mover, opponent) {
        if mover > opponent {
            return Phase::Contact;
        }
    }
    let mover_home = mover.is_none_or(|point| point <= HOME_POINTS);
    let opponent_home = opponent.is_none_or(|point| point > POINTS - HOME_POINTS);
    if mover_home || opponent_home { Phase::BearOff } else { Phase::Race }
}

/// Grebe's search depth, counted its own way: 0 is the bare network.
fn depth(tier: Tier, question: Question, phase: Phase) -> c_int {
    match (question, tier, phase) {
        (Question::Cube, _, _) => 2,
        (Question::Checker, Tier::Smart, _) => 2,
        (Question::Checker, Tier::Quick, Phase::Race) => 2,
        (Question::Checker, Tier::Quick, Phase::Contact | Phase::BearOff) => 1,
    }
}

/// `inTableClass` in localRequest.js: one to six checkers a side, all home.
fn in_table_class(board: &Board) -> bool {
    if board[MOVER_BAR] != 0 || board[OPPONENT_BAR] != 0 {
        return false;
    }
    let (mut mover, mut opponent) = (0, 0);
    for point in 1..=POINTS {
        let checkers = board[point];
        if checkers > 0 {
            if point > HOME_POINTS {
                return false;
            }
            mover += checkers;
        } else if checkers < 0 {
            if point <= POINTS - HOME_POINTS {
                return false;
            }
            opponent -= checkers;
        }
    }
    (1..=TABLE_CHECKERS).contains(&mover) && (1..=TABLE_CHECKERS).contains(&opponent)
}

/// The table holds cube values up to the first one that wins the match for
/// either side. It is indexed without a check, so a cube beyond that is kept
/// away from it and searched.
fn table_holds_cube(context: &MatchContext) -> bool {
    let longest = context.away1().max(context.away2());
    context.is_money() || context.cube_value <= longest.next_power_of_two()
}

#[derive(Debug)]
struct Request {
    position: ffi::Position,
    ply: c_int,
    cube_method: c_int,
    table: bool,
}

impl Request {
    fn new(
        board: &Board,
        context: &MatchContext,
        tier: Tier,
        question: Question,
    ) -> Result<Self, String> {
        let phase = phase(board);
        let (efficiency, cube_method) = match (question, phase) {
            // A checker play does not read the cube method; this is the default.
            (Question::Checker, _) => (EFFICIENCY_CHECKER, ffi::CUBE_METHOD_FULL),
            (Question::Cube, Phase::BearOff) => (EFFICIENCY_CUBE_BEAR_OFF, ffi::CUBE_METHOD_FULL),
            (Question::Cube, _) => (EFFICIENCY_CUBE, ffi::CUBE_METHOD_LEAF),
        };
        Ok(Self {
            position: position(board, context, efficiency)?,
            ply: depth(tier, question, phase),
            cube_method,
            table: in_table_class(board) && table_holds_cube(context),
        })
    }
}

fn position(board: &Board, context: &MatchContext, efficiency: f32) -> Result<ffi::Position, String> {
    if !context.cube_value.is_power_of_two() || context.cube_value > LARGEST_CUBE {
        return Err(format!(
            "a cube of {} is not one Grebe plays: it takes powers of two up to {LARGEST_CUBE}",
            context.cube_value
        ));
    }
    if !context.is_money() {
        for (score, whose) in
            [(context.mover_score, "the player on roll"), (context.opponent_score, "the opponent")]
        {
            let away = context.match_length.saturating_sub(score);
            if away == 0 {
                return Err(format!("{whose} has already won this {}-point match", context.match_length));
            }
            if away > LONGEST_AWAY {
                return Err(format!(
                    "{whose} is {away}-away, beyond the {LONGEST_AWAY} points of the Kazaross-XG2 \
                     match equity table"
                ));
            }
        }
        if context.crawford && context.cube_value != 1 {
            return Err(format!("a cube of {} in the Crawford game", context.cube_value));
        }
    }

    let mut position = ffi::Position {
        me_bar: board[MOVER_BAR] as u8,
        opp_bar: board[OPPONENT_BAR] as u8,
        cube_value: context.cube_value as c_int,
        cube_owner: match context.cube_owner {
            CubeOwner::Centered => ffi::CUBE_CENTERED,
            CubeOwner::Mover => ffi::CUBE_ON_ROLL,
            CubeOwner::Opponent => ffi::CUBE_OPPONENT,
        },
        me_away: context.away1() as c_int,
        opp_away: context.away2() as c_int,
        crawford: c_int::from(!context.is_money() && context.crawford),
        jacoby: c_int::from(context.is_money() && context.jacoby),
        cube_efficiency: efficiency,
        ..Default::default()
    };
    for point in 1..=POINTS {
        match board[point] {
            mine if mine > 0 => position.me[point] = mine as u8,
            theirs => position.opp[point] = (-theirs) as u8,
        }
    }
    Ok(position)
}

/// One evaluated play. The equity is the mover's, with the cube and the score.
#[derive(Debug, Clone)]
pub struct EvaluatedPlay {
    /// One `[from, to]` per die, in the mover's numbering: 25 the bar, 0 off.
    pub hops: Vec<[i8; 2]>,
    /// win, win gammon, win backgammon, lose gammon, lose backgammon.
    pub probabilities: [f32; ffi::PROBABILITIES],
    pub equity: f32,
    /// Whether the search looked at it, or only the network ranked it.
    pub searched: bool,
    /// Its place in the network's own ranking, by which a search is asked for.
    prescan_rank: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    NoDouble,
    Double,
    TooGood,
    /// The Crawford game, or a cube the opponent owns.
    NotAvailable,
}

/// A position before the roll.
#[derive(Debug, Clone, Copy)]
pub struct EvaluatedCube {
    pub probabilities: [f32; ffi::PROBABILITIES],
    pub no_double: f32,
    pub double_take: f32,
    pub double_pass: f32,
    pub verdict: Verdict,
    /// Janowski's cube efficiency at the leaves; `None` where the bearoff table
    /// answered and nothing was estimated.
    pub efficiency: Option<f32>,
}

impl EvaluatedCube {
    /// What the position is worth when the player on roll handles the cube
    /// correctly, as Grebe's own resignation rule values playing on.
    pub fn value(&self) -> f32 {
        match self.verdict {
            Verdict::NotAvailable => self.no_double,
            _ => self.no_double.max(self.double_take.min(self.double_pass)),
        }
    }
}

/// One of Grebe's engines. It holds scratch buffers, so it answers one question
/// at a time, on whichever thread has it.
struct Core {
    raw: *mut ffi::RawEngine,
    result: Box<ffi::CheckerResult>,
}

// SAFETY: a bgdb_engine is plain heap memory with no thread affinity and no
// state shared between engines; `&mut` keeps it to one thread at a time.
unsafe impl Send for Core {}

impl Core {
    fn open(weights: &[u8], bearoff: &[u8]) -> Result<Self, String> {
        // SAFETY: the buffer is `len` bytes and is copied before the call returns.
        let raw = unsafe { ffi::bgdb_open(weights.as_ptr(), weights.len()) };
        if raw.is_null() {
            return Err(format!(
                "Grebe did not load {WEIGHTS}. It is not the five-output perspective196 network, \
                 or the temporary directory cannot be written to: Grebe loads through a file there."
            ));
        }
        // SAFETY: an all-zero CheckerResult is valid (integers and floats), and
        // it is allocated on the heap, being too large for a stack.
        let result = unsafe { Box::<ffi::CheckerResult>::new_zeroed().assume_init() };
        let core = Self { raw, result };
        // SAFETY: the engine is open; the table is `len` bytes and is copied.
        if unsafe { ffi::bgdb_set_bearoff(core.raw, bearoff.as_ptr(), bearoff.len()) } != 0 {
            return Err(format!("{BEAROFF} is not a Grebe bearoff table"));
        }
        Ok(core)
    }

    fn apply(&mut self, request: &Request) -> Result<(), String> {
        const SIMD: c_int = 1;
        const SPARSE: c_int = 1;
        const BATCH: c_int = 1;
        const TILE: c_int = 4;
        // SAFETY: the engine is open.
        let refused = unsafe {
            ffi::bgdb_set_options(self.raw, SIMD, SPARSE, BATCH, TILE, request.cube_method) != 0
                || ffi::bgdb_set_bearoff_ts(self.raw, c_int::from(request.table)) != 0
                || ffi::bgdb_set_checker_method(self.raw, ffi::CHECKER_METHOD_LEAF) != 0
        };
        if refused { Err("Grebe refused its own options".to_string()) } else { Ok(()) }
    }

    /// Every play in the network's ranking, with the plays ranked `from..to`
    /// searched. From the bearoff table, every play exactly, best first.
    fn plays(
        &mut self,
        request: &Request,
        dice: (i32, i32),
        ranks: std::ops::Range<usize>,
    ) -> Result<Vec<EvaluatedPlay>, String> {
        self.apply(request)?;
        // SAFETY: the engine is open; `result` is the size the C writes to.
        let code = unsafe {
            ffi::bgdb_eval_checker_part(
                self.raw,
                &request.position,
                dice.0,
                dice.1,
                request.ply,
                0,
                ranks.start as c_int,
                ranks.end as c_int,
                &mut *self.result,
            )
        };
        if code != 0 {
            return Err(format!("Grebe refused the position ({code})"));
        }
        Ok(self.result.plays[..self.result.count as usize]
            .iter()
            .enumerate()
            .map(|(rank, play)| EvaluatedPlay {
                hops: play.moves[..play.hops as usize].to_vec(),
                probabilities: play.probabilities,
                equity: play.cubeful_equity,
                searched: play.eval_ply == request.ply,
                prescan_rank: rank,
            })
            .collect())
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        // SAFETY: opened by bgdb_open and closed exactly once.
        unsafe { ffi::bgdb_close(self.raw) };
    }
}

pub struct Engine {
    cores: Vec<Core>,
    threads: usize,
}

impl Engine {
    pub fn from_env() -> Result<Self, String> {
        let directory = match std::env::var_os(DATA_ENV) {
            Some(value) if !value.is_empty() => PathBuf::from(value),
            _ => beside_executable()?,
        };
        Self::load(&directory, threads()?)
    }

    pub fn load(directory: &Path, threads: usize) -> Result<Self, String> {
        // Before any engine exists: if this side's mirror of the C structs is
        // wrong, nothing read through it can be believed.
        ffi::verify_layout()?;
        let weights = read(&directory.join(WEIGHTS))?;
        let bearoff = read(&directory.join(BEAROFF))?;
        temporary_directory()?;
        // More threads than searched plays would have nothing to do.
        let threads = threads.clamp(1, ffi::ROOT_FILTER);
        let cores = (0..threads.max(TABLE_CORES))
            .map(|_| Core::open(&weights, &bearoff))
            .collect::<Result<_, _>>()?;
        Ok(Self { cores, threads })
    }

    /// The engine that holds, or will build, this position's bearoff table.
    fn table_core(&mut self, context: &MatchContext) -> &mut Core {
        &mut self.cores[usize::from(context.away1() > context.away2())]
    }

    /// The position before the roll: its value, and the cube decision where
    /// there is one.
    pub fn cube(
        &mut self,
        board: &Board,
        context: &MatchContext,
        tier: Tier,
    ) -> Result<EvaluatedCube, String> {
        let request = Request::new(board, context, tier, Question::Cube)?;
        let core = if request.table { self.table_core(context) } else { &mut self.cores[0] };
        core.apply(&request)?;
        // SAFETY: an all-zero CubeResult is valid; the engine is open and the
        // position outlives the call.
        let (code, result, may_double) = unsafe {
            let mut result: ffi::CubeResult = std::mem::zeroed();
            let mut may_double: c_int = 0;
            let code = ffi::grebe_eval_position(
                core.raw,
                &request.position,
                request.ply,
                &mut result,
                &mut may_double,
            );
            (code, result, may_double != 0)
        };
        if code != 0 {
            return Err(format!("Grebe refused the position ({code})"));
        }
        Ok(EvaluatedCube {
            probabilities: result.probabilities,
            no_double: result.no_double,
            double_take: result.double_take,
            double_pass: result.double_pass,
            verdict: if may_double { verdict(&result)? } else { Verdict::NotAvailable },
            efficiency: (!request.table).then_some(request.position.cube_efficiency),
        })
    }

    /// Every legal play, best first.
    ///
    /// Grebe searches the eight plays its network ranks highest and answers
    /// with those alone. A host also has to find the play that was made, so
    /// the rest are listed too, at the network's estimate. An estimate must not
    /// outrank a play that was searched, so a play whose estimate would is
    /// searched as well and takes its place by the result, which is what
    /// Grebe's API does with a `played` move from below the cut. The searched
    /// plays therefore lead, and the estimates follow in the network's order.
    pub fn plays(
        &mut self,
        board: &Board,
        context: &MatchContext,
        dice: (i32, i32),
        tier: Tier,
    ) -> Result<Vec<EvaluatedPlay>, String> {
        let request = Request::new(board, context, tier, Question::Checker)?;
        if request.table {
            return self.table_core(context).plays(&request, dice, 0..0);
        }
        let first: Vec<usize> = (0..ffi::ROOT_FILTER).collect();
        let mut plays = self.search(&request, dice, &first)?;
        loop {
            // Stable, as Grebe's own sort is: ties keep the network's order.
            // Unsearched plays are in that order already.
            plays.sort_by(|a, b| {
                b.searched.cmp(&a.searched).then_with(|| {
                    if a.searched { b.equity.total_cmp(&a.equity) } else { std::cmp::Ordering::Equal }
                })
            });
            let searched = plays.partition_point(|play| play.searched);
            let Some(lowest) = searched.checked_sub(1).map(|last| plays[last].equity) else {
                return Ok(plays);
            };
            let above: Vec<usize> = plays[searched..]
                .iter()
                .filter(|play| play.equity > lowest)
                .map(|play| play.prescan_rank)
                .collect();
            if above.is_empty() {
                return Ok(plays);
            }
            let deeper = self.search(&request, dice, &above)?;
            for play in &mut plays[searched..] {
                if above.contains(&play.prescan_rank) {
                    *play = deeper[play.prescan_rank].clone();
                }
            }
        }
    }

    /// `play`, from [`Self::plays`]'s list for the same question, searched as
    /// deeply as the plays that lead it.
    pub fn searched(
        &mut self,
        board: &Board,
        context: &MatchContext,
        dice: (i32, i32),
        tier: Tier,
        play: &EvaluatedPlay,
    ) -> Result<EvaluatedPlay, String> {
        if play.searched {
            return Ok(play.clone());
        }
        let request = Request::new(board, context, tier, Question::Checker)?;
        self.search(&request, dice, &[play.prescan_rank])?
            .into_iter()
            .nth(play.prescan_rank)
            .ok_or_else(|| format!("Grebe has no play ranked {}", play.prescan_rank))
    }

    /// The plays in the network's ranking, those at `ranks` searched, the work
    /// shared between the engines. Grebe defines a decision searched in parts
    /// to be the decision (`bgdb_eval_checker_part`, `js/rootSplit.mjs`): the
    /// number of threads changes the time and nothing else.
    fn search(
        &mut self,
        request: &Request,
        dice: (i32, i32),
        ranks: &[usize],
    ) -> Result<Vec<EvaluatedPlay>, String> {
        let next = AtomicUsize::new(0);
        let threads = self.threads.min(ranks.len());
        let parts = std::thread::scope(|scope| {
            let workers: Vec<_> = self.cores[..threads]
                .iter_mut()
                .map(|core| {
                    let next = &next;
                    scope.spawn(move || {
                        let mut parts = Vec::new();
                        while let Some(rank) = ranks.get(next.fetch_add(1, Ordering::Relaxed)) {
                            parts.push((*rank, core.plays(request, dice, *rank..*rank + 1)?));
                        }
                        Ok(parts)
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| {
                    worker.join().unwrap_or_else(|_| Err("a Grebe search thread panicked".to_string()))
                })
                .collect::<Result<Vec<_>, String>>()
        })?;

        // Every part lists every play; each searched play comes from its part.
        let mut parts = parts.into_iter().flatten();
        let (_, mut plays) = parts.next().ok_or("Grebe was asked to search nothing")?;
        for (rank, mut part) in parts {
            if rank < part.len() {
                plays[rank] = part.swap_remove(rank);
            }
        }
        Ok(plays)
    }
}

/// One thread per processor this process may use, or what the environment says.
fn threads() -> Result<usize, String> {
    match std::env::var(THREADS_ENV) {
        Ok(text) if !text.is_empty() => match text.parse() {
            Ok(count) if count >= 1 => Ok(count),
            _ => Err(format!("{THREADS_ENV} is {text:?}, not a number of threads")),
        },
        _ => std::thread::available_parallelism()
            .map(usize::from)
            .map_err(|e| format!("cannot count processors: {e}. Set {THREADS_ENV}.")),
    }
}

fn verdict(result: &ffi::CubeResult) -> Result<Verdict, String> {
    // SAFETY: bgdb_eval_cube terminates the string inside its buffer.
    let text = unsafe { CStr::from_ptr(result.verdict.as_ptr()) }.to_string_lossy();
    match text.as_ref() {
        "no-double" => Ok(Verdict::NoDouble),
        "double-take" | "double-pass" => Ok(Verdict::Double),
        "too-good" => Ok(Verdict::TooGood),
        other => Err(format!("Grebe answered an unknown cube verdict {other:?}")),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| {
        format!("cannot read {}: {e}. Set {DATA_ENV} to the directory that holds it.", path.display())
    })
}

fn beside_executable() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate this executable: {e}"))?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "this executable has no parent directory".to_string())
}

/// Grebe writes its network to a file in `TMPDIR` to load it, and falls back to
/// `/tmp`. Windows has neither, so `TMPDIR` is given the system's directory in
/// the C runtime's environment, which is where Grebe's `getenv` looks.
#[cfg(windows)]
fn temporary_directory() -> Result<(), String> {
    use std::ffi::CString;
    use std::os::raw::c_char;

    extern "C" {
        fn _putenv_s(name: *const c_char, value: *const c_char) -> c_int;
    }
    let directory = std::env::temp_dir();
    let value = directory
        .to_str()
        .and_then(|text| CString::new(text).ok())
        .ok_or_else(|| format!("the temporary directory {} is not readable as text", directory.display()))?;
    // SAFETY: both are NUL-terminated strings that outlive the call, and no
    // other thread exists yet.
    match unsafe { _putenv_s(c"TMPDIR".as_ptr(), value.as_ptr()) } {
        0 => Ok(()),
        code => Err(format!("cannot set TMPDIR for Grebe ({code})")),
    }
}

#[cfg(not(windows))]
fn temporary_directory() -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
