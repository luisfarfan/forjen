# Harness: an organization's engineering knowledge, kept in one place

An organization's harness is a directory, usually its own repository, that says what the agents of every
repository read and which repositories get it. It reuses what FORJEN has: `fleet.toml` lists the
repositories, a pack holds the shared skills, rules and commands, and each repository's `forjen.toml`
stays its own policy. `harness.toml` names the organization.

1. **Create it.** `forjen harness init DIR --org NAME --dry-run` lists what would be written; `--yes`
   writes it. `--with github,gitlab,claude,codex,rein` adds opt-in files: CI that runs
   `forjen harness validate` without a secret, this skill, a REIN gate naming `forjen verify`. A file
   that is already there is kept and reported, never overwritten.
2. **Find the repositories.** `forjen harness discover ROOT` reads a workspace and runs nothing. Each
   repository gets an identity (`git:<root commit>`) that survives a rename, its technologies and its
   agent files, each in one class: `forjen-owned`, `portable`, `repo-specific`, `adapter` or
   `secret-bearing`. Only `portable` knowledge can move into the organization's pack.
3. **Conflicts are explicit.** Two clones of one project, or one skill name with different content,
   are conflicts with a stable id. Only a `[[resolution]]` in `harness.toml` decides one, written by a
   person.
4. **Namespaces.** With an organization active (`FORJEN_ORG`, the repository's `[harness] org`, or the
   harness root), its packs, approvals and lab data live under `$FORJEN_HOME/orgs/<org>/`. Another
   organization's are never read implicitly. Two sources that disagree are exit 126.
5. **Ownership.** `harness.lock` records the hash of each file FORJEN wrote and the template version.
   A file a person edited is theirs. `forjen rollback` here undoes the last change.

Read the plan before you apply it. Never silence a finding to get a pass: fix what it names.
