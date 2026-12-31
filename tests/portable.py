"""Run the attended acceptance suite outside the repository with only release files."""
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

repo = Path(__file__).resolve().parents[1]
exe = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    bundle = root / "MendLAN 现场"
    bundle.mkdir()
    for src in (exe, repo / "LICENSE", repo / "README.md"):
        shutil.copy2(src, bundle / src.name)
    program = bundle / exe.name
    version = subprocess.check_output([program, "--version"], cwd=root).decode().strip()
    expected = re.search(r'^version = "([^"]+)"', (repo / "Cargo.toml").read_text(), re.M).group(1)
    assert version == "mendlan " + expected, version
    # The interrupt test uses a disposable target/ as its working area.
    (root / "target").mkdir()
    subprocess.run([sys.executable, repo / "tests/attended.py", program], cwd=root, check=True)
    assert {p.name for p in bundle.iterdir()} == {exe.name, "LICENSE", "README.md"}
    assert not list((root / "target").iterdir())
