//! The simple commands of a shell text, split the way the shell splits them: quotes and escapes keep
//! their text together, comments and here-document bodies are not commands, `$(…)` and backquotes are
//! commands of their own, `sh -c '…'` is read through, and a case arm's pattern (`web)`) is not a
//! command. This is a reader, not an interpreter: nothing is expanded or run. A word that holds an
//! expansion keeps its `$` (`$engine`, `$(…)`), so a program known only when the text runs is never
//! mistaken for a name.

/// The most nested substitutions and `sh -c` bodies read; deeper text is left unread.
const MAX_DEPTH: usize = 8;

/// Every simple command of `text`, in the order the shell would start them, each as its words with
/// quotes removed.
pub fn commands(text: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    read(&text.chars().collect::<Vec<_>>(), 0, &mut out);
    out
}

struct Reader<'a> {
    chars: &'a [char],
    at: usize,
    depth: usize,
    word: String,
    in_word: bool,
    command: Vec<String>,
    /// Open subshells and groups: a `)` with none open ends a case pattern.
    parens: usize,
    /// Here-documents opened on this line, whose bodies follow it.
    heredocs: Vec<String>,
}

fn read(chars: &[char], depth: usize, out: &mut Vec<Vec<String>>) {
    if depth > MAX_DEPTH {
        return;
    }
    let mut r = Reader { chars, at: 0, depth, word: String::new(), in_word: false, command: Vec::new(), parens: 0, heredocs: Vec::new() };
    while let Some(c) = r.peek(0) {
        match c {
            '\\' => r.escape(),
            '\'' => r.single_quoted(),
            '"' => r.double_quoted(out),
            '`' => r.backquoted(out),
            '$' => r.dollar(out),
            '<' | '>' => r.redirection(out),
            _ if r.separator(c, out) => r.at += 1,
            _ => r.push(c),
        }
    }
    r.end_command(out);
}

impl Reader<'_> {
    /// A character that ends a word or a command (a comment is skipped whole). False for any other.
    fn separator(&mut self, c: char, out: &mut Vec<Vec<String>>) -> bool {
        match c {
            '#' if !self.in_word => {
                self.skip_comment();
                self.at -= 1;
            }
            ' ' | '\t' | '\r' => self.end_word(),
            '\n' => {
                self.end_command(out);
                self.at += 1;
                self.skip_heredoc_bodies();
                self.at -= 1;
            }
            ';' | '&' | '|' => self.end_command(out),
            '(' if !self.in_word => {
                self.end_command(out);
                self.parens += 1;
            }
            ')' => self.close_paren(out),
            _ => return false,
        }
        true
    }

    fn close_paren(&mut self, out: &mut Vec<Vec<String>>) {
        self.end_word();
        if self.parens > 0 {
            self.parens -= 1;
            self.end_command(out);
        } else {
            // `web)` of a case arm: a pattern, not a command.
            self.command.clear();
        }
    }

    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    fn push(&mut self, c: char) {
        self.word.push(c);
        self.in_word = true;
        self.at += 1;
    }

    fn end_word(&mut self) {
        if self.in_word {
            self.command.push(std::mem::take(&mut self.word));
            self.in_word = false;
        }
    }

    fn end_command(&mut self, out: &mut Vec<Vec<String>>) {
        self.end_word();
        let words = std::mem::take(&mut self.command);
        if !words.is_empty() {
            through_shell(words, self.depth, out);
        }
    }

    fn escape(&mut self) {
        match self.peek(1) {
            Some('\n') => self.at += 2,
            Some(next) => {
                self.word.push(next);
                self.in_word = true;
                self.at += 2;
            }
            None => self.at += 1,
        }
    }

    fn single_quoted(&mut self) {
        self.at += 1;
        self.in_word = true;
        while let Some(c) = self.peek(0) {
            self.at += 1;
            if c == '\'' {
                return;
            }
            self.word.push(c);
        }
    }

    fn double_quoted(&mut self, out: &mut Vec<Vec<String>>) {
        self.at += 1;
        self.in_word = true;
        while let Some(c) = self.peek(0) {
            match c {
                '"' => {
                    self.at += 1;
                    return;
                }
                '\\' if matches!(self.peek(1), Some('"' | '\\' | '$' | '`' | '\n')) => {
                    if self.peek(1) != Some('\n') {
                        self.word.push(self.chars[self.at + 1]);
                    }
                    self.at += 2;
                }
                '$' => self.dollar(out),
                '`' => self.backquoted(out),
                _ => {
                    self.word.push(c);
                    self.at += 1;
                }
            }
        }
    }

    /// `$(…)` is read as commands; `$((…))`, `${…}` and `$name` stay in the word, marked by `$`.
    fn dollar(&mut self, out: &mut Vec<Vec<String>>) {
        self.in_word = true;
        match (self.peek(1), self.peek(2)) {
            (Some('('), Some('(')) => {
                let end = closing(self.chars, self.at + 1, '(', ')');
                self.word.push_str("$((…))");
                self.at = end;
            }
            (Some('('), _) => {
                let end = closing(self.chars, self.at + 1, '(', ')');
                let inner = &self.chars[(self.at + 2).min(end)..inner_end(self.chars, end, ')').max(self.at + 2)];
                read(inner, self.depth + 1, out);
                self.word.push_str("$(…)");
                self.at = end;
            }
            (Some('{'), _) => {
                let end = closing(self.chars, self.at + 1, '{', '}');
                // `${X:-$(git rev-parse …)}`: the default is a command too.
                let inner: String = self.chars[(self.at + 2).min(end)..inner_end(self.chars, end, '}').max(self.at + 2)].iter().collect();
                if let Some(at) = inner.find(":-").or_else(|| inner.find(":=")).or_else(|| inner.find(":+")) {
                    substitutions(&inner[at + 2..], self.depth + 1, out);
                }
                self.word.push_str("${…}");
                self.at = end;
            }
            _ => {
                self.word.push('$');
                self.at += 1;
            }
        }
    }

    fn backquoted(&mut self, out: &mut Vec<Vec<String>>) {
        let start = self.at + 1;
        let mut end = start;
        while end < self.chars.len() && self.chars[end] != '`' {
            end += if self.chars[end] == '\\' { 2 } else { 1 };
        }
        let end = end.min(self.chars.len());
        read(&self.chars[start..end], self.depth + 1, out);
        self.word.push_str("$(…)");
        self.in_word = true;
        self.at = (end + 1).min(self.chars.len());
    }

    fn skip_comment(&mut self) {
        while self.peek(0).is_some_and(|c| c != '\n') {
            self.at += 1;
        }
    }

    /// `>file`, `2>&1`, `<in`, `<<EOF`: the operator and its target are not words of the command; a
    /// here-document's body is skipped after its line.
    fn redirection(&mut self, out: &mut Vec<Vec<String>>) {
        if self.in_word && self.word.chars().all(|c| c.is_ascii_digit()) {
            self.word.clear();
            self.in_word = false;
        }
        self.end_word();
        let heredoc = self.peek(0) == Some('<') && self.peek(1) == Some('<') && self.peek(2) != Some('<');
        while self.peek(0).is_some_and(|c| matches!(c, '<' | '>' | '&' | '-' | '|' | ' ' | '\t')) {
            self.at += 1;
        }
        let target = self.target(out);
        if heredoc && !target.is_empty() {
            self.heredocs.push(target);
        }
    }

    /// The word a redirection names, quotes included; the reader moves past it.
    fn target(&mut self, out: &mut Vec<Vec<String>>) -> String {
        let mut target = Reader { chars: self.chars, at: self.at, depth: self.depth, ..Reader::empty(self.chars) };
        while let Some(c) = target.peek(0) {
            match c {
                '\'' => target.single_quoted(),
                '"' => target.double_quoted(out),
                '$' => target.dollar(out),
                '\\' => target.escape(),
                c if c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')' | '<' | '>') => break,
                _ => target.push(c),
            }
        }
        self.at = target.at;
        target.word
    }

    fn skip_heredoc_bodies(&mut self) {
        for word in std::mem::take(&mut self.heredocs) {
            loop {
                let start = self.at;
                while self.peek(0).is_some_and(|c| c != '\n') {
                    self.at += 1;
                }
                let line: String = self.chars[start..self.at].iter().collect();
                if self.peek(0).is_some() {
                    self.at += 1;
                }
                if line.trim() == word || self.at >= self.chars.len() {
                    break;
                }
            }
        }
    }

    fn empty(chars: &[char]) -> Reader<'_> {
        Reader { chars, at: 0, depth: 0, word: String::new(), in_word: false, command: Vec::new(), parens: 0, heredocs: Vec::new() }
    }
}

/// Only the command substitutions of a text that is a value, not a command.
fn substitutions(text: &str, depth: usize, out: &mut Vec<Vec<String>>) {
    let chars: Vec<char> = text.chars().collect();
    let mut at = 0;
    while at < chars.len() {
        if chars[at] == '$' && chars.get(at + 1) == Some(&'(') && chars.get(at + 2) != Some(&'(') {
            let end = closing(&chars, at + 1, '(', ')');
            read(&chars[(at + 2).min(end)..end.saturating_sub(1).max(at + 2)], depth, out);
            at = end;
        } else {
            at += 1;
        }
    }
}

/// The index just after the bracket that closes the one at `open`, quotes respected; the end of the text
/// when it is never closed.
/// Where the text inside ends: before its closing character, or at the end of an unterminated one.
fn inner_end(chars: &[char], end: usize, right: char) -> usize {
    if end > 0 && chars.get(end - 1) == Some(&right) { end - 1 } else { end }
}

fn closing(chars: &[char], open: usize, left: char, right: char) -> usize {
    let (mut depth, mut at, mut quote) = (0usize, open, None::<char>);
    while at < chars.len() {
        let c = chars[at];
        match quote {
            Some(q) if c == q => quote = None,
            Some('"') if c == '\\' => at += 1,
            Some(_) => {}
            None if c == '\\' => at += 1,
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == left => depth += 1,
            None if c == right => {
                depth -= 1;
                if depth == 0 {
                    return at + 1;
                }
            }
            None => {}
        }
        at += 1;
    }
    chars.len()
}

/// Launchers that start the command after their own words: `sh -c '<text>'` is the commands of its text.
fn through_shell(words: Vec<String>, depth: usize, out: &mut Vec<Vec<String>>) {
    let start = words.iter().position(|w| !(w.contains('=') && !w.starts_with('-') && !w.starts_with('$')) && w != "exec").unwrap_or(words.len());
    let program = words.get(start).map(|w| w.rsplit('/').next().unwrap_or(w));
    let flag = |w: &String| w == "-c" || (w.starts_with('-') && !w.starts_with("--") && w.ends_with('c'));
    let shell = matches!(program, Some("sh" | "bash" | "zsh" | "dash"));
    // `-c` counts among the shell's own options, before its first operand (`bash run.sh -c x` runs a script).
    let options = words.get(start + 1..).unwrap_or_default().iter().take_while(|w| w.starts_with('-'));
    match options.clone().position(flag).filter(|_| shell).and_then(|at| words.get(start + 1 + at + 1)) {
        Some(body) => read(&body.chars().collect::<Vec<_>>(), depth + 1, out),
        None => out.push(words),
    }
}

#[cfg(test)]
mod tests {
    use super::commands;

    fn firsts(text: &str) -> Vec<String> {
        commands(text).into_iter().map(|w| w[0].clone()).collect()
    }

    #[test]
    fn a_script_s_own_c_flag_is_not_a_shell_body_and_an_open_substitution_keeps_its_text() {
        assert_eq!(commands("bash run.sh -c config"), [["bash", "run.sh", "-c", "config"]]);
        assert_eq!(commands("bash -euc 'make x'"), [["make", "x"]]);
        assert_eq!(commands("echo $(unterminated"), [vec!["unterminated"], vec!["echo", "$(…)"]]);
    }

    #[test]
    fn quotes_keep_operators_inside_one_word() {
        assert_eq!(firsts("grep -E 'AwsSolutions-|Error' || echo 'none; really'"), ["grep", "echo"]);
        assert_eq!(commands("pnpm run \"/^(format:check|lint)$/\"")[0], ["pnpm", "run", "/^(format:check|lint)$/"]);
        assert_eq!(firsts("python3 -c 'import socket; s = socket.socket(); print(s)'"), ["python3"]);
        assert_eq!(firsts("echo \"a && b | c\"; true"), ["echo", "true"]);
    }

    #[test]
    fn substitutions_are_commands_and_their_values_stay_marked() {
        assert_eq!(
            firsts("for i in $(seq 1 60); do docker exec x pg_isready && break; sleep 1; done"),
            ["seq", "for", "do", "break", "sleep", "done"]
        );
        let all = commands("engine=\"${ENGINE:-$(git rev-parse --git-common-dir)/x.py}\"\nexec python3 \"$engine\" run");
        assert_eq!(all[0][0], "git");
        assert_eq!(all[1][0], "engine=${…}");
        assert_eq!(all[2], ["exec", "python3", "$engine", "run"]);
        assert_eq!(firsts("echo \"openspec: $(openspec list --json)\""), ["openspec", "echo"]);
        assert_eq!(firsts("x=`uname -s`"), ["uname", "x=$(…)"]);
        assert_eq!(firsts("n=$((1 << 2)); echo $n"), ["n=$((…))", "echo"]);
    }

    #[test]
    fn redirections_comments_and_heredocs_are_not_commands() {
        assert_eq!(commands("docker run x >/dev/null 2>&1 # note | here")[0], ["docker", "run", "x"]);
        assert_eq!(firsts("python3 - <<'EOF'\nimport os; os.exit(1)\nEOF\nruff check ."), ["python3", "ruff"]);
        assert_eq!(firsts("cat <<<\"$x\" | wc -l"), ["cat", "wc"]);
    }

    #[test]
    fn shells_given_a_text_are_read_through_and_case_patterns_dropped() {
        assert_eq!(firsts("exec sh -c 'pnpm run config && pnpm exec ng build'"), ["pnpm", "pnpm"]);
        assert_eq!(
            firsts("case \"$k\" in\n rust) exec cargo test ;;\n web) pnpm test ;;\n *) exit 2 ;;\nesac"),
            ["case", "exec", "pnpm", "exit", "esac"]
        );
        assert_eq!(firsts("(cd sub && uv run pytest)"), ["cd", "uv"]);
        assert_eq!(firsts("a \\\n b && c"), ["a", "c"]);
    }
}
