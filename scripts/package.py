"""只从清单打包；检查时不打印敏感内容。"""
import argparse
import hashlib
import io
import json
import re
import stat
import zipfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[1]
DOCS = [
    "README.md", "PRIVACY.md", "SECURITY.md", "LICENSE", "LICENSE-OPTIONS.md",
    "CHANGELOG.md", "docs/catalog.md", "docs/tui.md", "docs/TESTING.md", "config.example.env",
    "DEPENDENCIES.txt", "docs/extensions.md", "docs/harness.md", "scripts/snapshot.py", "scripts/connect.ps1",
]
RULES = {
    "home": rb"(?i)(?:[a-z]:[\\/]+users[\\/]+(?!public[\\/])[^\\/ \x00\r\n]+[\\/]|[/]home/[^/ \r\n\x00]+/|[/]Users/[^/ \r\n\x00]+/)",
    "private-key": rb"-----BEGIN (?:OPENSSH|RSA|EC|DSA|ENCRYPTED) PRIVATE KEY-----",
    "access-token": rb"(?:ghp_|github_pat_|sk-proj-)[A-Za-z0-9_-]{22,}",
    "private-drive": rb"(?i)(?:[a-z]:[\\/]+project[\\/]|/mnt/[a-z]/project/)",
    "canary": rb"OLY_PRIVATE_[0-9a-f]{24}",
}


def audit(name, data):
    for rule, pattern in RULES.items():
        if re.search(pattern, data) or re.search(pattern, data.replace(b"\0", b"")):
            raise SystemExit(f"{name}: {rule}")
    if zipfile.is_zipfile(io.BytesIO(data)):
        raise SystemExit(f"{name}: nested archive")


def manifest():
    names = (ROOT / "SOURCE-MANIFEST.txt").read_text(encoding="utf8").splitlines()
    if len(names) != len(set(names)):
        raise SystemExit("duplicate manifest entries")
    for name in names:
        part = PurePosixPath(name)
        path = ROOT / name
        if (part.is_absolute() or ".." in part.parts or "\\" in name or ":" in name
                or path.is_symlink() or path.resolve() != path or not path.is_file()
                or (path.suffix.lower() not in {".rs", ".toml", ".lock", ".md", ".sql", ".py",
                                                 ".txt", ".yml", ".env", ".sh", ".ps1", ""}
                    and name not in {"assets/olympus.ico", "assets/olympus.png", "assets/olympus.rc",
                                     "assets/fluent.bmp", "assets/TT2020StyleE-Regular.ttf"})
                or (path.suffix == ".env" and name != "config.example.env")):
            raise SystemExit(f"{name}: invalid entry")
        audit(name, path.read_bytes())
    return names


def pack(binary, out, target):
    source = manifest()
    if not set(DOCS) <= set(source):
        raise SystemExit("documentation missing from manifest")
    binary_name = "Olympus.exe" if target == "windows-x64" else "olympus"
    out.mkdir(parents=True, exist_ok=True)
    match = re.search(r'(?m)^version = "([0-9]+\.[0-9]+\.[0-9]+(?:-rc\.[0-9]+)?)"$', (ROOT / "Cargo.toml").read_text(encoding="utf8"))
    if not match:
        raise SystemExit("invalid package version")
    version = f"Olympus-{match[1]}-{target}"
    entries = {n: (ROOT / n).read_bytes() for n in DOCS}
    icon = "assets/olympus.ico" if target == "windows-x64" else "assets/olympus.png"
    if icon not in source:
        raise SystemExit("missing icon in source manifest")
    entries[Path(icon).name] = (ROOT / icon).read_bytes()
    entries[binary_name] = binary.read_bytes()
    signature = b"MZ" if target == "windows-x64" else b"\x7fELF\x02"
    if not entries[binary_name].startswith(signature) or match[1].encode() not in entries[binary_name]:
        raise SystemExit("binary target or version mismatch")
    if target == "windows-x64":
        for name in ("TT2020-OFL.txt", "Fluent-MIT.txt"):
            if "assets/" + name not in source:
                raise SystemExit("missing license in source manifest")
            entries["assets/" + name] = (ROOT / "assets" / name).read_bytes()
        for name in ("TT2020StyleE-Regular.ttf", "fluent.bmp"):
            if ("assets/" + name not in source
                    or (ROOT / "assets" / name).read_bytes() not in entries[binary_name]):
                raise SystemExit(f"{name}: missing embedded resource")
    for name, data in entries.items():
        audit(name, data)
    archive = out / (version + ".zip")
    with zipfile.ZipFile(archive, "w") as z:
        for name, data in entries.items():
            item = zipfile.ZipInfo(version + "/" + name)
            item.create_system = 3
            mode = 0o755 if name == binary_name else 0o644
            item.external_attr = (stat.S_IFREG | mode) << 16
            z.writestr(item, data, compress_type=zipfile.ZIP_DEFLATED)
    with zipfile.ZipFile(archive) as z:
        expected = [version + "/" + x for x in entries]
        if z.namelist() != expected or z.testzip() is not None:
            raise SystemExit("package mismatch")
        for name in expected:
            data = z.read(name)
            audit(name, data)
            if data != entries[name.split("/", 1)[1]]:
                raise SystemExit(f"{name}: content mismatch")
    checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
    (out / (archive.name + ".sha256")).write_text(checksum + "  " + archive.name + "\n", encoding="ascii")
    print(json.dumps({"package": archive.name, "sha256": checksum, "source_files": len(source)}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("platform", choices=["windows-x64", "linux-x64"])
    args = parser.parse_args()
    pack(args.binary, args.out, args.platform)

