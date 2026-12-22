import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import notices

REPO_ROOT = Path(__file__).resolve().parents[2]
NOTICES_SCRIPT = REPO_ROOT / "scripts/release/notices.py"


class NoticesTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.files = {"LICENSE": b"MIT License", "LICENSES/README.md": b"index",
                      "LICENSES/dependency/NOTICE": b"attribution"}
        mock = patch.object(notices, "expected_files", return_value=self.files)
        mock.start()
        self.addCleanup(mock.stop)

    def test_cli_and_apk(self):
        for suffix, prefix in (("zip", ""), ("apk", "assets/")):
            path = self.root / f"sample.{suffix}"
            with zipfile.ZipFile(path, "w") as out:
                for name, data in self.files.items():
                    out.writestr(prefix + name, data)
            notices.verify(path)

    def write_notices(self, base):
        for name, data in self.files.items():
            (base / name).parent.mkdir(parents=True, exist_ok=True)
            (base / name).write_bytes(data)

    def test_desktop_and_cli(self):
        for suffix, prefix in (("tar.gz", ""), ("app.tar.gz", "skyphone.app/Contents/Resources/")):
            path = self.root / f"sample.{suffix}"
            base = self.root / prefix
            self.write_notices(base)
            notices.directory(base)
            if sys.platform == "darwin":
                subprocess.run(["xattr", "-w", "dev.skyphone.test", "attribution",
                                base / "LICENSES/dependency/NOTICE"], check=True)
            members = ["skyphone.app"] if prefix else ["LICENSE", "LICENSES"]
            subprocess.run(["scripts/release/archive.sh", path, self.root, *members], check=True)
            notices.verify(path)
            with tarfile.open(path) as archive:
                self.assertEqual({m.name for m in archive if m.isfile()},
                                 {prefix + name for name in self.files})

    def test_real_sidecar_is_not_silently_dropped(self):
        self.write_notices(self.root)
        (self.root / "LICENSES/._unexpected").write_bytes(b"unexpected")
        path = self.root / "sample.tar.gz"
        subprocess.run(["scripts/release/archive.sh", path, self.root, "LICENSE", "LICENSES"], check=True)
        with self.assertRaises(ValueError):
            notices.verify(path)

    def test_missing_changed_and_misplaced(self):
        for override in (None, b"edited", b""):
            with zipfile.ZipFile(self.root / "sample.apk", "w") as out:
                for name, data in self.files.items():
                    if name.endswith("NOTICE"):
                        if override is None:
                            continue
                        data = override
                    out.writestr("assets/" + name, data)
            with self.assertRaises(ValueError):
                notices.verify(self.root / "sample.apk")
        with self.assertRaises(ValueError):
            notices.compare([(name, lambda: data) for name, data in self.files.items()], "assets/")


class GitNoticesTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        root = Path.cwd()
        os.chdir(self.root)
        self.addCleanup(os.chdir, root)
        ceiling = patch.dict(os.environ, {"GIT_CEILING_DIRECTORIES": str(self.root.parent)})
        ceiling.start()
        self.addCleanup(ceiling.stop)
        self.git("init", "-q")
        self.git("config", "user.name", "Release Test")
        self.git("config", "user.email", "release-test@example.invalid")
        self.git("config", "commit.gpgsign", "false")
        shutil.copyfile(REPO_ROOT / ".gitattributes", self.root / ".gitattributes")
        self.files = {
            "LICENSE": b"MIT License\n\nPermission is hereby granted...\n",
            "LICENSES/README.md": b"# Third-party notices\n",
            "LICENSES/nested/NOTICE.txt": b"attribution\nsecond line\n",
        }
        self.windows_scripts = {
            "scripts/run.bat": b"@echo off\r\necho batch\r\n",
            "scripts/run.cmd": b"@echo off\r\necho cmd\r\n",
            "scripts/run.ps1": b"Write-Host 'ps1'\r\n",
        }
        self.write_all(self.files)
        self.write_all(self.windows_scripts)
        self.git("add", ".")
        self.git("commit", "-q", "-m", "notices")

    def git(self, *args, autocrlf=None):
        prefix = [] if autocrlf is None else ["-c", f"core.autocrlf={autocrlf}"]
        return subprocess.run(["git", *prefix, *args], check=True, capture_output=True).stdout

    def write_all(self, mapping):
        for name, data in mapping.items():
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)

    def blob(self, name):
        return self.git("show", f"HEAD:{name}")

    def write_zip(self, name="sample.zip"):
        path = self.root / name
        with zipfile.ZipFile(path, "w") as out:
            for notice in sorted(self.files):
                out.write(self.root / notice, notice)
        return path

    def test_gitattributes_checkout_with_autocrlf_keeps_lf_notices_and_windows_scripts(self):
        for name in (*self.files, *self.windows_scripts):
            (self.root / name).unlink()
        self.git("checkout", "--", ".", autocrlf="true")
        for name in self.files:
            data = (self.root / name).read_bytes()
            self.assertEqual(data, self.blob(name), name)
            self.assertNotIn(b"\r", data, name)
        for name, data in self.windows_scripts.items():
            self.assertEqual((self.root / name).read_bytes(), data, name)
            self.assertEqual(self.blob(name), data, name)

    def test_gitattributes_covers_current_and_future_shipped_notices(self):
        shipped = [p.decode("utf-8") for p in
                   self.git("ls-files", "-z", "--", "LICENSE", "LICENSES").split(b"\0") if p]
        self.assertGreaterEqual(len(shipped), 3)
        self.assertIn("LICENSE", shipped)
        self.assertIn("LICENSES/README.md", shipped)
        candidates = [*shipped, "LICENSES/future/nested/NOTICE",
                      *self.windows_scripts, "android/gradlew.bat", "scripts/archive.sh"]
        attrs = self.git("check-attr", "text", "eol", "--", *candidates).decode("utf-8").splitlines()
        resolved = {}
        for line in attrs:
            path, attr, value = line.split(": ", 2)
            resolved.setdefault(path, {})[attr] = value
        for name in [*shipped, "LICENSES/future/nested/NOTICE"]:
            self.assertEqual(resolved[name], {"text": "set", "eol": "lf"}, name)
            if name in shipped:
                self.assertNotIn(b"\r", self.blob(name), name)
        for name in (*self.windows_scripts, "android/gradlew.bat"):
            self.assertEqual(resolved[name], {"text": "unset", "eol": "unspecified"}, name)
        self.assertEqual(resolved["scripts/archive.sh"], {"text": "set", "eol": "lf"})

    def test_repo_packagers_only_ship_attributes_covered_notices(self):
        tauri = json.loads((REPO_ROOT / "app/src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
        self.assertEqual(tauri["bundle"]["resources"],
                         {"../../LICENSE": "LICENSE", "../../LICENSES/": "LICENSES/"})
        gradle = (REPO_ROOT / "android/app/build.gradle.kts").read_text(encoding="utf-8")
        self.assertIn('include("LICENSE", "LICENSES/**")', gradle)
        shipped = [p.decode("utf-8") for p in subprocess.run(
            ["git", "ls-files", "-z", "--", "LICENSE", "LICENSES"],
            cwd=REPO_ROOT, check=True, capture_output=True).stdout.split(b"\0") if p]
        attrs = subprocess.run(["git", "check-attr", "text", "eol", "--", *shipped],
                               cwd=REPO_ROOT, check=True, capture_output=True,
                               text=True).stdout.splitlines()
        self.assertEqual(len(attrs), 2 * len(shipped))
        for line in attrs:
            self.assertTrue(line.endswith((": text: set", ": eol: lf")), line)

    def test_crlf_worktree_rejects_crlf_archive_and_restore_writes_blob_bytes(self):
        crlf = {name: data.replace(b"\n", b"\r\n") for name, data in self.files.items()}
        self.write_all(crlf)
        self.assertEqual(notices.expected_files(), self.files)
        with self.assertRaises(ValueError):
            notices.verify(self.write_zip("crlf.zip"))

        subprocess.run([sys.executable, "-B", str(NOTICES_SCRIPT), "--restore"], check=True)
        for name, data in self.files.items():
            self.assertEqual((self.root / name).read_bytes(), data, name)
            self.assertEqual(data, self.blob(name), name)
        notices.verify(self.write_zip("lf.zip"))
        with zipfile.ZipFile(self.root / "lf.zip") as archive:
            for name, data in self.files.items():
                self.assertEqual(archive.read(name), self.blob(name), name)

    def test_restore_refuses_real_edits_or_untracked_notices_but_expected_allows_review(self):
        edited = self.root / "LICENSES/nested/NOTICE.txt"
        edited.write_bytes(b"updated attribution\n")
        with self.assertRaises(ValueError):
            notices.restore()
        self.assertEqual(edited.read_bytes(), b"updated attribution\n")
        self.assertEqual(notices.expected_files()["LICENSES/nested/NOTICE.txt"],
                         b"updated attribution\n")
        notices.verify(self.write_zip("edited.zip"))

        edited.write_bytes(self.files["LICENSES/nested/NOTICE.txt"])
        extra = self.root / "LICENSES/untracked.txt"
        extra.write_bytes(b"untracked\n")
        with self.assertRaises(ValueError):
            notices.restore()
        self.assertEqual(extra.read_bytes(), b"untracked\n")

    def test_source_export_without_git_falls_back_to_worktree(self):
        shutil.move(self.root / ".git", self.root / "git-metadata-off")
        self.assertEqual(notices.expected_files(), self.files)
        notices.verify(self.write_zip("exported.zip"))
