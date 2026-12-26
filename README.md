# grebe-engine

[Grebe](https://github.com/chalkstreamdev/grebe), the engine behind
[BackgammonDB](https://backgammondb.com), spoken as a
[Backgammon Engine Protocol](https://github.com/customation/backgammon-engine-protocol) engine:
JSON-RPC 2.0 over stdin/stdout.

The search, the network, the cube and the match equity table are Grebe's own,
compiled from its published source. What this repository adds is the protocol,
the split of one decision over several cores, and a value for positions where no
double is available.

## Provenance and licence

`grebe/` is a submodule of upstream at a pinned commit, compiled as published.
Grebe is MIT, and so is what it is built from: HedgeHog, PureTD's network and
its trained weights, and Google Highway. The release packs carry each licence
under `licenses/`. This wrapper is MIT too.

## Levels

| Level  | Grebe's name | Checker play                | Cube            |
|--------|--------------|-----------------------------|-----------------|
| `2ply` | Quick        | one roll ahead              | two rolls ahead |
| `3ply` | Smart        | two rolls ahead             | two rolls ahead |

Plies are counted as XG counts them: the bare network is 1-ply. Grebe's own
source counts as gnubg does, one lower. In a race Quick looks two rolls ahead.
Beyond one roll Grebe looks at a representative set of rolls, not all 21.

Cube efficiency, the cube method and when the bear-off tables answer follow
Grebe's published JavaScript, which is where upstream decides them.

- `evaluateMoves` lists every legal play. Grebe searches the eight its network
  likes best. A play it would leave at an estimate is searched as well when the
  estimate ranks above a searched play, so the list never sets an unsearched
  figure over a searched one.
- `analyzeMove` searches the played move, whatever its rank.
- Match scores go up to 25-away, the size of the Kazaross-XG2 table. What Grebe
  cannot price is refused with the reason.

## Running

The two files in `grebe/data` that the engine reads belong beside the binary:
`puretd-prob5-512-512-256-256.bin` and `bearoff-os6-u16.bin`.

| Variable        | Meaning                                                        |
|-----------------|----------------------------------------------------------------|
| `GREBE_DATA`    | the folder with the two files, instead of the binary's own     |
| `GREBE_THREADS` | how many cores one decision uses, instead of those available   |

The number of threads changes the time, never a figure.

## Building

Needs a Rust toolchain, `bep` checked out beside this repository, and a C++
compiler. On Windows that is LLVM's `clang-cl` with the Visual Studio C++ build
tools; `CLANG_CL` names it when it is not in `C:\Program Files\LLVM`.

```
git clone https://github.com/customation/backgammon-engine-protocol bep
git clone --recurse-submodules https://github.com/customation/grebe-engine
cd grebe-engine
cargo build --release
```

## Correctness

`cargo test --release` checks that:

- the 200 decisions upstream recorded from its own release come out the same,
  within 2e-6, checker plays and cube decisions at both levels;
- the Rust declarations match the C structs, by the layout upstream reports;
- the number of threads changes no bit of an answer;
- a position is worth the same through this engine's own entry point as through
  the play that led to it.

The packs must also pass the protocol's conformance suite and
`.github/describe_check.py`.

## Moving to a newer Grebe

Move the submodule, run the tests, and raise the version in `Cargo.toml`. The
recorded decisions move with upstream, so a changed answer shows as a changed
file there. A push to `main` with a new version publishes the packs.

```
git -C grebe fetch origin
git -C grebe checkout <commit>
cargo test --release
```
