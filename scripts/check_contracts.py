# /// script
# requires-python = ">=3.12"
# dependencies = ["openapi-spec-validator==0.7.2", "pyyaml==6.0.3"]
# ///
"""Check the contracts: both OpenAPI files are valid 3.1, and `contracts/fixtures` follows its layout.

Run from anywhere with `uv run --script scripts/check_contracts.py`. The layout is described in
`contracts/fixtures/README.md`: `<module>/README.md` and `<module>/<function>/<case>.json`, each case a JSON object
with `input`, `output` and an optional `description`.
"""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CONTRACTS = ROOT / "contracts"
SPECS = ("openapi.yaml", "planner.yaml")
FIXTURES = CONTRACTS / "fixtures"

NAME = re.compile(r"^[a-z0-9]+(?:[_-][a-z0-9]+)*$")
CASE_KEYS = {"input", "output"}
OPTIONAL_KEYS = {"description"}


def check_spec(path: Path) -> list[str]:
    import yaml
    from openapi_spec_validator import validate
    from openapi_spec_validator.validation.exceptions import OpenAPIValidationError
    from referencing.exceptions import Unresolvable

    try:
        spec = yaml.safe_load(path.read_text(encoding="utf-8"))
    except (OSError, yaml.YAMLError) as e:
        return [f"{path.relative_to(ROOT)}: not readable YAML: {e}"]
    if not isinstance(spec, dict) or not str(spec.get("openapi", "")).startswith("3.1."):
        return [f"{path.relative_to(ROOT)}: not an OpenAPI 3.1 document"]
    try:
        validate(spec)
    except OpenAPIValidationError as e:
        return [f"{path.relative_to(ROOT)}: {e.message}"]
    except Unresolvable as e:
        return [f"{path.relative_to(ROOT)}: $ref {e.ref} points to nothing"]
    return []


def check_case(path: Path) -> list[str]:
    where = path.relative_to(ROOT)
    try:
        case = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as e:
        return [f"{where}: not valid JSON: {e}"]
    if not isinstance(case, dict):
        return [f"{where}: a case is a JSON object"]
    errors = []
    if missing := CASE_KEYS - case.keys():
        errors.append(f"{where}: missing {', '.join(sorted(missing))}")
    if extra := case.keys() - CASE_KEYS - OPTIONAL_KEYS:
        errors.append(f"{where}: unexpected {', '.join(sorted(extra))}")
    if "description" in case and not isinstance(case["description"], str):
        errors.append(f"{where}: description is a string")
    return errors


def check_fixtures(root: Path = FIXTURES) -> list[str]:
    if not (root / "README.md").is_file():
        return [f"{root.relative_to(ROOT)}: missing README.md"]
    errors = []
    for module in sorted(root.iterdir()):
        where = module.relative_to(ROOT)
        if module.name == "README.md":
            continue
        if not module.is_dir() or not NAME.match(module.name):
            errors.append(f"{where}: expected a module folder with a snake_case name")
            continue
        if not (module / "README.md").is_file():
            errors.append(f"{where}: missing README.md (cases, generator command, tolerance)")
        for function in sorted(module.iterdir()):
            where = function.relative_to(ROOT)
            if function.name == "README.md":
                continue
            if not function.is_dir() or not NAME.match(function.name):
                errors.append(f"{where}: expected a function folder with a snake_case name")
                continue
            cases = sorted(function.iterdir())
            if not cases:
                errors.append(f"{where}: no cases")
            for case in cases:
                if case.suffix != ".json" or not case.is_file() or not NAME.match(case.stem):
                    errors.append(f"{case.relative_to(ROOT)}: expected <case>.json with a snake_case name")
                    continue
                errors += check_case(case)
    return errors


def main() -> int:
    errors = [e for name in SPECS for e in check_spec(CONTRACTS / name)]
    errors += check_fixtures()
    for e in errors:
        print(e, file=sys.stderr)
    if errors:
        return 1
    print(f"Contracts OK: {', '.join(SPECS)} and fixtures/.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
