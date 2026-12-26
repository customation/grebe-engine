//! Grebe's answers, held to Grebe's own record of them.
//!
//! `grebe/test/golden-answers.json` is upstream's: 50 checker and 50 cube
//! decisions at both tiers, through its JavaScript API and its WASM build.

use super::*;
use serde_json::Value;

const GOLDEN: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/grebe/test/golden-answers.json"));

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("grebe/data")
}

fn engine() -> Engine {
    Engine::load(&data(), 4).expect("Grebe loads")
}

struct Decision {
    board: Board,
    context: MatchContext,
    dice: Option<(i32, i32)>,
}

/// An XGID, as far as the golden file uses one.
fn decision(xgid: &str) -> Decision {
    let fields: Vec<&str> = xgid.trim_start_matches("XGID=").split(':').collect();
    let number = |i: usize| fields[i].parse::<i32>().expect("a number");
    let bottom_on_roll = number(3) == 1;
    let mut slots = [0i32; 26];
    for (slot, letter) in fields[0].bytes().enumerate() {
        slots[slot] = match letter {
            b'-' => 0,
            b'A'..=b'P' => i32::from(letter - b'A') + 1,
            b'a'..=b'p' => -(i32::from(letter - b'a') + 1),
            other => panic!("{other} in {xgid}"),
        };
    }
    let mut board: Board = [0; 26];
    for slot in 0..26 {
        let (to, sign) = if bottom_on_roll { (slot, 1) } else { (25 - slot, -1) };
        board[to] = sign * slots[slot];
    }
    board[OPPONENT_BAR] = board[OPPONENT_BAR].abs();
    let (bottom, top) = (number(5) as u32, number(6) as u32);
    let match_length = number(8) as u32;
    let flagged = number(7) & 1 == 1;
    let dice = fields[4].as_bytes();
    Decision {
        board,
        context: MatchContext {
            cube_value: 1 << number(1),
            cube_owner: match number(2) * number(3) {
                0 => CubeOwner::Centered,
                1 => CubeOwner::Mover,
                _ => CubeOwner::Opponent,
            },
            mover: 0,
            crawford: match_length > 0 && flagged,
            jacoby: match_length == 0 && flagged,
            match_length,
            mover_score: if bottom_on_roll { bottom } else { top },
            opponent_score: if bottom_on_roll { top } else { bottom },
            die1: 0,
            die2: 0,
            doubled: false,
            game_state: 1,
            resigned: 0,
            turn: 0,
        },
        dice: (fields[4] != "00").then(|| (i32::from(dice[0] - b'0'), i32::from(dice[1] - b'0'))),
    }
}

fn tier(case: &Value) -> Tier {
    match case["tier"].as_str() {
        Some("quick") => Tier::Quick,
        Some("smart") => Tier::Smart,
        other => panic!("tier {other:?}"),
    }
}

fn probabilities(answer: &Value) -> [f32; 5] {
    ["win", "winGammon", "winBackgammon", "loseGammon", "loseBackgammon"]
        .map(|name| answer[name].as_f64().expect("a probability") as f32)
}

fn golden() -> Vec<Value> {
    serde_json::from_str(GOLDEN).expect("the golden file")
}

/// Where the checkers stand after a play, however it is spelled.
fn after(board: &Board, hops: &[[i64; 2]]) -> Board {
    let mut hops = hops.to_vec();
    hops.sort_by(|a, b| b.cmp(a));
    let text: Vec<String> = hops
        .iter()
        .map(|[from, to]| {
            let from = if *from == 25 { "bar".to_string() } else { from.to_string() };
            let to = if *to == 0 { "off".to_string() } else { to.to_string() };
            format!("{from}/{to}")
        })
        .collect();
    bep_protocol::notation::apply(board, &text.join(" ")).expect("a playable move")
}

/// The network's last step is the C library's `exp`, whose final bit differs
/// between platforms and from WASM's. Nothing larger may differ.
const ROUNDING: f32 = 2e-6;

fn close(ours: f32, theirs: f32, what: &str) {
    assert!((ours - theirs).abs() <= ROUNDING, "{what}: {ours}, and Grebe's record is {theirs}");
}

/// Every play Grebe recorded, with its figures and in its order. Ours may have
/// more searched plays between them: the ones whose estimate would otherwise
/// have outranked a searched play.
#[test]
fn checker_plays_are_grebes_recorded_answers() {
    let mut engine = engine();
    let mut seen = 0;
    for case in golden().iter().filter(|case| case["answer"]["kind"] == "checker") {
        let xgid = case["xgid"].as_str().expect("an xgid");
        let Decision { board, context, dice } = decision(xgid);
        let plays = engine.plays(&board, &context, dice.expect("dice"), tier(case)).expect("an answer");
        let reached: Vec<Board> = plays
            .iter()
            .map(|play| after(&board, &play.hops.iter().map(|h| h.map(i64::from)).collect::<Vec<_>>()))
            .collect();
        let mut from = 0;
        for (rank, theirs) in case["answer"]["candidates"].as_array().expect("candidates").iter().enumerate() {
            let what = format!("{xgid} {} rank {rank}", case["tier"]);
            let hops: Vec<[i64; 2]> = serde_json::from_value(theirs["move"].clone()).expect("a move");
            let wanted = after(&board, &hops);
            let at = from
                + reached[from..].iter().position(|board| *board == wanted).unwrap_or_else(|| {
                    panic!("{what}: not in Grebe's order")
                });
            let ours = &plays[at];
            assert!(ours.searched, "{what}");
            // Grebe's best play is the best play.
            assert!(rank > 0 || at == 0, "{what}: at {at}");
            close(ours.equity, theirs["cubefulEquity"].as_f64().expect("an equity") as f32, &what);
            for (a, b) in ours.probabilities.iter().zip(probabilities(&theirs["probabilities"])) {
                close(*a, b, &what);
            }
            from = at + 1;
        }
        seen += 1;
    }
    assert_eq!(seen, 100);
}

#[test]
fn cube_decisions_are_grebes_recorded_answers() {
    let mut engine = engine();
    let mut seen = 0;
    for case in golden().iter().filter(|case| case["answer"]["kind"] == "cube") {
        let xgid = case["xgid"].as_str().expect("an xgid");
        let Decision { board, context, .. } = decision(xgid);
        let ours = engine.cube(&board, &context, tier(case)).expect("an answer");
        let theirs = &case["answer"];
        let equity = |name: &str| theirs["equities"][name].as_f64().expect("an equity") as f32;
        close(ours.no_double, equity("noDouble"), xgid);
        close(ours.double_take, equity("doubleTake"), xgid);
        close(ours.double_pass, equity("doublePass"), xgid);
        for (a, b) in ours.probabilities.iter().zip(probabilities(&theirs["probabilities"])) {
            close(*a, b, xgid);
        }
        let expected = match theirs["verdict"].as_str().expect("a verdict") {
            "no-double" => Verdict::NoDouble,
            "too-good" => Verdict::TooGood,
            _ => Verdict::Double,
        };
        assert_eq!(ours.verdict, expected, "{xgid}");
        seen += 1;
    }
    assert_eq!(seen, 100);
}

const OPENING: &str = "XGID=-b----E-C---eE---c-e----B-:0:0:1:00:0:0:0:0:10";
const TABLE_ENDING: &str = "XGID=-AAB-----------------abaa-:0:0:1:00:0:0:0:0:10";

/// The play a position turns into, seen by the player who is now on roll,
/// is worth the opposite of what it is worth to the player who made it. The
/// engine computes the two along different paths, and that is the check on the
/// path upstream has no function for: the cube the player on roll does not own.
#[test]
fn a_position_the_opponents_cube_is_on_is_worth_what_the_play_before_it_was() {
    let mut engine = engine();
    // A bearoff inside the table is exact on both paths.
    let mut before = decision(TABLE_ENDING);
    before.context.cube_value = 2;
    before.context.cube_owner = CubeOwner::Mover;
    for play in engine.plays(&before.board, &before.context, (2, 1), Tier::Smart).expect("plays") {
        let hops: Vec<[i64; 2]> = play.hops.iter().map(|h| h.map(i64::from)).collect();
        let reached = bep_protocol::notation::other_side(&after(&before.board, &hops));
        let context = MatchContext { cube_owner: CubeOwner::Opponent, ..before.context.clone() };
        let value = engine.cube(&reached, &context, Tier::Smart).expect("a value");
        assert_eq!(value.verdict, Verdict::NotAvailable);
        assert!((value.value() + play.equity).abs() < 1e-4, "{} and {}", value.value(), play.equity);
    }
}

#[test]
fn a_cube_that_cannot_be_turned_still_has_a_value() {
    let mut engine = engine();
    let Decision { board, context, .. } = decision(OPENING);
    let centred = engine.cube(&board, &context, Tier::Smart).expect("a value");
    let theirs = MatchContext { cube_value: 2, cube_owner: CubeOwner::Opponent, ..context.clone() };
    let theirs = engine.cube(&board, &theirs, Tier::Smart).expect("a value");
    let mine = MatchContext { cube_value: 2, cube_owner: CubeOwner::Mover, ..context.clone() };
    let mine = engine.cube(&board, &mine, Tier::Smart).expect("a value");
    assert_eq!(theirs.verdict, Verdict::NotAvailable);
    assert_eq!(theirs.double_take, theirs.no_double);
    // Owning the cube is worth having.
    assert!(theirs.value() < centred.value() && centred.value() < mine.value());

    let crawford = MatchContext {
        match_length: 5,
        mover_score: 4,
        opponent_score: 2,
        crawford: true,
        ..context
    };
    let crawford = engine.cube(&board, &crawford, Tier::Smart).expect("a value");
    assert_eq!(crawford.verdict, Verdict::NotAvailable);
    assert!(crawford.value().abs() < 0.5);
}

/// Double/take is the position with the opponent owning a cube of two, twice
/// over. Upstream computes it beside the no-double value; `evaluatePosition`
/// reaches it through the function this engine adds. Grebe chooses its moves by
/// the cube as it stands, so the two searches can part at a near-tie: from a
/// centred cube that has cost 2.5e-6 at most here, and from an owned one 1e-3,
/// which is why only the centred ones are held to it.
#[test]
fn double_take_is_the_opponents_cube_twice_over() {
    let mut engine = engine();
    let mut seen = 0;
    for case in golden().iter().filter(|c| c["answer"]["kind"] == "cube" && c["tier"] == "smart") {
        let xgid = case["xgid"].as_str().expect("an xgid");
        let Decision { board, context, .. } = decision(xgid);
        if !context.is_money() || context.cube_owner != CubeOwner::Centered {
            continue;
        }
        let double_take = engine.cube(&board, &context, Tier::Smart).expect("a decision").double_take;
        let doubled = MatchContext {
            cube_value: 2,
            cube_owner: CubeOwner::Opponent,
            jacoby: false,
            ..context
        };
        let taken = engine.cube(&board, &doubled, Tier::Smart).expect("a value").value();
        assert!((2.0 * taken - double_take).abs() <= 1e-5, "{xgid}: 2 x {taken}, {double_take}");
        seen += 1;
    }
    assert!(seen > 0);
}

#[test]
fn the_phase_is_the_same_from_either_side() {
    let phase_of = |xgid: &str| phase(&decision(xgid).board);
    assert_eq!(phase_of(OPENING), Phase::Contact);
    assert_eq!(phase_of("XGID=------CCCCC----ccccc------:0:0:1:65:0:0:0:0:10"), Phase::Race);
    assert_eq!(phase_of("XGID=------CCCCC----ccccc------:0:0:-1:65:0:0:0:0:10"), Phase::Race);
    assert_eq!(phase_of(TABLE_ENDING), Phase::BearOff);
    // One side home is enough, whichever side it is.
    assert_eq!(phase_of("XGID=--EEE-----------ccccc-----:0:0:1:00:0:0:0:0:10"), Phase::BearOff);
    assert_eq!(phase_of("XGID=--EEE-----------ccccc-----:0:0:-1:00:0:0:0:0:10"), Phase::BearOff);
    // A checker on the bar has everything still in front of it.
    assert_eq!(phase_of("XGID=aEE-------------------ee--:0:0:1:00:0:0:0:0:10"), Phase::Contact);
}

#[test]
fn a_cube_beyond_the_tables_values_is_searched_instead() {
    let mut engine = engine();
    let Decision { board, context, .. } = decision(TABLE_ENDING);
    let context = MatchContext {
        match_length: 3,
        mover_score: 1,
        opponent_score: 1,
        cube_value: 8,
        cube_owner: CubeOwner::Mover,
        ..context
    };
    assert!(!table_holds_cube(&context));
    assert!(engine.cube(&board, &context, Tier::Smart).is_ok());
    assert!(!engine.plays(&board, &context, (2, 1), Tier::Smart).expect("plays").is_empty());
}

#[test]
fn what_grebe_cannot_price_is_refused() {
    let mut engine = engine();
    let Decision { board, context, .. } = decision(OPENING);
    let long = MatchContext { match_length: 26, ..context.clone() };
    assert!(engine.cube(&board, &long, Tier::Quick).unwrap_err().contains("26-away"));
    let over = MatchContext { match_length: 5, mover_score: 5, ..context.clone() };
    assert!(engine.cube(&board, &over, Tier::Quick).unwrap_err().contains("already won"));
    let huge = MatchContext { cube_value: 128, ..context.clone() };
    assert!(engine.cube(&board, &huge, Tier::Quick).unwrap_err().contains("128"));
    let crawford = MatchContext {
        match_length: 5,
        mover_score: 4,
        crawford: true,
        cube_value: 2,
        ..context
    };
    assert!(engine.cube(&board, &crawford, Tier::Quick).unwrap_err().contains("Crawford"));
}

#[test]
fn the_number_of_threads_changes_no_figure() {
    let mut one = Engine::load(&data(), 1).expect("Grebe loads");
    let mut many = Engine::load(&data(), 8).expect("Grebe loads");
    for case in golden().iter().filter(|c| c["answer"]["kind"] == "checker" && c["tier"] == "quick") {
        let Decision { board, context, dice } = decision(case["xgid"].as_str().expect("an xgid"));
        let figures = |engine: &mut Engine| -> Vec<_> {
            engine
                .plays(&board, &context, dice.expect("dice"), Tier::Quick)
                .expect("plays")
                .into_iter()
                .map(|p| (p.hops, p.equity.to_bits(), p.probabilities.map(f32::to_bits), p.searched))
                .collect()
        };
        assert_eq!(figures(&mut one), figures(&mut many), "{}", case["xgid"]);
    }
}

#[test]
fn no_estimate_outranks_a_searched_play_and_any_play_can_be_searched() {
    let mut engine = engine();
    for case in golden().iter().filter(|c| c["answer"]["kind"] == "checker" && c["tier"] == "quick") {
        let xgid = case["xgid"].as_str().expect("an xgid");
        let Decision { board, context, dice } = decision(xgid);
        let dice = dice.expect("dice");
        let plays = engine.plays(&board, &context, dice, Tier::Quick).expect("plays");
        assert!(plays.is_sorted_by(|a, b| a.equity >= b.equity), "{xgid}");
        let first_unsearched = plays.iter().position(|play| !play.searched).unwrap_or(plays.len());
        assert!(plays[first_unsearched..].iter().all(|play| !play.searched), "{xgid}");
        if let Some(last) = plays.last() {
            let deeper = engine.searched(&board, &context, dice, Tier::Quick, last).expect("a play");
            assert!(deeper.searched);
            assert_eq!(deeper.hops, last.hops, "{xgid}");
        }
    }
}

#[test]
fn a_roll_with_no_legal_play_has_no_plays() {
    let mut engine = engine();
    // On the bar against a closed board.
    let Decision { board, context, .. } = decision("XGID=-BBBBBB------------bbbbbbA:0:0:1:00:0:0:0:0:10");
    assert!(engine.plays(&board, &context, (6, 6), Tier::Smart).expect("an answer").is_empty());
}

/// How long one decision takes; run alone, with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn timings() {
    let mut engine = Engine::load(&data(), threads().expect("a thread count")).expect("Grebe loads");
    for wanted in [Tier::Quick, Tier::Smart] {
        for kind in ["checker", "cube"] {
            let mut times = Vec::new();
            for case in golden().iter().filter(|c| c["answer"]["kind"] == kind && tier(c) == wanted) {
                let Decision { board, context, dice } = decision(case["xgid"].as_str().expect("an xgid"));
                let start = std::time::Instant::now();
                let plays = match dice {
                    Some(dice) => engine.plays(&board, &context, dice, wanted).expect("plays").len(),
                    None => engine.cube(&board, &context, wanted).map(|_| 0).expect("a cube"),
                };
                times.push((start.elapsed().as_secs_f64() * 1e3, plays));
            }
            times.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mean = times.iter().map(|t| t.0).sum::<f64>() / times.len() as f64;
            println!("{wanted:?} {kind}: median {:.1} ms, mean {mean:.1} ms, longest {:.1} ms",
                times[times.len() / 2].0, times[times.len() - 1].0);
        }
    }
}
