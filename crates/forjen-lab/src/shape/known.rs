//! The words a shape may hold: programs in common use, the subcommands of those that have them, and the
//! words tasks are usually named with. A word that is not here is never kept, whatever it looks like: an
//! argument, a container, a directory and a word of a message look the same as a program or a subcommand.
//!
//! Only public tools belong here. A tool of one organization stays `(script)`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// Programs, by themselves. Those of [`SUBCOMMANDS`] need no entry here.
const PROGRAMS: &str = "
    ls cat head tail grep egrep fgrep rg ag ack find fd sed awk gawk wc pwd which whereis type tree sort uniq jq yq xq
    cut tr paste join comm cmp diff patch column fold fmt nl tac rev split strings less more bat file stat du df
    readlink realpath basename dirname touch mkdir rmdir mktemp cp mv rm ln chmod chown chgrp umask install dd truncate
    tee xargs seq shuf date cal sleep wait watch yes env printenv nproc uname hostname whoami id groups uptime tty stty
    ps pgrep pkill kill killall top htop lsof fuser nice nohup jobs bg fg disown trap ulimit time timeout gtimeout
    free vmstat iostat vm_stat sysctl memory_pressure dmesg journalctl systemctl service launchctl crontab caffeinate uuidgen unlink
    curl wget nc ncat telnet ping dig nslookup host whois traceroute ifconfig ip netstat ss ssh scp sftp rsync ssh-keygen
    ssh-add openssl gpg base64 md5 md5sum shasum sha1sum sha256sum cksum xxd od hexdump
    tar gzip gunzip zcat zip unzip bzip2 xz zstd 7z
    sh bash zsh fish dash eval alias hash history setopt shopt type command exec sudo su screen tmux script
    python python3 node deno ruby irb perl php lua java javac kotlin kotlinc scala swift swiftc rustc rustup gcc g++ clang clang++
    cc ld make cmake ninja meson bazel ghc runghc elixir erl Rscript julia tsx ts-node
    mise asdf nvm fnm volta pyenv rbenv direnv brew apt apt-get dnf yum apk pacman snap port pipx uvx npx bunx corepack conda
    pytest unittest tox nox jest vitest mocha ava karma playwright cypress nextest rspec phpunit ctest bats maestro k6 locust
    ruff black isort flake8 pylint mypy pyright eslint prettier biome oxlint stylelint tsc ngc clippy rustfmt gofmt golangci-lint
    shellcheck shfmt hadolint actionlint yamllint markdownlint semgrep gitleaks trivy bandit lefthook pre-commit rubocop ktlint
    swiftlint swiftformat checkstyle py_compile json.tool http.server venv
    vite webpack rollup esbuild parcel ng next nuxt astro storybook remix svelte-kit expo react-native fvm flutter dart orval
    openapi-generator protoc buf alembic flask django-admin uvicorn gunicorn celery prisma drizzle-kit typeorm rails rake bundle
    gem composer psql pg_dump pg_restore pg_isready createdb dropdb mysql mysqldump sqlite3 redis-cli mongosh mongodump
    podman buildah skopeo docker-compose colima orb kind minikube helm kustomize k9s skaffold ansible ansible-playbook packer
    vagrant aws gcloud gsutil bq az doctl flyctl heroku vercel netlify wrangler firebase supabase pulumi cdk sam serverless
    mkcert caddy nginx apachectl lighthouse
    ffmpeg ffprobe convert magick identify sips cwebp pdftotext pdftoppm qpdf pandoc exiftool
    xcodebuild xcrun simctl xcodegen pod fastlane adb emulator gradle mvn codesign plutil defaults open osascript pmset mdfind
    screencapture security diskutil hdiutil sw_vers pbcopy pbpaste xdg-open
    code vim nvim vi nano emacs glab hg svn act claude codex gemini ollama rein openspec bd
";

/// Programs whose first words choose what they do, and those words. An entry of two words is a group and
/// what is asked of it (`worktree add`); its first word alone stands too.
const SUBCOMMANDS: &[(&str, &str)] = &[
    (
        "git",
        "add, am, annotate, apply, archive, bisect, blame, branch, bundle, cat-file, check-ignore, check-ref-format, checkout, \
         cherry, cherry-pick, clean, clone, commit, commit-tree, config, count-objects, describe, diff, diff-index, diff-tree, \
         fetch, for-each-ref, format-patch, fsck, gc, grep, hash-object, help, init, log, ls-files, ls-remote, ls-tree, \
         maintenance, merge, merge-base, merge-tree, mv, name-rev, notes, patch-id, prune, pull, push, range-diff, read-tree, \
         rebase, reflog, remote, remote add, remote get-url, remote prune, remote remove, remote set-url, remote show, repack, replace, rerere, \
         reset, restore, rev-list, rev-parse, revert, rm, shortlog, show, show-ref, sparse-checkout, stash, stash apply, \
         stash clear, stash create, stash drop, stash list, stash pop, stash push, stash show, stash store, status, submodule, \
         submodule add, submodule status, submodule update, switch, symbolic-ref, tag, update-index, update-ref, var, \
         verify-commit, version, worktree, worktree add, worktree list, worktree lock, worktree move, worktree prune, \
         worktree remove, worktree repair, worktree unlock, write-tree",
    ),
    (
        "gh",
        "api, auth, auth login, auth logout, auth refresh, auth status, auth token, browse, cache, cache delete, cache list, \
         config, extension, gist, gist create, gist view, issue, issue close, issue comment, issue create, issue edit, \
         issue list, issue reopen, issue view, label, label create, label list, pr, pr checkout, pr checks, pr close, \
         pr comment, pr create, pr diff, pr edit, pr list, pr merge, pr ready, pr reopen, pr review, pr status, pr view, \
         project, release, release create, release delete, release download, release edit, release list, release upload, \
         release view, repo, repo archive, repo clone, repo create, repo edit, repo fork, repo list, repo sync, repo view, \
         ruleset, run, run cancel, run delete, run download, run list, run rerun, run view, run watch, search, search code, \
         search commits, search issues, search prs, search repos, secret, secret delete, secret list, secret set, status, \
         variable, variable delete, variable get, variable list, variable set, workflow, workflow disable, workflow enable, \
         workflow list, workflow run, workflow view",
    ),
    (
        "docker",
        "attach, build, builder, builder prune, buildx, buildx bake, buildx build, buildx ls, commit, compose, compose build, \
         compose config, compose cp, compose create, compose down, compose events, compose exec, compose images, compose kill, \
         compose logs, compose ls, compose pause, compose ps, compose pull, compose push, compose restart, compose rm, \
         compose run, compose start, compose stop, compose top, compose up, compose version, compose watch, container, \
         container inspect, container ls, container prune, container rm, context, context ls, context use, cp, create, diff, \
         events, exec, export, history, image, image inspect, image ls, image prune, image rm, images, import, info, inspect, \
         kill, load, login, logout, logs, manifest, network, network connect, network create, network disconnect, \
         network inspect, network ls, network prune, network rm, pause, port, ps, pull, push, rename, restart, rm, rmi, run, \
         save, start, stats, stop, system, system df, system info, system prune, tag, top, unpause, update, version, volume, \
         volume create, volume inspect, volume ls, volume prune, volume rm, wait",
    ),
    (
        "cargo",
        "add, audit, bench, build, check, clean, clippy, deny, doc, fetch, fix, fmt, generate-lockfile, info, init, install, \
         llvm-cov, metadata, miri, new, nextest, package, publish, remove, run, rustc, search, test, tree, uninstall, update, vendor, \
         version",
    ),
    (
        "uv",
        "add, build, cache, export, init, lock, pip, pip check, pip compile, pip freeze, pip install, pip list, pip show, \
         pip sync, pip uninstall, publish, python, python dir, python find, python install, python list, remove, run, self, \
         sync, tool, tool install, tool list, tool run, tool uninstall, tree, venv, version",
    ),
    ("poetry", "add, build, check, config, env, export, init, install, lock, publish, remove, run, shell, show, sync, update"),
    ("pip", "cache, check, config, download, freeze, index, install, list, show, uninstall, wheel"),
    ("pip3", "cache, check, config, download, freeze, index, install, list, show, uninstall, wheel"),
    ("go", "build, clean, doc, env, fmt, generate, get, install, list, mod, run, test, tool, version, vet, work"),
    (
        "kubectl",
        "annotate, apply, attach, auth, config, cp, create, debug, delete, describe, diff, drain, edit, exec, explain, expose, \
         get, label, logs, patch, port-forward, proxy, replace, rollout, run, scale, set, top, version, wait",
    ),
    (
        "terraform",
        "apply, console, destroy, fmt, force-unlock, get, graph, import, init, output, plan, providers, refresh, show, state, \
         taint, test, untaint, validate, version, workspace",
    ),
    ("dotnet", "add, build, clean, format, new, nuget, pack, publish, remove, restore, run, sln, test, tool, watch"),
    (
        "forjen",
        "backtest, certified, check, doctor, engine, engine maintain, engine operate, engine pause, engine profiles, \
         engine reconcile, engine reservations, engine resume, engine schedule, engine snapshot, engine status, explain, \
         fleet, fleet apply, fleet status, guide, harness, harness checkouts, harness discover, harness import, harness \
         init, harness inventory, harness plan, harness resolve, harness status, harness update, harness validate, init, \
         lab, lab analyze, lab bottlenecks, lab evaluate, lab experiment, lab experiments, lab export, lab extend, lab \
         flow, lab import, lab ingest, lab live, lab observe, lab opportunities, lab perf, lab proposals, lab propose, \
         lab publish, lab review, lab snapshot, lab suite, lab velocity, measure, mutate, pack, pack add, pack history, \
         pack lint, pack list, pack rollback, pack save, pack show, pipeline, pipeline discover, resource, resource list, \
         resource register, resource release, resource tempdir, rollback, run, runs, runs cancel, runs current, runs \
         explain, runs export, runs import, runs list, runs logs, runs observe, runs prune, runs show, runs sync, schema, \
         self, self check, self rollback, self update, tools, tools check, trust, uninstall, update, verify",
    ),
];

/// Programs that run what a repository names (`pnpm run test:unit`, `make lint`), and their own subcommands.
/// A task's name is kept only when each of its words is one of [`TASKS`].
const TASK_RUNNERS: &[(&str, &str)] = &[
    ("npm", PACKAGES),
    ("pnpm", PACKAGES),
    ("yarn", PACKAGES),
    ("bun", PACKAGES),
    ("make", ""),
    ("just", ""),
    ("nx", "affected, graph, reset, run, run-many"),
    ("turbo", "prune, run"),
    ("mvn", ""),
    ("gradle", ""),
    ("./gradlew", ""),
    ("./mvnw", ""),
];

const PACKAGES: &str = "add, audit, cache, ci, config, create, dedupe, dlx, exec, fetch, i, import, info, init, install, link, \
     list, login, ls, outdated, pack, patch, prune, publish, rebuild, remove, root, run, store, test, uninstall, unlink, update, \
     upgrade, version, view, why, x";

/// Options that take the next word, where a subcommand may still follow. The same letter is another option
/// elsewhere: `-w` names a workspace to npm and takes nothing in pnpm.
const VALUES: &[(&str, &str)] = &[
    ("git", "-C -c --git-dir --work-tree --namespace --exec-path"),
    ("gh", "-R --repo"),
    ("docker", "-H --host -c --context --config -l --log-level -f --file -p --project-name --project-directory --profile --env-file"),
    ("kubectl", "-n --namespace --context --cluster --kubeconfig --user -s --server"),
    ("cargo", "-C -Z --config --manifest-path --color"),
    ("go", "-C"),
    ("uv", "--directory --project --config-file --color"),
    ("poetry", "-C --directory -P --project"),
    ("npm", "-w --workspace --prefix -C"),
    ("pnpm", "-C --dir -F --filter"),
    ("yarn", "--cwd"),
    ("bun", "--cwd --filter -F"),
    ("make", "-C --directory -f --file"),
    ("just", "-f --justfile -d --working-directory"),
    ("turbo", "-F --filter --cwd"),
    ("mvn", "-f --file -pl --projects"),
    ("gradle", "-p --project-dir"),
    ("./gradlew", "-p --project-dir"),
    ("./mvnw", "-f --file -pl --projects"),
    ("forjen", "--remote"),
];

/// What tasks are named after, anywhere.
const TASKS: &str = "
    a11y all analyze api architecture assets audit backend bench benchmark browser build bundle check ci clean client codegen
    compile component contract contracts coverage cov cy cypress db deploy dev development diff docker docs down drift e2e eslint
    fast fix fmt format frontend full gen generate headless hooks i18n image install integration jest lint local lock mypy
    migrate migration migrations mobile mock package playwright postgres prepare preview prettier prod production publish pyright
    pytest quick reset release report ruff schema seed serve server setup size smoke staging start static stop storybook stylelint
    sync test tests ts tsc type typecheck types typings unit up update validate verify version visual vitest watch web
";

fn words(text: &'static str) -> BTreeSet<&'static str> {
    text.split_whitespace().collect()
}

static PROGRAM: LazyLock<BTreeSet<&str>> = LazyLock::new(|| {
    let with_words = SUBCOMMANDS.iter().chain(TASK_RUNNERS).map(|(name, _)| *name);
    words(PROGRAMS).into_iter().chain(with_words).collect()
});
static ASKED: LazyLock<BTreeMap<&str, BTreeSet<&str>>> = LazyLock::new(|| {
    let entries = |list: &'static str| list.split(',').map(str::trim).filter(|entry| !entry.is_empty()).collect();
    SUBCOMMANDS.iter().chain(TASK_RUNNERS).map(|(name, list)| (*name, entries(list))).collect()
});
static TASK: LazyLock<BTreeSet<&str>> = LazyLock::new(|| words(TASKS));

pub(super) fn program(word: &str) -> bool {
    PROGRAM.contains(word)
}

/// Whether a word is a subcommand of the program's own, not a task a repository names.
pub(super) fn subcommand(program: &str, word: &str) -> bool {
    ASKED.get(program).is_some_and(|asked| asked.contains(word))
}

pub(super) fn takes_a_value(program: &str, option: &str) -> bool {
    VALUES.iter().any(|(name, options)| *name == program && options.split(' ').any(|one| one == option))
}

/// Whether a word may follow what a shape already holds (the program, then a first word).
pub(super) fn follows(shape: &[&str], word: &str) -> bool {
    let runs_tasks = TASK_RUNNERS.iter().any(|(name, _)| *name == shape[0]);
    let task = || runs_tasks && word.split([':', '-', '_', '.']).all(|part| TASK.contains(part));
    let Some(asked) = ASKED.get(shape[0]) else { return false };
    match shape {
        [_] => asked.contains(word) || task(),
        [_, "run"] if runs_tasks => task(),
        [_, group] => asked.contains(format!("{group} {word}").as_str()),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_of_subcommands_stands_by_itself_too() {
        for (name, asked) in ASKED.iter() {
            for (group, _) in asked.iter().filter_map(|entry| entry.split_once(' ')) {
                assert!(asked.contains(group), "{name} {group}");
            }
        }
    }
}
