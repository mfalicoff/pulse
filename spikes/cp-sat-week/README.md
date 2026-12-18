# Spike: the weekly scheduler's CP-SAT model through the Rust `cp_sat` crate

The question ([architecture.md, Rust first, ported gradually](../../docs/pulse/architecture.md#rust-first-ported-gradually), step 4):
can the `cp_sat` crate (Rust bindings to OR-Tools CP-SAT) solve a real week with the same result as the Python
scheduler? If not, the scheduler stays in Python behind the planner contract.

**Answer: yes.** Given the exact model Python builds, the crate returns the same status, the same objective and the
same assignment of every variable, on every invented week tried, at the same speed. The bindings are not what
limits a port. They are thin, though: a port writes its own model builder, and it has to ship the OR-Tools C++
library. The real cost of a port is the 3,000 lines that build the model (`scheduler.py`) and the code around them
(`planner.py`, `draft.py`, `decisions.py`), not the solver.

This folder is a throwaway spike, not production code. Nothing in `apps/` depends on it.

## What was run

1. `capture.py` calls the headless planner API (`planner_api.handle`) on every invented case in
   `contracts/fixtures/planner/` (`solve-week`, `adapt`, `build-plan`), plus two invented variants of the week
   before it starts. It wraps `CpSolver.solve` and writes, for each solve, the model exactly as Python built it,
   the solver parameters Python set (`scheduler.DETERMINISTIC`: 1 worker, seed 0, 30 s of deterministic time),
   and Python's response. Only `solve-week` solves (`adapt` and `build-plan` don't call CP-SAT): 8 models.
2. `src/main.rs` reads each model with the crate's prost types and, through `cp_sat::ffi::solve_with_parameters`:
   - checks the model and parameters re-encode to the same bytes (nothing lost going through prost) and that
     `validate_cp_model` accepts the model;
   - solves with Python's parameters and compares status, objective and the full solution vector;
   - solves as the app does by default (8 workers, 10 s) and compares status and objective;
   - checks Python's assignment is feasible for the model as Rust holds it (`solution_is_feasible`).
3. `src/native.rs` builds a small invented week directly in Rust with the constraint kinds the scheduler uses
   (optional fixed-size intervals, no-overlap per day, a cumulative for trips to a building, linear rules,
   `bool_or`, a drop-cost objective) and checks the solver finds the optimum worked out by hand.

Both sides used OR-Tools 9.15: the PyPI wheel `ortools 9.15.6755` (`apps/planner/uv.lock`) and nixpkgs'
`or-tools 9.15` C++ library.

## Results

| Solve | Variables | Constraints | Objective | Same as Python (1 worker) | Same objective (8 workers) | Python s | Rust s | Rust 8 workers s |
| --- | ---: | ---: | ---: | --- | --- | ---: | ---: | ---: |
| `day_before_hard` | 646 | 2009 | 17 | yes | yes | 0.066 | 0.066 | 0.051 |
| `draft_pin_kept` | 647 | 2002 | 15 | yes | yes | 0.059 | 0.058 | 0.049 |
| `midweek_after_done_monday` | 462 | 1088 | 13 | yes | yes | 0.032 | 0.033 | 0.029 |
| `rain_wednesday` | 645 | 2001 | 15 | yes | yes | 0.058 | 0.057 | 0.048 |
| `red_readiness_today` | 308 | 834 | 13 | yes | yes | 0.020 | 0.020 | 0.020 |
| `week_not_started` | 645 | 2001 | 13 | yes | yes | 0.062 | 0.064 | 0.058 |
| variant: travel to each place and a commute | 824 | 1776 | 1024 | yes | yes | 0.192 | 0.190 | 0.209 |
| variant: four sessions a day, gym bikes and treadmills | 743 | 2408 | 13 | yes | yes | 0.079 | 0.084 | 0.083 |

All optimal. "Same" means the same status, the same objective and the same value for every variable. The models
hold linear constraints (most with enforcement literals), intervals, no-overlap, `bool_or` and, in the travel
variant, 16 cumulative constraints: every constraint kind `scheduler.solve` emits. The native week solved to its
hand-worked optimum (2).

Times are one run each on the fear workstation, wall-clock around the solve call alone. CP-SAT does the work on both
sides, so they match.

## Findings

**The solver.** Same OR-Tools version, same model, same parameters: the same answer, variable for variable, from
the Python wheel and from a separately built C++ library. So a Rust port could keep the planner fixtures exact, as
long as Python and Rust pin the same OR-Tools version. With different versions, ties between equally good weeks may
break differently: a parity test would then compare the objective and the rule checks (`tests/rules.py`), not the
exact placements.

**The crate's builder is too small for the scheduler.** `cp_sat` 0.4.1's `CpModelBuilder` has Boolean and integer
variables, linear constraints, and/or/xor, at-most-one, exactly-one, all-different, min/max, hints and an objective.
It has no intervals, no-overlap or cumulative, which the scheduler's day layout is built on, and its proto is
private, so they can't be added to a builder's model. The generated proto types are public and complete, so a
port writes its own small builder over `CpModelProto` (`src/native.rs` does it in about 100 lines) or forks the
crate's. `CpModelProto` in the crate matches OR-Tools 9.15 field for field.

**The crate's `SatParameters` is behind 9.15.** It lacks about 30 parameters added since (none of which the
scheduler sets), and prost drops unknown fields, so those can't be set from Rust without regenerating the protos.
Everything the scheduler sets (workers, seed, time limits) is there.

**The wrapper is minimal.** Solve (with or without parameters), model and response statistics, validation and a
feasibility check. No solution callback, no way to stop a running solve, no log callback. `scheduler.solve` uses
none of these (it reads the final response only); a port that wanted to stream improving weeks or cancel a solve
would extend the C++ wrapper.

**Building it.** The crate doesn't bundle OR-Tools (the Python wheel does): it compiles a small C++ wrapper against
an installed OR-Tools and links `libortools` and `libprotobuf` dynamically. On fear this needed:

- the protobuf and abseil headers OR-Tools was built with, and no other protobuf on the include path (a newer one
  breaks the build);
- `CXXFLAGS=-std=c++20`, because the crate compiles with `-std=c++17` and this abseil's headers need C++20;
- `PROTOC` set, for prost-build.

`shell.nix` holds all of it. For `pulse-api` this means the build image and the runtime image both carry OR-Tools
(`libortools.so` is 33 MB here, and nixpkgs' build links SCIP, CBC, HiGHS and others along with it; Google's
prebuilt archives are similar), and CI installs it too. The crate pins prost 0.8 (2021), which would sit next to
whatever prost the backend uses.

**The crate itself.** `KardinalAI/cp_sat`, Apache-2.0. 0.4.0 and 0.4.1 came out in 2026 after a gap since 2021,
with the protos updated to recent OR-Tools. A small, lightly maintained crate: a port should expect to vendor or
fork it.

## Recommendation

The precondition in architecture.md is met: the bindings solve a real week with the same result. Whether to port
the scheduler is now a question of cost, not of the solver:

- **Keep the scheduler in Python** for now, behind the planner contract, as planned (it is the last port step).
  Nothing here argues for moving it earlier.
- **When it is ported:** port the model building (`_options`, `solve` and its rule helpers) to Rust over a small
  in-house builder on the crate's proto types; pin the same OR-Tools version as the Python planner until the
  Python is deleted, so the solve-week fixtures stay exact; port `tests/rules.py` as the acceptance check; and add
  OR-Tools to the backend's build and runtime images and to CI.

## Run it

From this folder, on Linux with Nix:

```bash
uv run --project ../../apps/planner python capture.py   # writes models/ (git-ignored)
nix-shell --run 'cargo run --release'                    # exits 1 on any difference
```

`nix-shell` needs `<nixpkgs>` on `NIX_PATH`; on a flakes-only machine prefix it with `NIX_PATH=nixpkgs=flake:nixpkgs`.

Without Nix: install OR-Tools 9.15's C++ archive, set `ORTOOLS_PREFIX` to it, and set `PROTOC` and `CXXFLAGS` as
`shell.nix` does.

Every input is a planner fixture's invented request or a variant of one; nothing reads real data.
