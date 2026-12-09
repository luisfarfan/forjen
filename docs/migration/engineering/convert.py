# Engineering's registry and folders -> one FORJEN pack, as docs/migration/engineering.md checks it.
# Reads Engineering only; writes only the output directory. Usage: convert.py ENGINEERING OUT [LEAVE,...]
# Prints a JSON report: what was converted, left, normalized (fences, byte-order marks) and declared.
import collections, json, os, shutil, sys, stat
eng, out = sys.argv[1], sys.argv[2]
SEEN = {}
LEAVE = set(sys.argv[3].split(',')) if len(sys.argv) > 3 and sys.argv[3] else set()
EXECUTABLES = []
NORMALIZED = []

def fences(path):
    """A zero-width space that keeps an inner fence from closing a fenced block: lengthen the outer fence
    instead (Markdown's own way), and drop the invisible character. Renders the same."""
    text = open(path, encoding='utf-8').read()
    if '\u200b```' not in text:
        return
    lines = text.split('\n'); opened = None; marked = False; pairs = []
    for i, line in enumerate(lines):
        if line.startswith('\u200b```'):
            lines[i] = line[1:]; marked = True; continue
        if line.startswith('```'):
            if opened is None: opened, marked = i, False
            elif line.strip() == '```':
                if marked: pairs.append((opened, i))
                opened = None
    for a, b in pairs:
        lines[a] = '`' + lines[a]; lines[b] = '`' + lines[b]
    open(path, 'w', encoding='utf-8').write('\n'.join(lines))
    NORMALIZED.append(path)

ESCAPED = []

def escapes(path):
    """A byte-order mark written as itself where code means it (a regular expression that strips one):
    its escape says the same and a reviewer can see it."""
    text = open(path, encoding='utf-8').read()
    fixed = text.replace('/^\ufeff/', '/^\\uFEFF/')
    if fixed != text:
        open(path, 'w', encoding='utf-8').write(fixed); ESCAPED.append(path)

def adopt(root, prefix):
    for dirpath, _, names in os.walk(root):
        for n in names:
            full = os.path.join(dirpath, n); rel = prefix + os.path.relpath(full, root)
            if n.endswith('.md'): fences(full)
            if n.endswith(('.js', '.mjs', '.cjs', '.ts')): escapes(full)
            if os.stat(full).st_mode & 0o111:
                head = open(full, 'rb').read(2)
                if head == b'#!': EXECUTABLES.append(rel)
caps = json.load(open(os.path.join(eng, 'policy/capabilities.json')))
shutil.rmtree(out, ignore_errors=True); os.makedirs(out)
def q(v): return json.dumps(v)
lines = ['name = "engineering"', 'version = "1.0.0"', 'license = "LicenseRef-private"', 'owner = "proxima-engineering"', '',
         '[budgets]', f'rules_bytes = {caps["budgets"]["rules_bytes_per_session"]}', f'description_chars = {caps["budgets"]["skill_description_chars_per_session"]}', '']
RULE_STEMS = collections.Counter(f.removesuffix('.md') for c in caps['capabilities'] if c['kind'] == 'rules' and os.path.isdir(os.path.join(eng, c['source'])) for f in os.listdir(os.path.join(eng, c['source'])) if f.endswith('.md'))
report = {'skills': 0, 'rules': 0, 'commands': 0, 'skipped_kinds': {}, 'not_found': []}
for c in sorted(caps['capabilities'], key=lambda c: c['status'] != 'active'):
    kind = c['kind']
    if kind not in ('skill', 'rules', 'command'):
        report['skipped_kinds'][kind] = report['skipped_kinds'].get(kind, 0) + 1; continue
    src = os.path.join(eng, c['source'])
    if kind == 'skill':
        name = c['name'].split('/')[-1]; group = 'skills'
        if name in SEEN:
            report.setdefault('same_name', []).append((c['id'], c['status'], SEEN[name])); continue
        SEEN[name] = c['status']
        if name in LEAVE:
            report.setdefault('left_with_installer', []).append(name); continue
        if c['status'] == 'retired':
            pass
        elif not os.path.isdir(src):
            if c['status'] != 'retired': report['not_found'].append(c['id'])
        elif os.path.exists(os.path.join(out, 'skills', name)):
            report.setdefault('same_name', []).append(c['id']); continue
        else:
            shutil.copytree(src, os.path.join(out, 'skills', name), ignore=shutil.ignore_patterns('__pycache__'))
            adopt(os.path.join(out, 'skills', name), f'skills/{name}/')
        report['skills'] += 1
    elif kind == 'rules':
        group = 'rules'
        files = sorted(f for f in os.listdir(src) if f.endswith('.md')) if os.path.isdir(src) else []
        if not files and c['status'] != 'retired': report['not_found'].append(c['id'])
        tag = os.path.basename(src.rstrip('/'))
        for f in files:
            stem = f.removesuffix('.md')
            name = stem if RULE_STEMS[stem] == 1 else f"{stem}-{tag.strip('_')}"
            os.makedirs(os.path.join(out, 'rules'), exist_ok=True); shutil.copy(os.path.join(src, f), os.path.join(out, 'rules', name + '.md'))
            e = [f'[rules.{name}]', f'status = {q(c["status"])}', f'consumers = {q(c["consumers"])}']
            if c.get('requires_tags'): e.append(f'requires = {q(c["requires_tags"])}')
            if c.get('excludes_tags'): e.append(f'excludes = {q(c["excludes_tags"])}')
            if c.get('owner'): e.append(f'owner = {q(c["owner"])}')
            lines.extend(e + [''])
            report['rules'] += 1
        continue
    else:
        group = 'commands'; name = os.path.basename(c['source']).removesuffix('.md')
        if os.path.isfile(src):
            os.makedirs(os.path.join(out, 'commands'), exist_ok=True); shutil.copy(src, os.path.join(out, 'commands', name + '.md'))
        report['commands'] += 1
    e = [f'[{group}.{name}]', f'status = {q(c["status"])}', f'consumers = {q(c["consumers"])}']
    if c.get('requires_tags'): e.append(f'requires = {q(c["requires_tags"])}')
    if c.get('excludes_tags'): e.append(f'excludes = {q(c["excludes_tags"])}')
    if c.get('owner'): e.append(f'owner = {q(c["owner"])}')
    if c.get('decision'): e.append(f'decision = {q(c["decision"])}')
    if c.get('origin'): e.append(f'origin = {q(c["origin"])}')
    users = [u.split(':', 1)[1].split('/')[-1] for u in c.get('used_by', []) if u.startswith('skill:')]
    if users and group == 'skills': e.append(f'used_by = {q(users)}')
    lines += e + ['']
if EXECUTABLES:
    lines.insert(4, f'executables = {q(sorted(EXECUTABLES))}')
open(os.path.join(out, 'pack.toml'), 'w').write('\n'.join(lines))
report['escaped'] = [os.path.relpath(p, out) for p in ESCAPED]; report['executables'] = sorted(EXECUTABLES); report['fences_lengthened'] = [os.path.relpath(p, out) for p in NORMALIZED]
print(json.dumps(report))
