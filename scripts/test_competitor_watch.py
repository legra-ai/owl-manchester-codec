"""Test the competitor-watch verdict on synthetic benchmark tables."""
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "scripts/competitor_watch.py"
HEADER = "operation\tsubject\tside\tnanos\tpeak_bytes\n"


def judge(rows: str, *flags: str) -> int:
    with tempfile.TemporaryDirectory() as temp:
        table = Path(temp) / "run.tsv"
        table.write_text(HEADER + rows)
        report = Path(temp) / "report.md"
        result = subprocess.run(
            [sys.executable, str(SCRIPT), str(table), "--report", str(report), *flags],
            capture_output=True,
        )
        return result.returncode


def main() -> None:
    win = "read\tours\tours\t100\t100\nread\tthem\tcompetitor\t95\t95\n"
    loss = "read\tours\tours\t100\t100\nread\tthem\tcompetitor\t50\t50\n"
    faster = "read\tours\tours\t100\t100\nread\tthem\tcompetitor\t50\t200\n"
    assert judge(win) == 0, "within the margin is not a loss"
    assert judge(loss) == 1, "faster and smaller is a loss"
    assert judge(faster) == 0, "faster but larger is not a loss under both"
    assert judge(faster, "--metric", "speed") == 1, "faster is a loss under speed"
    assert judge("read\tours\tours\t1\t1\n") == 2, "no competitor rows is an error"
    workflow = (ROOT / ".github/workflows/competitor-watch.yml").read_text()
    assert "set -e" not in workflow and "bash -e" not in workflow
    # The benchmark's competitors, which Dependabot keeps up to date.
    measured = tomllib.loads((ROOT / "Cargo.toml").read_text())["dev-dependencies"]
    for crate in ("horned-owl", "horned-pest", "tree-sitter-owl-ms"):
        assert crate in measured, f"{crate} is measured"
    print("competitor watch ok")


if __name__ == "__main__":
    main()
