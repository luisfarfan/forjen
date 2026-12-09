# Certifies, repository by repository, that FORJEN with the converted pack writes what Engineering's
# harness-sync writes: same paths, same bytes, same modes, for skills, rules and commands. Reads Engineering
# only (its planner, in memory: --plan semantics); writes only under OUT. Run with python3 -I and
# PYTHONDONTWRITEBYTECODE=1. Usage: equivalence.py ENGINEERING FORJEN_BINARY FORJEN_HOME OUT
# FORJEN_HOME must hold the converted pack (forjen pack add). Prints one JSON object per repository.
import hashlib, importlib.util, json, os, subprocess, sys
sys.dont_write_bytecode = True
ENG = sys.argv[1]
FORJEN, HOME, OUT = sys.argv[2], sys.argv[3], sys.argv[4]
sys.path.insert(0, os.path.join(ENG, 'scripts'))
spec = importlib.util.spec_from_file_location('harness_sync', os.path.join(ENG, 'scripts', 'harness-sync.py'))
hs = importlib.util.module_from_spec(spec); spec.loader.exec_module(hs)
from pathlib import Path
SCOPES = ('.claude/skills/', '.agents/skills/', '.claude/rules/', '.claude/commands/')
OWN = ('.claude/skills/forjen-', '.agents/skills/forjen-')


def scratch_repo(kind, name):
    root = Path(OUT) / kind / name
    root.mkdir(parents=True, exist_ok=True)
    if not (root / '.git').exists():
        subprocess.run(['git', 'init', '-q', str(root)], check=True)
    return root


def engineering(name, tags):
    root = scratch_repo('eng', name)
    registry = hs.Registry()
    files = {}
    for group, files_only in (('skills', False), ('rules', True)):
        plan = hs.Plan(registry, name, ','.join(tags).split(','), root, group, files_only, set())
        for rel, (data, source, mode) in plan.files.items():
            if not rel.startswith(SCOPES):
                continue
            if not isinstance(data, hs.Link):
                files[rel] = (hashlib.sha256(data).hexdigest(), mode & 0o111 != 0)
                continue
            # A linked skill: what an agent reads through the link is the source's files.
            target = Path(bytes(data).decode())
            LINKED.add(rel)
            for path in hs.copied_files(target):
                files[f'{rel}/{path.relative_to(target)}'] = (hashlib.sha256(path.read_bytes()).hexdigest(), os.access(path, os.X_OK))
    return files


LINKED = set()


def forjen(name, tags):
    root = scratch_repo('forjen', name)
    (root / 'forjen.toml').write_text('schema = 1\n\n[harness]\npacks = ["core", "engineering"]\ntags = %s\n' % json.dumps(tags))
    env = dict(os.environ, FORJEN_HOME=HOME)
    ran = subprocess.run([FORJEN, 'init', '--yes'], cwd=root, env=env, capture_output=True, text=True)
    if ran.returncode != 0:
        raise SystemExit(f'{name}: forjen init failed: {ran.stderr[-400:]}')
    files = {}
    for scope in SCOPES:
        for path in sorted((root / scope).rglob('*')) if (root / scope).is_dir() else []:
            rel = str(path.relative_to(root))
            if path.is_file() and not rel.startswith(OWN):
                files[rel] = (hashlib.sha256(path.read_bytes()).hexdigest(), os.access(path, os.X_OK))
    return files


# What the converter normalizes (see the plan): the same text, rendered the same, nothing invisible.
EXPECTED = {'normalized': ['skills/improve-animations/PLAN-TEMPLATE.md', 'skills/design-taste-frontend/scripts/start.mjs']}
# The repositories harness-sync distributes to: those of the catalog it does not exclude by tag.
ELIGIBLE = [(n, t) for n, t in hs.Registry().catalog.items() if 'qa' not in t]
report = {}
for name, tags in ELIGIBLE:
    tags = list(tags)
    e, f = engineering(name, tags), forjen(name, tags)
    # A rule two sets share a file name with is given the set's tag in the pack: the same file, renamed.
    renamed = {}
    for path in [p for p in f if p.startswith('.claude/rules/') and p not in e]:
        stem, _, tag = path.removesuffix('.md').rpartition('-')
        if tag in tags and stem + '.md' in e:
            renamed[stem + '.md'] = path
            e[path] = e.pop(stem + '.md')
    only_e = sorted(set(e) - set(f))
    only_f = sorted(set(f) - set(e))
    content = sorted(p for p in set(e) & set(f) if e[p][0] != f[p][0])
    mode = sorted(p for p in set(e) & set(f) if e[p][1] != f[p][1])
    unexplained = [p for p in content if not any(p.endswith(x) for x in EXPECTED['normalized'])]
    report[name] = {'files': len(e), 'only_engineering': only_e, 'only_forjen': only_f, 'normalized': [p for p in content if p not in unexplained],
                    'content_differs': unexplained, 'mode_differs': mode, 'renamed': renamed, 'linked_in_engineering': sorted(l for l in LINKED if any(k.startswith(l + '/') for k in e)),
                    'equivalent': not (only_e or only_f or unexplained or mode)}
print(json.dumps(report, indent=1))
