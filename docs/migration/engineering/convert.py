"""Engineering's registry and folders -> one FORJEN pack, as docs/migration/engineering.md checks it.

Reads Engineering only; writes only the output directory. Usage: convert.py ENGINEERING OUT [LEAVE,...]
Prints a JSON report: what was converted, left, normalized (fences, byte-order marks) and declared.
"""
from __future__ import annotations

import collections
import json
import os
import shutil
import sys
from typing import Callable

ADAPTED = ('skill', 'rules', 'command')
CODE = ('.js', '.mjs', '.cjs', '.ts')


def lengthen_fences(text: str) -> str | None:
    """A zero-width space that keeps an inner fence from closing a fenced block: lengthen the outer fence
    instead (Markdown's own way), and drop the invisible character. Renders the same."""
    if '​```' not in text:
        return None
    lines = text.split('\n')
    opened: int | None = None
    marked = False
    pairs = []
    for i, line in enumerate(lines):
        if line.startswith('​```'):
            lines[i], marked = line[1:], True
        elif line.startswith('```') and opened is None:
            opened, marked = i, False
        elif line.strip() == '```' and opened is not None:
            if marked:
                pairs.append((opened, i))
            opened = None
    for a, b in pairs:
        lines[a], lines[b] = '`' + lines[a], '`' + lines[b]
    return '\n'.join(lines)


def escape_marks(text: str) -> str | None:
    """A byte-order mark written as itself where code means it (a regular expression that strips one):
    its escape says the same and a reviewer can see it."""
    fixed = text.replace('/^﻿/', '/^\\uFEFF/')
    return fixed if fixed != text else None


def rewrite(path: str, change: Callable[[str], str | None], done: list[str]) -> None:
    with open(path, encoding='utf-8') as f:
        fixed = change(f.read())
    if fixed is not None:
        with open(path, 'w', encoding='utf-8') as f:
            f.write(fixed)
        done.append(path)


def is_script(path: str) -> bool:
    if not os.stat(path).st_mode & 0o111:
        return False
    with open(path, 'rb') as f:
        return f.read(2) == b'#!'


class Converter:
    def __init__(self, eng: str, out: str, leave: set[str]) -> None:
        self.eng, self.out, self.leave = eng, out, leave
        with open(os.path.join(eng, 'policy/capabilities.json')) as f:
            self.caps = json.load(f)
        self.seen: dict[str, str] = {}
        self.executables: list[str] = []
        self.normalized: list[str] = []
        self.escaped: list[str] = []
        budgets = self.caps['budgets']
        self.lines = ['name = "engineering"', 'version = "1.0.0"', 'license = "LicenseRef-private"', 'owner = "proxima-engineering"', '',
                      '[budgets]', f'rules_bytes = {budgets["rules_bytes_per_session"]}',
                      f'description_chars = {budgets["skill_description_chars_per_session"]}', '']
        self.report: dict = {'skills': 0, 'rules': 0, 'commands': 0, 'skipped_kinds': {}, 'not_found': []}
        self.rule_stems = collections.Counter(stem for _, stem, _ in self.rule_files())

    def rule_files(self) -> list[tuple[dict, str, str]]:
        """Each rule file of each rules entry: the entry, the file's stem, its folder's tag."""
        found = []
        for c in self.caps['capabilities']:
            src = os.path.join(self.eng, c['source'])
            if c['kind'] == 'rules' and os.path.isdir(src):
                tag = os.path.basename(src.rstrip('/'))
                found += [(c, f.removesuffix('.md'), tag) for f in sorted(os.listdir(src)) if f.endswith('.md')]
        return found

    def adopt(self, root: str, prefix: str) -> None:
        for dirpath, _, names in os.walk(root):
            for name in names:
                full = os.path.join(dirpath, name)
                if name.endswith('.md'):
                    rewrite(full, lengthen_fences, self.normalized)
                if name.endswith(CODE):
                    rewrite(full, escape_marks, self.escaped)
                if is_script(full):
                    self.executables.append(prefix + os.path.relpath(full, root))

    def entry(self, group: str, name: str, c: dict) -> list[str]:
        e = [f'[{group}.{name}]', f'status = {json.dumps(c["status"])}', f'consumers = {json.dumps(c["consumers"])}']
        for field, key in (('requires_tags', 'requires'), ('excludes_tags', 'excludes'), ('owner', 'owner')):
            if c.get(field):
                e.append(f'{key} = {json.dumps(c[field])}')
        if group != 'rules':
            e += [f'{k} = {json.dumps(c[k])}' for k in ('decision', 'origin') if c.get(k)]
        users = [u.split(':', 1)[1].split('/')[-1] for u in c.get('used_by', []) if u.startswith('skill:')]
        if users and group == 'skills':
            e.append(f'used_by = {json.dumps(users)}')
        return e + ['']

    def skill(self, c: dict) -> None:
        name = c['name'].split('/')[-1]
        if name in self.seen:
            self.report.setdefault('same_name', []).append((c['id'], c['status'], self.seen[name]))
            return
        self.seen[name] = c['status']
        if name in self.leave:
            self.report.setdefault('left_with_installer', []).append(name)
            return
        src = os.path.join(self.eng, c['source'])
        if c['status'] != 'retired' and not os.path.isdir(src):
            self.report['not_found'].append(c['id'])
        elif c['status'] != 'retired':
            shutil.copytree(src, os.path.join(self.out, 'skills', name), ignore=shutil.ignore_patterns('__pycache__'))
            self.adopt(os.path.join(self.out, 'skills', name), f'skills/{name}/')
        self.report['skills'] += 1
        self.lines += self.entry('skills', name, c)

    def rules(self) -> None:
        for c, stem, tag in self.rule_files():
            name = stem if self.rule_stems[stem] == 1 else f"{stem}-{tag.strip('_')}"
            os.makedirs(os.path.join(self.out, 'rules'), exist_ok=True)
            shutil.copy(os.path.join(self.eng, c['source'], stem + '.md'), os.path.join(self.out, 'rules', name + '.md'))
            self.lines += self.entry('rules', name, c)
            self.report['rules'] += 1
        missing = [c['id'] for c in self.caps['capabilities'] if c['kind'] == 'rules' and c['status'] != 'retired'
                   and not os.path.isdir(os.path.join(self.eng, c['source']))]
        self.report['not_found'] += missing

    def command(self, c: dict) -> None:
        src = os.path.join(self.eng, c['source'])
        name = os.path.basename(c['source']).removesuffix('.md')
        if os.path.isfile(src):
            os.makedirs(os.path.join(self.out, 'commands'), exist_ok=True)
            shutil.copy(src, os.path.join(self.out, 'commands', name + '.md'))
        self.report['commands'] += 1
        self.lines += self.entry('commands', name, c)

    def relative(self, paths: list[str]) -> list[str]:
        return [os.path.relpath(p, self.out) for p in paths]

    def run(self) -> dict:
        shutil.rmtree(self.out, ignore_errors=True)
        os.makedirs(self.out)
        for c in sorted(self.caps['capabilities'], key=lambda c: c['status'] != 'active'):
            if c['kind'] not in ADAPTED:
                kinds = self.report['skipped_kinds']
                kinds[c['kind']] = kinds.get(c['kind'], 0) + 1
            elif c['kind'] == 'skill':
                self.skill(c)
            elif c['kind'] == 'command':
                self.command(c)
        self.rules()
        if self.executables:
            self.lines.insert(4, f'executables = {json.dumps(sorted(self.executables))}')
        with open(os.path.join(self.out, 'pack.toml'), 'w') as f:
            f.write('\n'.join(self.lines))
        self.report.update(escaped=self.relative(self.escaped), executables=sorted(self.executables),
                           fences_lengthened=self.relative(self.normalized))
        return self.report


def main() -> None:
    leave = set(sys.argv[3].split(',')) if len(sys.argv) > 3 and sys.argv[3] else set()
    print(json.dumps(Converter(sys.argv[1], sys.argv[2], leave).run()))


if __name__ == '__main__':
    main()
