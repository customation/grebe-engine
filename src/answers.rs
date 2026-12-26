// SPDX-License-Identifier: MIT
//! Grebe's figures in the protocol's payloads.

use std::time::{SystemTime, UNIX_EPOCH};

use bep_protocol::contract::{
    cube_action, sanitize, CubeEvaluation, MoveAnalysis, MoveHint, MovesEvaluation,
    PositionEvaluation, CUBEFUL_MAX, CUBEFUL_MIN, EQUITY_MAX, EQUITY_MIN,
};
use bep_protocol::gnubg_ids::{position_id_storage_base64, Board, MatchContext};
use bep_protocol::notation::{self, BAR, OFF};

use crate::engine::{Engine, EvaluatedPlay, Tier, Verdict};

const BAR_POINT: i8 = 25;
const OFF_POINT: i8 = 0;

/// One evaluation request, decoded, with the ids it came in.
pub struct Question<'a> {
    pub board: Board,
    pub context: MatchContext,
    pub position_id: &'a str,
    pub match_id: &'a str,
    pub tier: Tier,
    /// The level's depth, which every row is stamped with.
    pub plies: i32,
}

/// `die1 <= die2`, both 1 to 6.
#[derive(Clone, Copy)]
pub struct Dice {
    pub die1: i32,
    pub die2: i32,
}

pub fn position(engine: &mut Engine, question: &Question) -> Result<PositionEvaluation, String> {
    let cube = engine.cube(&question.board, &question.context, question.tier)?;
    let [win, win_gammon, win_backgammon, lose_gammon, lose_backgammon] =
        cube.probabilities.map(f64::from);
    // `cubelessEquity` in Grebe's API: the money value of the five chances, at
    // any score.
    let cubeless =
        2.0 * win - 1.0 + (win_gammon - lose_gammon) + (win_backgammon - lose_backgammon);
    Ok(PositionEvaluation {
        equity: sanitize(cubeless, EQUITY_MIN, EQUITY_MAX),
        cubeful_equity: sanitize(cube.value().into(), CUBEFUL_MIN, CUBEFUL_MAX),
        win_prob: win,
        win_gammon,
        win_backgammon,
        lose_gammon,
        lose_backgammon,
    })
}

pub fn cube(engine: &mut Engine, question: &Question) -> Result<CubeEvaluation, String> {
    let cube = engine.cube(&question.board, &question.context, question.tier)?;
    let bounded = |equity: f32| sanitize(equity.into(), CUBEFUL_MIN, CUBEFUL_MAX);
    let (no_double, take, drop) =
        (bounded(cube.no_double), bounded(cube.double_take), bounded(cube.double_pass));
    let [win, win_gammon, win_backgammon, ..] = cube.probabilities.map(f64::from);
    Ok(CubeEvaluation {
        recommended_action: match cube.verdict {
            Verdict::Double => cube_action::DOUBLE,
            Verdict::NoDouble | Verdict::TooGood | Verdict::NotAvailable => cube_action::NO_DOUBLE,
        },
        no_double_equity: no_double,
        take_equity: take,
        drop_equity: drop,
        double_take_gain: take - no_double,
        double_drop_gain: drop - no_double,
        too_good_to_double: cube.verdict == Verdict::TooGood,
        cube_efficiency: cube.efficiency.map(f64::from),
        // "Our" is the no-double line and "Opp" the double/take line, both as
        // the doubler's chances. Grebe searches one tree for the two, so they
        // are the same chances.
        our_win_prob: Some(win),
        our_gammon_prob: Some(win_gammon),
        our_backgammon_prob: Some(win_backgammon),
        opp_win_prob: Some(win),
        opp_gammon_prob: Some(win_gammon),
        opp_backgammon_prob: Some(win_backgammon),
    })
}

pub fn moves(engine: &mut Engine, question: &Question, dice: Dice) -> Result<MovesEvaluation, String> {
    let plays =
        engine.plays(&question.board, &question.context, (dice.die1, dice.die2), question.tier)?;
    let best = plays.first().map_or(0.0, |play| play.equity);
    let storage_id = storage_id(question)?;
    let evaluated_utc = now_utc()?;
    let alternatives = plays
        .iter()
        .enumerate()
        .map(|(index, play)| {
            hint(question, dice, &storage_id, &evaluated_utc, play, index as i32 + 1, best)
        })
        .collect();
    Ok(MovesEvaluation { die1: dice.die1, die2: dice.die2, alternatives })
}

/// The played move beside the best one. The played move is found by the
/// position it leads to, not by its text: one play is written many ways, and a
/// text that merely fails to match must not be taken for some other move.
///
/// Where Grebe's filter left the played move out it is searched now, as Grebe's
/// own API does for its `played` argument, so the two are compared at one depth.
/// Should the search then put it first, it is the best move.
pub fn analysis(
    engine: &mut Engine,
    question: &Question,
    dice: Dice,
    played: &str,
) -> Result<MoveAnalysis, String> {
    let Question { board, context, position_id, tier, .. } = question;
    let pips = (dice.die1, dice.die2);
    let plays = engine.plays(board, context, pips, *tier)?;
    let best = plays.first().ok_or("no legal play to analyse")?;
    let reached = notation::apply(board, played).map_err(|e| format!("played move {played:?}: {e}"))?;
    let mut found = None;
    for (index, play) in plays.iter().enumerate() {
        let leads_to = notation::apply(board, &spell(play))
            .map_err(|e| format!("Grebe's play {:?}: {e}", spell(play)))?;
        if leads_to == reached {
            found = Some((index, play));
            break;
        }
    }
    let (index, listed) = found.ok_or_else(|| {
        format!("{played:?} is not a legal play of {}-{} in {position_id}", dice.die1, dice.die2)
    })?;
    let searched = engine.searched(board, context, pips, *tier, listed)?;
    let (best, rank) = if searched.equity > best.equity {
        (&searched, 1)
    } else if listed.searched {
        (best, index + 1)
    } else {
        // Its place among the plays that were searched, now that it is one.
        (best, 1 + plays.iter().filter(|p| p.searched && p.equity >= searched.equity).count())
    };

    let storage_id = storage_id(question)?;
    let evaluated_utc = now_utc()?;
    Ok(MoveAnalysis {
        played: hint(question, dice, &storage_id, &evaluated_utc, &searched, rank as i32, best.equity),
        best: hint(question, dice, &storage_id, &evaluated_utc, best, 1, best.equity),
    })
}

fn hint(
    question: &Question,
    dice: Dice,
    storage_id: &str,
    evaluated_utc: &str,
    play: &EvaluatedPlay,
    rank: i32,
    best: f32,
) -> MoveHint {
    let [win_prob, win_gammon, win_backgammon, lose_gammon, lose_backgammon] =
        play.probabilities.map(f64::from);
    MoveHint {
        gnubg_position_id: storage_id.to_string(),
        gnubg_match_id: question.match_id.to_string(),
        die1: dice.die1,
        die2: dice.die2,
        // Catalogue ids are the platform's; the host fills this in.
        evaluation_engine_id: 0,
        plies: question.plies,
        rank,
        move_notation: spell(play),
        equity: play.equity.into(),
        error_vs_best: f64::from(best) - f64::from(play.equity),
        win_prob,
        win_gammon,
        win_backgammon,
        lose_gammon,
        lose_backgammon,
        evaluated_utc: evaluated_utc.to_string(),
    }
}

/// One `from/to` per die, the furthest checker first: `8/5 6/5`, `bar/20 24/20`.
/// In that order a checker that moves twice has arrived before it leaves.
pub fn spell(play: &EvaluatedPlay) -> String {
    let point = |at: i8| match at {
        BAR_POINT => BAR.to_string(),
        OFF_POINT => OFF.to_string(),
        point => point.to_string(),
    };
    let mut hops = play.hops.clone();
    hops.sort_by(|a, b| b.cmp(a));
    hops.iter().map(|[from, to]| format!("{}/{}", point(*from), point(*to))).collect::<Vec<_>>().join(" ")
}

fn storage_id(question: &Question) -> Result<String, String> {
    position_id_storage_base64(question.position_id).map_err(|e| e.to_string())
}

/// The current time as the contract writes it, to the second.
fn now_utc() -> Result<String, String> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("the system clock is before 1970: {e}"))?
        .as_secs();
    let (year, month, day) = civil_from_days((seconds / 86_400) as i64);
    let rest = seconds % 86_400;
    Ok(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    ))
}

/// Howard Hinnant's days-to-civil algorithm, days counted from 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, doy - (153 * mp + 2) / 5 + 1)
}

#[cfg(test)]
mod tests {
    use super::civil_from_days;

    #[test]
    fn days_become_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(civil_from_days(20_813), (2026, 12, 26));
    }
}
