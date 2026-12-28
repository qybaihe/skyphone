"""Check the full release inventory before uploading to a GitHub draft."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil


def version():
    v = json.loads(Path("app/package.json").read_text())["version"]
    if not re.fullmatch(r"(0|[1-9]\d*)(\.(0|[1-9]\d?)){2}", v):
        raise ValueError("Expected major.minor.patch with minor and patch below 100")
    if json.loads(Path("app/src-tauri/tauri.conf.json").read_text())["version"] != v:
        raise ValueError("Tauri version mismatch")
    for path in ("Cargo.toml", "app/src-tauri/Cargo.toml"):
        if re.search(r'^version = "([^"]+)"', Path(path).read_text(), re.M)[1] != v:
            raise ValueError(f"Version mismatch in {path}")
    return v


def inventory(v):
    return {
        f"skyphone-v{v}-android.apk": "Android 11+ · Standalone APK / 安卓独立版",
        f"skyphone_{v}_aarch64.dmg": "macOS Apple Silicon · DMG",
        f"skyphone_{v}_aarch64.app.tar.gz": "macOS Apple Silicon · App",
        f"skyphone_{v}_x64.dmg": "macOS Intel · DMG",
        f"skyphone_{v}_x64.app.tar.gz": "macOS Intel · App",
        f"skyphone_{v}_x64_en-US.msi": "Windows x64 · MSI",
        f"skyphone_{v}_x64-setup.exe": "Windows x64 · Setup",
        f"skyphone-v{v}-aarch64-apple-darwin.tar.gz": "CLI · macOS Apple Silicon",
        f"skyphone-v{v}-x86_64-apple-darwin.tar.gz": "CLI · macOS Intel",
        f"skyphone-v{v}-x86_64-pc-windows-msvc.zip": "CLI · Windows x64",
        f"skyphone-v{v}-x86_64-unknown-linux-gnu.tar.gz": "CLI · Linux x64",
    }


def prepare(raw, out, repo, tag):
    v = version()
    if tag != f"v{v}":
        raise ValueError("Tag and package versions disagree")
    assets = inventory(v)
    files = [p for p in raw.rglob("*") if p.is_file()]
    if sorted(p.name for p in files) != sorted(assets):
        raise ValueError(f"Unexpected, duplicate or missing assets: {files}")
    out.mkdir()
    for p in files:
        if p.is_symlink() or not p.stat().st_size:
            raise ValueError(p)
        shutil.copyfile(p, out / p.name)
    sums = "SHA256SUMS.txt"
    with (out / sums).open("w") as manifest:
        for name in assets:
            digest = hashlib.sha256((out / name).read_bytes()).hexdigest()
            print(digest, name, sep="  ", file=manifest)
    assets[sums] = "SHA-256 checksums / 校验和"
    base = f"https://github.com/{repo}/releases/download/{tag}"
    links = [f"[{label}]({base}/{name})" for name, label in assets.items()]
    notes = Path("scripts/release/notes.md").read_text()
    notes = notes.replace("{cert}", Path("scripts/release/android-cert.sha256").read_text().strip())
    notes = notes.replace("{sha}", os.environ["GITHUB_SHA"])
    return notes.replace("{apk}", links[0]).replace("{downloads}", "\n".join(
        "- " + link for link in links[1:]))


if __name__ == "__main__":
    print(prepare(Path("release-raw"), Path("release-assets"),
                  os.environ["GITHUB_REPOSITORY"], os.environ["GITHUB_REF_NAME"]))
