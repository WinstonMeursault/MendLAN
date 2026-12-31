"""Bundle the seven CI artifacts for the checked-out version. Run at repo root."""
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
import zipfile

PUBLIC_DOCS = ("README.md", "docs/README.zh-CN.md", "docs/API.md", "docs/API.zh-CN.md")

TARGETS = (
    "windows-x86", "windows-x86_64", "windows-arm64",
    "macos-x86_64", "macos-arm64", "linux-x86_64", "linux-arm64",
)


def identify(data):
    # Check the executable itself, independent of artifact names and host OS.
    if data.startswith(b"MZ"):
        offset = struct.unpack_from("<I", data, 60)[0]
        if data[offset:offset+4] == b"PE\0\0":
            machine = struct.unpack_from("<H", data, offset+4)[0]
            return "windows-" + {0x14c: "x86", 0x8664: "x86_64", 0xaa64: "arm64"}[machine]
    if data.startswith(b"\x7fELF\x02\x01"):
        machine = struct.unpack_from("<H", data, 18)[0]
        return "linux-" + {62: "x86_64", 183: "arm64"}[machine]
    if data.startswith(b"\xcf\xfa\xed\xfe"):
        cpu = struct.unpack_from("<I", data, 4)[0]
        return "macos-" + {0x1000007: "x86_64", 0x100000c: "arm64"}[cpu]
    raise ValueError("expected a single-architecture PE, ELF or Mach-O executable")


def package_skill(output):
    root = Path(".agents/skills/mendlan")
    with zipfile.ZipFile(output, "x", zipfile.ZIP_DEFLATED) as archive:
        for name in ("SKILL.md", "agents/openai.yaml"):
            archive.write(root / name, "mendlan/" + name)
        archive.write("LICENSE", "mendlan/LICENSE")


def package_program(output, name, data):
    with zipfile.ZipFile(output, "x", zipfile.ZIP_DEFLATED) as archive:
        entry = zipfile.ZipInfo(name)
        entry.create_system = 3
        entry.external_attr = 0o100755 << 16
        archive.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED)
        archive.write("LICENSE")
        for doc in PUBLIC_DOCS:
            archive.write(doc)


def package(artifacts, out):
    metadata = subprocess.check_output(["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"])
    version = json.loads(metadata)["packages"][0]["version"]
    tag = "v" + version
    subprocess.run(["git", "diff", "--exit-code", tag, "--"], check=True)
    binaries = []
    for target in TARGETS:
        name = "mendlan.exe" if target.startswith("windows-") else "mendlan"
        data = (artifacts / ("mendlan-" + target) / name).read_bytes()
        if identify(data) != target:
            raise ValueError("wrong architecture for " + target)
        binaries.append((target, name, data))

    out.mkdir(parents=True, exist_ok=False)
    for target, name, data in binaries:
        package_program(out / f"MendLAN-{tag}-{target}.zip", name, data)
    package_skill(out / f"MendLAN-{tag}-codex-skill.zip")
    subprocess.run(["git", "archive", "--format=zip", f"--prefix=MendLAN-{version}/",
                    "-o", out / f"MendLAN-{tag}-source.zip", tag], check=True)
    with (out / "SHA256SUMS").open("x", encoding="ascii", newline="\n") as sums:
        for bundle in sorted(out.glob("*.zip")):
            print(hashlib.sha256(bundle.read_bytes()).hexdigest(), bundle.name, sep="  ", file=sums)


if __name__ == "__main__":
    package(Path(sys.argv[1]), Path(sys.argv[2]))
