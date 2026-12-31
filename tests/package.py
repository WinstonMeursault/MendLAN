"""Check architecture detection without executing foreign binaries."""
import struct
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from scripts.package import identify, package_program, package_skill


class ArchitectureTests(unittest.TestCase):
    def test_windows(self):
        data = bytearray(128)
        data[:2] = b"MZ"
        struct.pack_into("<I", data, 60, 80)
        for machine, arch in [(0x14c, "x86"), (0x8664, "x86_64"), (0xaa64, "arm64")]:
            struct.pack_into("<4sH", data, 80, b"PE\0\0", machine)
            self.assertEqual(identify(data), "windows-" + arch)

    def test_unix(self):
        for arch, machine, cpu in [("x86_64", 62, 7), ("arm64", 183, 12)]:
            elf = b"\x7fELF\x02\x01" + bytes(12) + struct.pack("<H", machine)
            self.assertEqual(identify(elf), "linux-" + arch)
            macho = struct.pack("<II", 0xfeedfacf, 0x1000000 | cpu)
            self.assertEqual(identify(macho), "macos-" + arch)

    def test_unknown_and_universal(self):
        for data in [b"", b"\xca\xfe\xba\xbe", bytes(64)]:
            with self.assertRaises(ValueError):
                identify(data)


class ProgramTests(unittest.TestCase):
    def test_public_docs_in_portable_package(self):
        docs = {"README.md", "docs/README.zh-CN.md", "docs/API.md", "docs/API.zh-CN.md"}
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "portable.zip"
            package_program(path, "mendlan", b"sample")
            with ZipFile(path) as archive:
                self.assertEqual(set(archive.namelist()), docs | {"mendlan", "LICENSE"})
                self.assertEqual(archive.read("mendlan"), b"sample")
                self.assertTrue(archive.getinfo("mendlan").external_attr >> 16 & 0o111)
                for name in docs:
                    self.assertEqual(archive.read(name), Path(name).read_bytes())


class SkillTests(unittest.TestCase):
    def test_skill_archive(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "skill.zip"
            package_skill(path)
            with ZipFile(path) as archive:
                self.assertEqual(set(archive.namelist()), {
                    "mendlan/SKILL.md", "mendlan/agents/openai.yaml", "mendlan/LICENSE"
                })
                self.assertEqual(archive.read("mendlan/SKILL.md"),
                                 Path(".agents/skills/mendlan/SKILL.md").read_bytes())
