// SPDX-License-Identifier: MIT
//
// Grebe's C++ engine as one translation unit, with one question added to it.
//
// bgdb_eval_cube answers the player on roll who may double, and refuses
// everyone else (-3): the Crawford game, and a cube the opponent owns. The
// protocol's evaluatePosition is asked for those positions too, and Grebe's
// own search has the answer: a node's no-double value under the cube as it
// stands. grebe_eval_position returns it.
//
// This file includes upstream's bgdb_engine.cpp rather than copying from it, so
// it calls the same functions with the same arguments and upstream's file stays
// as published. build.rs compiles this file INSTEAD of bgdb_engine.cpp. Where a
// double is available the result is bgdb_eval_cube's own, bit for bit; the
// tests hold it to that.

#include "bgdb_engine.cpp"

extern "C" {

// The position before the roll, valued for the player on roll with the cube and
// the score as they stand. As bgdb_eval_cube, by the cube method the options
// set, and it also answers where no double is available: then `*may_double` is
// 0 and double_take equals no_double, the engine's own convention for a cube
// that cannot be turned (cube_leaf_ctx, can_double). `verdict` is filled in the
// first case only.
// 0 on success, -1 on bad input or a depth the cube method does not take.
int grebe_eval_position (bgdb_engine* e, const bgdb_pos* p, int ply, bgdb_cube_result* out, int* may_double) {
  *may_double = 1;
  int rc = bgdb_eval_cube(e, p, ply, 0, out);
  if (rc != -3) return rc;

  *may_double = 0;
  if (ply > BGDB_FULL_MAX_PLY) return -1;
  Board b;
  if (!board_from_pos(p, &b)) return -1;
  const uint64_t calls0 = e->ev.leaf_calls;
  Context c = context_for(p);
  bgdb::SearchParams sp = search_params(e, c, 0);
  float lo = 0, hi = 0;
  if (c.match) match_emg_anchors(&c.score, c.cube.value, &lo, &hi);
  out->verdict[0] = '\0';

  int ta = 0, to = 0;
  const bgdb::BearoffTs* ts = ts_ready(e, p, c, b, &ta, &to);
  bgdb::BtsCube tc;
  if (ts && (!c.match || ts->match_cube(ta, to, ts_state(c), c.cube.value, &tc))) {
    // The two-sided bearoff table: exact values.
    if (!c.match) tc = ts->money_cube(ta, to, ts_state(c));
    out->probs[0] = (float)ts->money_win(ta, to);
    out->probs[1] = out->probs[2] = out->probs[3] = out->probs[4] = 0.0f;
    out->no_double = c.match ? mwc_to_equity((float)tc.no_double, lo, hi) : (float)tc.no_double;
    out->double_pass = c.match ? mwc_to_equity((float)tc.double_pass, lo, hi) : 1.0f;
  } else if (c.dead_cube) {
    // The Crawford game: the engine's root method, as for a checker play there.
    EvalResult r = bgdb::search(sp, board_state(b), BG_BLACK, ply);
    out->probs[0] = r.win;
    out->probs[1] = r.gammon_win;
    out->probs[2] = r.bg_win;
    out->probs[3] = r.gammon_loss;
    out->probs[4] = r.bg_loss;
    out->no_double = cubeful_value(c, r);
    out->double_pass = 1.0f;   // the anchors' definition: winning the cube as it stands
  } else {
    eval_cube_searched(sp, c, board_state(b), ply, true, e->cube_method == BGDB_CUBE_LEAF, out);
  }
  out->double_take = out->no_double;
  out->leaf_calls = e->ev.leaf_calls - calls0;
  return 0;
}

}  // extern "C"
