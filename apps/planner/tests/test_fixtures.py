"""The golden fixtures in contracts/fixtures match what the Python gives today (`tri_planner.fixtures`)."""

from __future__ import annotations

from pathlib import Path

from tri_planner import fixtures


def test_committed_fixtures_are_up_to_date():
    stale = fixtures.check()
    assert not stale, f"Out of date, run `uv run python -m tri_planner.fixtures` in apps/planner: {stale}"


def test_generating_twice_gives_the_same_files(tmp_path: Path):
    fixtures.write(tmp_path / "a")
    fixtures.write(tmp_path / "b")
    assert fixtures.differences(tmp_path / "a", tmp_path / "b") == []


def test_check_finds_an_edited_case(tmp_path: Path):
    fixtures.write(tmp_path)
    case = tmp_path / "zones" / "format_pace" / "whole_seconds.json"
    case.write_text(case.read_text().replace('"4:45"', '"4:46"'))
    (tmp_path / "zones" / "format_pace" / "extra.json").write_text("{}\n")
    assert fixtures.check(tmp_path) == ["zones/format_pace/extra.json", "zones/format_pace/whole_seconds.json"]


def test_every_function_has_described_cases():
    for module in fixtures.modules():
        for function in module.FUNCTIONS:
            assert function.cases, function.name
            for case in function.cases:
                assert case.description.endswith("."), (function.name, case.name)


def test_xlsx_writer_reads_back_with_openpyxl():
    import io
    from datetime import date, datetime

    from openpyxl import load_workbook

    from tri_planner.fixtures.xlsx_file import xlsx_file

    rows = [["Date", "Name", "Value", "Flag"], [date(2031, 5, 5), "A & <b>", 2.5, True], [None, None, 7]]
    data = xlsx_file([("First", rows), ("Second", [["Only"]])])
    assert data == xlsx_file([("First", rows), ("Second", [["Only"]])])
    book = load_workbook(io.BytesIO(data), read_only=True, data_only=True)
    assert book.sheetnames == ["First", "Second"]
    read = list(book["First"].iter_rows(values_only=True))
    assert read == [
        ("Date", "Name", "Value", "Flag"),
        (datetime(2031, 5, 5), "A & <b>", 2.5, True),
        (None, None, 7, None),
    ]
