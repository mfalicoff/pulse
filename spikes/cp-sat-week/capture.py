"""Capture every CP-SAT model the Python scheduler solves for the planner contract's invented cases.

Run from this folder: ``uv run --project ../../apps/planner python capture.py``.

For each case in ``contracts/fixtures/planner/{solve-week,adapt,build-plan}/`` it calls the headless planner API (as
the fixtures do, so the solver runs `scheduler.DETERMINISTIC`) with ``CpSolver.solve`` wrapped, and writes, for each
solve, ``models/<endpoint>__<case>__<n>.{model,params,response}.pb``: the model exactly as Python built it, the
solver parameters Python set, and Python's answer. ``models/index.json`` lists them with Python's status, objective
and wall time. The inputs are the fixtures' invented requests; nothing here reads real data.
"""

from __future__ import annotations

import json
import time
from pathlib import Path

from google.protobuf import text_format
from ortools.sat import cp_model_pb2, sat_parameters_pb2
from ortools.sat.python import cp_model
from tri_planner.planner_api import handle

HERE = Path(__file__).resolve().parent
FIXTURES = HERE.parents[1] / "contracts" / "fixtures" / "planner"
OUT = HERE / "models"
ENDPOINTS = ("solve-week", "adapt", "build-plan")
# Invented variants of the week before it starts, so the models also hold what the fixtures don't reach: trips to
# each place (cumulative and extra no-overlap constraints), a commute (legs), and four sessions a day allowed.
VARIANTS = {
    "travel_and_commute": {
        "travel_minutes": {"pool": 20, "gym": 10, "track": 15},
        "commute": {"run": True, "bike": True, "days": [0, 1, 2, 3, 4], "max_days": 3},
    },
    "four_a_day_gym_bikes": {"max_sessions_per_day": 4, "gym_bikes": True, "gym_treadmills": True},
}

captured: list[tuple[bytes, bytes, bytes, float]] = []
SCRATCH = HERE / "models" / "scratch.pb"
_solve = cp_model.CpSolver.solve


def _capturing_solve(self: cp_model.CpSolver, model: cp_model.CpModel, *args, **kwargs):
    began = time.perf_counter()
    status = _solve(self, model, *args, **kwargs)
    took = time.perf_counter() - began
    # OR-Tools 9.15's Python protos are pybind11 objects with no SerializeToString: the model goes through
    # export_to_file (binary), the parameters and the response through text format.
    model.export_to_file(str(SCRATCH))
    params = text_format.Parse(str(self.parameters), sat_parameters_pb2.SatParameters())
    response = text_format.Parse(str(self.response_proto), cp_model_pb2.CpSolverResponse())
    captured.append((SCRATCH.read_bytes(), params.SerializeToString(), response.SerializeToString(), took))
    return status


def main() -> None:
    cp_model.CpSolver.solve = _capturing_solve
    OUT.mkdir(exist_ok=True)
    for old in OUT.glob("*.pb"):
        old.unlink()
    index = []
    cases = [
        (endpoint, case.stem, json.loads(case.read_text())["input"])
        for endpoint in ENDPOINTS
        for case in sorted((FIXTURES / endpoint).glob("*.json"))
    ]
    base = json.loads((FIXTURES / "solve-week" / "week_not_started.json").read_text())["input"]
    for variant, changes in VARIANTS.items():
        cases.append(("solve-week", f"variant_{variant}", {**base, "settings": {**base["settings"], **changes}}))
    for endpoint, stem, body in cases:
        captured.clear()
        status, _ = handle("POST", f"/{endpoint}", json.dumps(body).encode())
        for n, (model, params, response, took) in enumerate(captured):
            name = f"{endpoint}__{stem}__{n}"
            (OUT / f"{name}.model.pb").write_bytes(model)
            (OUT / f"{name}.params.pb").write_bytes(params)
            (OUT / f"{name}.response.pb").write_bytes(response)
            parsed = cp_model_pb2.CpSolverResponse.FromString(response)
            proto = cp_model_pb2.CpModelProto.FromString(model)
            index.append(
                {
                    "name": name,
                    "http_status": status,
                    "variables": len(proto.variables),
                    "constraints": len(proto.constraints),
                    "status": cp_model_pb2.CpSolverStatus.Name(parsed.status),
                    "objective": parsed.objective_value,
                    "python_seconds": round(took, 4),
                }
            )
    SCRATCH.unlink(missing_ok=True)
    (OUT / "index.json").write_text(json.dumps(index, indent=2) + "\n")
    print(f"{len(index)} solves captured")


if __name__ == "__main__":
    main()
