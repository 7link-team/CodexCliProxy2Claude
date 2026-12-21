import hashlib
import os
import pathlib
import plistlib
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

target = os.environ["TARGET"]
version = os.environ["VERSION"]
root = pathlib.Path.cwd()
binary_dir = root / "target" / target / "release"
output = root / "release-assets"
output.mkdir(exist_ok=True)


def run(*args):
    subprocess.run([str(arg) for arg in args], check=True)


def png_icon(pixels, size):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = bytearray()
    for y in range(size):
        rows.append(0)
        for x in range(size):
            start = (y * 32 // size * 32 + x * 32 // size) * 4
            rows.extend(pixels[start:start + 4])
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def mac_package(work):
    app = work / "Codex Proxy.app"
    contents = app / "Contents"
    executables = contents / "MacOS"
    resources = contents / "Resources"
    executables.mkdir(parents=True)
    resources.mkdir()
    shutil.copy2(binary_dir / "codex-proxy-desktop", executables / "codex-proxy-desktop")
    shutil.copy2(binary_dir / "codex-proxy", executables / "codex-proxy")
    iconset = work / "app.iconset"
    iconset.mkdir()
    pixels = (root / "assets" / "app.rgba").read_bytes()

    for size in (16, 32, 128, 256, 512):
        for scale in (1, 2):
            suffix = "@2x" if scale == 2 else ""
            (iconset / f"icon_{size}x{size}{suffix}.png").write_bytes(png_icon(pixels, size * scale))
    run("iconutil", "-c", "icns", iconset, "-o", resources / "app.icns")
    with (contents / "Info.plist").open("wb") as handle:
        plistlib.dump({
            "CFBundleIdentifier": "com.codexcliproxy.claude",
            "CFBundleName": "Codex Proxy",
            "CFBundleDisplayName": "Codex Proxy",
            "CFBundleExecutable": "codex-proxy-desktop",
            "CFBundlePackageType": "APPL",
            "CFBundleIconFile": "app.icns",
            "CFBundleShortVersionString": version,
            "CFBundleVersion": version,
            "NSHighResolutionCapable": True,
        }, handle)
    run("codesign", "--force", "--deep", "--sign", "-", app)
    image_root = work / "image"
    image_root.mkdir()
    shutil.move(app, image_root / app.name)
    (image_root / "Applications").symlink_to("/Applications")
    run("hdiutil", "create", "-volname", "Codex Proxy", "-srcfolder", image_root, "-format", "UDZO",
        output / f"codex-proxy-{target}.dmg")


def deb_package(work):
    arch = {"x86_64": "amd64", "aarch64": "arm64"}[target.split("-")[0]]
    package = work / "deb"
    control = package / "DEBIAN"
    binaries = package / "usr/bin"
    applications = package / "usr/share/applications"
    icons = package / "usr/share/icons/hicolor/32x32/apps"
    for directory in (control, binaries, applications, icons):
        directory.mkdir(parents=True)
    for binary in ("codex-proxy", "codex-proxy-desktop"):
        shutil.copy2(binary_dir / binary, binaries / binary)
        (binaries / binary).chmod(0o755)
    (control / "control").write_text(
        f"Package: codex-cli-proxy\nVersion: {version}\nArchitecture: {arch}\n"
        "Maintainer: 7link-team\nSection: utils\nPriority: optional\n"
        "Depends: libgtk-3-0 | libgtk-3-0t64, libayatana-appindicator3-1 | libappindicator3-1, libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0\n"
        "Description: Codex CLI proxy for Claude Code with desktop service manager\n",
        encoding="utf-8",
    )
    (applications / "codex-proxy.desktop").write_text(
        "[Desktop Entry]\nType=Application\nName=Codex Proxy\nExec=codex-proxy-desktop\nIcon=codex-proxy\nTerminal=false\nCategories=Utility;Development;\n",
        encoding="utf-8",
    )
    (icons / "codex-proxy.png").write_bytes(png_icon((root / "assets" / "app.rgba").read_bytes(), 32))
    run("dpkg-deb", "--build", "--root-owner-group", package, output / f"codex-proxy-{target}.deb")


with tempfile.TemporaryDirectory() as directory:
    work = pathlib.Path(directory)
    if sys.platform == "win32":
        compiler = pathlib.Path(os.environ["ProgramFiles(x86)"]) / "Inno Setup 6" / "ISCC.exe"
        run(compiler, f"/DAppVersion={version}", f"/DBinDir={binary_dir}", f"/DAssetDir={output}", root / "packaging/windows.iss")
    elif sys.platform == "darwin":
        mac_package(work)
    elif sys.platform == "linux":
        deb_package(work)
    else:
        raise RuntimeError(f"Unsupported platform: {sys.platform}")

for asset in output.iterdir():
    if asset.suffix == ".sha256":
        continue
    digest = hashlib.sha256(asset.read_bytes()).hexdigest()
    asset.with_name(asset.name + ".sha256").write_text(f"{digest}  {asset.name}\n", encoding="ascii")
