#!/usr/bin/env python3
"""Lightweight consistency checks for tracked Jian Markdown documentation.

Run from anywhere in the repository:

    python3 scripts/check-docs.py

Checks:
  * relative Markdown links resolve to existing repository paths;
  * fenced JSON code blocks parse, and document examples include required version;
  * cargo commands in Markdown reference existing packages/features;
  * active docs do not regress to removed renderer/feature names;
  * code fences are balanced.
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
import urllib.parse
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

HISTORICAL = {
    "crates/jian-core/tests/golden/motion/README.md",
}
HISTORICAL_SUFFIXES = ("/CHANGELOG.md",)

LEGACY_PATTERNS = [
    (r"\bjian-skia\b", "removed jian-skia crate reference"),
    (r"\bskia-safe\b", "removed skia-safe dependency reference"),
    (r"\bskia-bindings\b", "removed skia-bindings dependency reference"),
    (r"\bsoftbuffer\b", "removed softbuffer presenter reference"),
    (r"\bSkiaBackend\b", "removed SkiaBackend reference"),
    (r"\bwith_skia_measure\b", "removed with_skia_measure helper reference"),
    (r"CanvasKit-backed", "stale CanvasKit-backed host description"),
    (r"feat/jian-3d-modeling", "stale feature-branch instruction"),
    (r"version-0\.0\.1", "stale workspace version badge"),
]

LINK_RE = re.compile(r"!?\[[^\]]*\]\(([^)\n]+)\)")
SCHEME_RE = re.compile(r"^[A-Za-z][A-Za-z0-9+.-]*:")
COMMAND_RE = re.compile(
    r"cargo\s+(?:run|test|build|check|clippy|doc|install|ndk)\b([^\n]*)"
)
FEATURES_RE = re.compile(r"--features(?:=|\s+)([A-Za-z0-9_.,/\-]+)")
PACKAGE_RE = re.compile(r"(?:-p|--package)(?:=|\s+)([A-Za-z0-9_\-]+)")
INSTALL_VALUE_FLAGS = {
    "--path", "--git", "--branch", "--tag", "--rev", "--registry", "--root",
    "--target", "--version", "--index", "--profile",
}


def tracked_markdown() -> list[Path]:
    output = subprocess.check_output(
        ["git", "ls-files", "*.md"], cwd=ROOT, text=True
    )
    return [ROOT / line for line in output.splitlines() if line.strip()]


def load_packages() -> dict[str, set[str]]:
    raw = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
        cwd=ROOT,
        text=True,
    )
    metadata = json.loads(raw)
    return {
        package["name"]: set(package.get("features", {}))
        for package in metadata["packages"]
    }


def is_historical(rel: Path) -> bool:
    posix = rel.as_posix()
    return posix in HISTORICAL or any(posix.endswith(suffix) for suffix in HISTORICAL_SUFFIXES)


def parse_blocks(text: str, path: Path, errors: list[str]):
    lines = text.splitlines()
    blocks: list[tuple[str, str, int]] = []
    active: tuple[str, int, list[str]] | None = None
    outside_lines: list[tuple[int, str]] = []
    for number, line in enumerate(lines, start=1):
        stripped = line.lstrip()
        if stripped.startswith("```") or stripped.startswith("~~~"):
            marker = stripped[:3]
            if active is None:
                info = stripped[3:].strip().split()
                active = (info[0].lower() if info else "", number, [])
            else:
                lang, start, content = active
                blocks.append((lang, "\n".join(content), start))
                active = None
        elif active is not None:
            active[2].append(line)
        else:
            outside_lines.append((number, line))
    if active is not None:
        errors.append(f"{path}: unclosed code fence starting at line {active[1]}")
    return blocks, outside_lines


def check_links(rel: Path, outside_lines, errors: list[str]):
    for number, line in outside_lines:
        for match in LINK_RE.finditer(line):
            raw = match.group(1).strip()
            if not raw or raw.startswith("#") or SCHEME_RE.match(raw):
                continue
            target = raw.split()[0].strip("<>")
            if target.startswith("#") or SCHEME_RE.match(target):
                continue
            target = target.split("#", 1)[0].split("?", 1)[0]
            target = urllib.parse.unquote(target)
            if not target:
                continue
            resolved = (rel.parent / target).resolve()
            try:
                resolved.relative_to(ROOT.resolve())
            except ValueError:
                errors.append(
                    f"{rel}:{number}: relative link escapes repository: {raw}"
                )
                continue
            if not resolved.exists():
                errors.append(f"{rel}:{number}: broken relative link: {raw}")


def check_json_blocks(rel: Path, blocks, errors: list[str]):
    for lang, content, start in blocks:
        if lang != "json":
            continue
        try:
            value = json.loads(content)
        except json.JSONDecodeError as exc:
            errors.append(f"{rel}:{start}: invalid json code block: {exc}")
            continue
        if isinstance(value, dict) and ("children" in value or "pages" in value):
            version = value.get("version")
            if not isinstance(version, str) or not version.strip():
                errors.append(
                    f"{rel}:{start}: document example is missing required top-level 'version'"
                )


def logical_shell_lines(content: str) -> list[str]:
    joined: list[str] = []
    pending = ""
    for raw in content.splitlines():
        line = raw.rstrip()
        if pending:
            line = pending + " " + line.lstrip()
            pending = ""
        if line.endswith("\\"):
            pending = line[:-1].rstrip()
            continue
        joined.append(line)
    if pending:
        joined.append(pending)
    return joined


def install_package_name(tail: str) -> list[str]:
    tokens = tail.split()
    skip_next = False
    for token in tokens:
        if skip_next:
            skip_next = False
            continue
        if token in INSTALL_VALUE_FLAGS:
            skip_next = True
            continue
        if token.startswith("-"):
            continue
        return [token]
    return []


def check_commands(rel: Path, blocks, packages: dict[str, set[str]], errors: list[str]):
    for _lang, content, start in blocks:
        for offset, line in enumerate(logical_shell_lines(content)):
            for match in COMMAND_RE.finditer(line):
                command = match.group(0)
                tail = match.group(1)
                pkg_names = PACKAGE_RE.findall(tail)
                if not pkg_names and command.startswith("cargo install"):
                    pkg_names = install_package_name(tail)
                if not pkg_names:
                    continue
                feature_match = FEATURES_RE.search(tail)
                features = []
                if feature_match:
                    features = [
                        token
                        for token in re.split(r"[,\s]+", feature_match.group(1))
                        if token
                    ]
                for package in pkg_names:
                    if package not in packages:
                        errors.append(
                            f"{rel}:{start + offset}: cargo command references unknown package '{package}'"
                        )
                        continue
                    for feature in features:
                        if "/" in feature:
                            continue
                        if feature not in packages[package]:
                            errors.append(
                                f"{rel}:{start + offset}: package '{package}' has no feature '{feature}'"
                            )


def check_legacy(rel: Path, text: str, errors: list[str]):
    if is_historical(rel):
        return
    for pattern, description in LEGACY_PATTERNS:
        for match in re.finditer(pattern, text):
            line = text.count("\n", 0, match.start()) + 1
            errors.append(f"{rel}:{line}: {description}: '{match.group(0)}'")


def main() -> int:
    errors: list[str] = []
    files = tracked_markdown()
    packages = load_packages()
    for path in files:
        rel = path.relative_to(ROOT)
        text = path.read_text(encoding="utf-8")
        blocks, outside_lines = parse_blocks(text, rel, errors)
        check_links(rel, outside_lines, errors)
        check_json_blocks(rel, blocks, errors)
        check_commands(rel, blocks, packages, errors)
        check_legacy(rel, text, errors)

    runtime_doc = ROOT / "docs/runtime-support.md"
    if not runtime_doc.exists():
        errors.append("docs/runtime-support.md is missing")

    if errors:
        print("\n".join(errors), file=sys.stderr)
        print(f"docs check failed: {len(errors)} error(s)", file=sys.stderr)
        return 1
    print(
        f"docs check OK ({len(files)} tracked Markdown files, {len(packages)} packages)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
