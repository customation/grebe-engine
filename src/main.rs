// SPDX-License-Identifier: MIT
//! grebe-engine — Grebe spoken as a Backgammon Engine Protocol engine.
//!
//! Grebe (<https://github.com/chalkstreamdev/grebe>, MIT) is BackgammonDB's
//! engine: PureTD's five-output network inside its own search, with its own
//! cube recursion and bearoff tables. Its C++ is compiled into this binary from
//! the submodule in `grebe/`; [`engine`] asks it questions by its author's rule
//! and [`answers`] puts what it says into the protocol's payloads.

mod answers;
mod engine;
mod ffi;

use std::io;

use bep_protocol::contract::{error_codes, kinds, methods, Conventions, Describe, EngineIdentity,
    EvaluateParams, Level};
use bep_protocol::gnubg_ids::{decode_match_id, decode_position_id};
use bep_protocol::jsonrpc::{self, codes, FrameSink};
use serde_json::Value;

use answers::{Dice, Question};
use engine::{Engine, Tier};

const PROTOCOL_VERSION: &str = "0.1";
const FAMILY: &str = "grebe";
const DISPLAY_NAME: &str = "Grebe";

/// One of Grebe's two tiers as a protocol level.
///
/// Plies are counted the XG way, like every engine on the platform but gnubg:
/// 1-ply is the bare network. Grebe itself counts from 0, so its Quick checker
/// play, "1-ply", is 2-ply here, and Smart, "reduced 2-ply", is 3-ply. A tier
/// is named for its checker play in contact. Both decide the cube at 3-ply, and
/// Quick plays races at 3-ply: that is the author's rule, not a rounding here.
struct TierLevel {
    id: &'static str,
    tier: Tier,
    plies: u32,
    display_name: &'static str,
}

const LEVELS: [TierLevel; 2] = [
    TierLevel { id: "2ply", tier: Tier::Quick, plies: 2, display_name: "Grebe Quick" },
    TierLevel { id: "3ply", tier: Tier::Smart, plies: 3, display_name: "Grebe Smart" },
];

fn describe() -> Describe {
    Describe {
        protocol_version: PROTOCOL_VERSION.to_string(),
        engine: EngineIdentity {
            family: FAMILY.to_string(),
            display_name: DISPLAY_NAME.to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            build: concat!("grebe-engine ", env!("CARGO_PKG_VERSION")).to_string(),
        },
        // One decision at a time, spread over the processors.
        max_parallel: 1,
        conventions: Conventions {
            ply_counting: "xg".to_string(),
            equity: "contract".to_string(),
        },
        levels: LEVELS
            .iter()
            .map(|level| Level {
                id: level.id.to_string(),
                kind: kinds::PLY.to_string(),
                display_name: Some(level.display_name.to_string()),
                ply_depth: Some(level.plies),
                rollout: None,
                methods: Some(vec![
                    methods::EVALUATE_POSITION.to_string(),
                    methods::EVALUATE_CUBE.to_string(),
                    methods::EVALUATE_MOVES.to_string(),
                    methods::ANALYZE_MOVE.to_string(),
                ]),
                configurable: false,
                supports_progress: false,
                supports_cancel: false,
            })
            .collect(),
    }
}

/// A result as JSON, or the reason there is none.
fn json<T: serde::Serialize>(result: Result<T, String>) -> Result<Value, String> {
    result.and_then(|payload| serde_json::to_value(payload).map_err(|e| e.to_string()))
}

fn dice(params: &EvaluateParams) -> Result<Dice, &'static str> {
    match (params.die1, params.die2) {
        (Some(a), Some(b)) if (1..=6).contains(&a) && (1..=6).contains(&b) => {
            Ok(Dice { die1: a.min(b), die2: a.max(b) })
        }
        _ => Err("die1 and die2 are required, each 1 to 6"),
    }
}

fn handle(engine: &mut Engine, method: &str, params: &EvaluateParams, id: &Value) -> Value {
    let board = match decode_position_id(&params.position_id) {
        Ok(board) => board,
        Err(e) => return jsonrpc::error(Some(id), error_codes::INVALID_ID, &e.to_string()),
    };
    let context = match decode_match_id(&params.match_id) {
        Ok(context) => context,
        Err(e) => return jsonrpc::error(Some(id), error_codes::INVALID_ID, &e.to_string()),
    };
    let Some(level) = LEVELS.iter().find(|level| level.id == params.level) else {
        return jsonrpc::error(
            Some(id),
            error_codes::UNKNOWN_LEVEL,
            &format!("unknown level {:?}", params.level),
        );
    };
    let question = Question {
        board,
        context,
        position_id: &params.position_id,
        match_id: &params.match_id,
        tier: level.tier,
        plies: level.plies as i32,
    };

    let result = match method {
        methods::EVALUATE_POSITION => json(answers::position(engine, &question)),
        methods::EVALUATE_CUBE => json(answers::cube(engine, &question)),
        methods::EVALUATE_MOVES | methods::ANALYZE_MOVE => {
            let dice = match dice(params) {
                Ok(dice) => dice,
                Err(message) => return jsonrpc::error(Some(id), codes::INVALID_PARAMS, message),
            };
            if method == methods::EVALUATE_MOVES {
                json(answers::moves(engine, &question, dice))
            } else {
                let Some(played) = params.played_move.as_deref() else {
                    return jsonrpc::error(Some(id), codes::INVALID_PARAMS, "analyzeMove requires a move");
                };
                json(answers::analysis(engine, &question, dice, played))
            }
        }
        _ => unreachable!("dispatch matches evaluation methods only"),
    };

    match result {
        Ok(value) => jsonrpc::success(id, value),
        Err(message) => jsonrpc::error(Some(id), error_codes::EVALUATION_FAILED, &message),
    }
}

fn main() {
    let mut engine = match Engine::from_env() {
        Ok(engine) => engine,
        Err(message) => {
            // Before any protocol traffic: a host that cannot get weights needs
            // the reason on stderr, not a describe that promises evaluations the
            // engine cannot perform.
            eprintln!("grebe-engine: {message}");
            std::process::exit(1);
        }
    };

    let sink = FrameSink::new(io::stdout());
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let send = |message: &Value| {
        if let Err(e) = sink.send(message) {
            eprintln!("cannot write to stdout ({e}); exiting");
            std::process::exit(1);
        }
    };

    loop {
        let message = match jsonrpc::read_message(&mut reader) {
            Ok(Some(Ok(message))) => message,
            Ok(Some(Err(parse_error))) => {
                send(&jsonrpc::error(None, codes::PARSE_ERROR, &parse_error.to_string()));
                continue;
            }
            Ok(None) => break,
            Err(io_error) => {
                eprintln!("stdin read failed: {io_error}");
                break;
            }
        };

        match message.method.as_str() {
            methods::DESCRIBE => {
                if let Some(id) = &message.id {
                    match serde_json::to_value(describe()) {
                        Ok(result) => send(&jsonrpc::success(id, result)),
                        Err(e) => send(&jsonrpc::error(
                            Some(id),
                            codes::INTERNAL_ERROR,
                            &e.to_string(),
                        )),
                    }
                }
            }
            methods::SHUTDOWN => {
                if let Some(id) = &message.id {
                    send(&jsonrpc::success(id, Value::Null));
                }
                std::process::exit(0);
            }
            // No level declares supportsCancel: a decision takes a second or so
            // and requests are read one at a time, so a cancel is read after
            // the answer it was for.
            methods::CANCEL => {}
            methods::EVALUATE_POSITION
            | methods::EVALUATE_CUBE
            | methods::EVALUATE_MOVES
            | methods::ANALYZE_MOVE => {
                let Some(id) = message.id else {
                    eprintln!("{} sent as a notification — ignored", message.method);
                    continue;
                };
                match serde_json::from_value::<EvaluateParams>(message.params.unwrap_or(Value::Null))
                {
                    Ok(params) => {
                        let reply = handle(&mut engine, &message.method, &params, &id);
                        send(&reply);
                    }
                    Err(e) => send(&jsonrpc::error(Some(&id), codes::INVALID_PARAMS, &e.to_string())),
                }
            }
            other => {
                if let Some(id) = &message.id {
                    send(&jsonrpc::error(
                        Some(id),
                        codes::METHOD_NOT_FOUND,
                        &format!("unknown method {other:?}"),
                    ));
                }
            }
        }
    }
}
