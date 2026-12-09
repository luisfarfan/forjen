"""Certifies, repository by repository, that FORJEN with the converted pack writes what Engineering's
harness-sync writes: same paths, same bytes, same modes, for skills, rules and commands.

Reads Engineering only (its planner, in memory: --plan semantics); writes only under OUT. Run with
python3 -I and PYTHONDONTWRITEBYTECODE=1. Usage: equivalence.py ENGINEERING FORJEN_BINARY FORJEN_HOME OUT
FORJEN_HOME must hold the converted pack (forjen pack add). Prints one JSON object per repository.
"""
from __future__ import annotations

import hashlib
import importlib.util
import json
import os
import subprocess
import sys
from pathlib import Path
from types import ModuleType

SCOPES = ('.claude/skills/', '.agents/skills/', '.claude/rules/', '.claude/commands/')
OWN = ('.claude/skills/forjen-', '.agents/skills/forjen-')
# What the converter normalizes (see the plan): the same text, rendered the same, nothing invisible.
NORMALIZED = ('skills/improve-animations/PLAN-TEMPLATE.md', 'skills/design-taste-frontend/scripts/start.mjs')

Files = dict[str, tuple[str, bool]]


def harness_sync(eng: str) -> ModuleType:
    sys.dont_write_bytecode = True
    sys.path.insert(0, os.path.join(eng, 'scripts'))
    spec = importlib.util.spec_from_file_location('harness_sync', os.path.join(eng, 'scripts', 'harness-sync.py'))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def scratch_repo(out: str, kind: str, name: str) -> Path:
    root = Path(out) / kind / name
    root.mkdir(parents=True, exist_ok=True)
    if not (root / '.git').exists():
        subprocess.run(['git', 'init', '-q', str(root)], check=True)
    return root


def digest(path: Path) -> tuple[str, bool]:
    return hashlib.sha256(path.read_bytes()).hexdigest(), os.access(path, os.X_OK)


def engineering(hs: ModuleType, out: str, name: str, tags: list[str]) -> tuple[Files, set[str]]:
    """What harness-sync plans for the repository; a linked skill is read through its link."""
    root, registry, files, linked = scratch_repo(out, 'eng', name), hs.Registry(), {}, set()
    for group, files_only in (('skills', False), ('rules', True)):
        plan = hs.Plan(registry, name, tags, root, group, files_only, set())
        for rel, (data, _, mode) in plan.files.items():
            if not rel.startswith(SCOPES):
                continue
            if not isinstance(data, hs.Link):
                files[rel] = (hashlib.sha256(data).hexdigest(), mode & 0o111 != 0)
                continue
            target = Path(bytes(data).decode())
            linked.add(rel)
            files.update({f'{rel}/{p.relative_to(target)}': digest(p) for p in hs.copied_files(target)})
    return files, linked


def forjen(binary: str, home: str, out: str, name: str, tags: list[str]) -> Files:
    """What `forjen init` writes with the pack and the repository's tags."""
    root = scratch_repo(out, 'forjen', name)
    (root / 'forjen.toml').write_text('schema = 1\n\n[harness]\npacks = ["core", "engineering"]\ntags = %s\n' % json.dumps(tags))
    ran = subprocess.run([binary, 'init', '--yes'], cwd=root, env=dict(os.environ, FORJEN_HOME=home), capture_output=True, text=True)
    if ran.returncode != 0:
        raise SystemExit(f'{name}: forjen init failed: {ran.stderr[-400:]}')
    found = [p for scope in SCOPES if (root / scope).is_dir() for p in sorted((root / scope).rglob('*'))]
    return {str(p.relative_to(root)): digest(p) for p in found if p.is_file() and not str(p.relative_to(root)).startswith(OWN)}


def rename(e: Files, f: Files, tags: list[str]) -> dict[str, str]:
    """A rule two folders share a file name with carries its folder's tag in the pack: the same file."""
    renamed = {}
    for path in [p for p in f if p.startswith('.claude/rules/') and p not in e]:
        stem, _, tag = path.removesuffix('.md').rpartition('-')
        if tag in tags and stem + '.md' in e:
            renamed[stem + '.md'] = path
            e[path] = e.pop(stem + '.md')
    return renamed


def compare(e: Files, f: Files, tags: list[str], linked: set[str]) -> dict:
    renamed = rename(e, f, tags)
    both = set(e) & set(f)
    content = sorted(p for p in both if e[p][0] != f[p][0])
    unexplained = [p for p in content if not p.endswith(NORMALIZED)]
    only_e, only_f = sorted(set(e) - set(f)), sorted(set(f) - set(e))
    mode = sorted(p for p in both if e[p][1] != f[p][1])
    return {'files': len(e), 'only_engineering': only_e, 'only_forjen': only_f,
            'normalized': [p for p in content if p not in unexplained], 'content_differs': unexplained,
            'mode_differs': mode, 'renamed': renamed,
            'linked_in_engineering': sorted(link for link in linked if any(k.startswith(link + '/') for k in e)),
            'equivalent': not (only_e or only_f or unexplained or mode)}


def main() -> None:
    eng, binary, home, out = sys.argv[1:5]
    hs = harness_sync(eng)
    # The repositories harness-sync distributes to: those of the catalog it does not exclude by tag.
    eligible = [(n, list(t)) for n, t in hs.Registry().catalog.items() if 'qa' not in t]
    report = {}
    for name, tags in eligible:
        e, linked = engineering(hs, out, name, tags)
        report[name] = compare(e, forjen(binary, home, out, name, tags), tags, linked)
    print(json.dumps(report, indent=1))


if __name__ == '__main__':
    main()
