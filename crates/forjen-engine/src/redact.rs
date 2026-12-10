//! Masking secrets before output is written. A log is read by more people and tools than the terminal
//! it came from, and it outlives the session, so what looks like a credential never reaches the disk.
//!
//! This lowers the odds; it is not a guarantee. A secret in a shape nobody listed gets through, which is
//! why logs are also private to the user and bounded in time.

use regex::Regex;

pub const MASK: &str = "[redacted]";

/// Environment variable names whose values are treated as secrets wherever they appear in the output.
const SECRET_NAME: &str = r"(?i)(password|passwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|credential|auth)";

/// Patterns whose whole match is masked.
const WHOLE: &[&str] = &[
    r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b",
    r"\bgh[pousr]_[A-Za-z0-9]{20,}\b",
    r"\bgithub_pat_[A-Za-z0-9_]{20,}\b",
    r"\bxox[baprs]-[A-Za-z0-9-]{10,}\b",
    r"\bsk-[A-Za-z0-9_-]{20,}\b",
    r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b",
];

/// Patterns that keep what names the secret (group 1) and mask the rest.
const KEEP_NAME: &[&str] = &[
    r#"(?i)\b((?:proxy-)?authorization\s*[:=]\s*(?:(?:bearer|basic|token)\s+)?)[^\s"']+"#,
    // `name=value` and `name: value`. A bare value needs four characters and, after a colon, a space
    // before it: `tokens: 3` and `token_service.py:12:` are not credentials.
    r#"(?i)\b([A-Za-z0-9_.-]*(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|credential)[A-Za-z0-9_.-]*["']?\s*(?:=|:\s)\s*)("[^"]*"|'[^']*'|[^\s,;&"']{4,})"#,
    r#"(?i)\b([A-Za-z0-9_.-]*(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|credential)[A-Za-z0-9_.-]*["']?:)("[^"]*"|'[^']*')"#,
    r"([a-z][a-z0-9+.-]*://[^\s/:@]+:)[^\s/@]+(@)",
];

/// The two halves of the line that opens a key block, kept apart so this file holds no such line.
const KEY_OPENS: (&str, &str) = ("-----BEGIN", "PRIVATE KEY");
const KEY_CLOSES: &str = "-----END";

pub struct Redactor {
    whole: Vec<Regex>,
    keep_name: Vec<Regex>,
    literals: Vec<String>,
    /// Inside a private key block, per stream.
    in_key: [bool; 2],
}

/// The fixed patterns, compiled once per process: a redactor is made per stream and per file (a pack of a
/// hundred files is checked in every repository and worktree that receives it), and compiling them each
/// time was most of what `fleet status` cost. A `Regex` clone shares the compiled program.
struct Fixed {
    whole: Vec<Regex>,
    keep_name: Vec<Regex>,
    name: Regex,
}

fn fixed() -> &'static Fixed {
    static FIXED: std::sync::OnceLock<Fixed> = std::sync::OnceLock::new();
    FIXED.get_or_init(|| {
        let compile = |patterns: &[&str]| patterns.iter().filter_map(|p| Regex::new(p).ok()).collect::<Vec<_>>();
        Fixed { whole: compile(WHOLE), keep_name: compile(KEEP_NAME), name: Regex::new(SECRET_NAME).expect("a fixed pattern") }
    })
}

impl Redactor {
    /// `extra` are the machine's own patterns; `env` is the environment the command runs with.
    pub fn new(extra: &[String], env: impl Iterator<Item = (String, String)>) -> Redactor {
        let fixed = fixed();
        let mut whole = fixed.whole.clone();
        whole.extend(extra.iter().filter_map(|p| Regex::new(p).ok()));
        let name = &fixed.name;
        let mut literals: Vec<String> = env.filter(|(key, value)| value.len() >= 8 && name.is_match(key)).map(|(_, value)| value).collect();
        // Longest first, so a secret that contains another is masked whole.
        literals.sort_by_key(|value| std::cmp::Reverse(value.len()));
        literals.dedup();
        Redactor { whole, keep_name: fixed.keep_name.clone(), literals, in_key: [false; 2] }
    }

    /// One line of output with its secrets masked. `stream` (0 or 1) keeps the state of a key block.
    pub fn line(&mut self, stream: usize, line: &str) -> String {
        if line.contains(KEY_OPENS.0) && line.contains(KEY_OPENS.1) {
            self.in_key[stream] = true;
            return MASK.into();
        }
        if self.in_key[stream] {
            self.in_key[stream] = !line.contains(KEY_CLOSES);
            return MASK.into();
        }
        let mut text = line.to_string();
        for literal in &self.literals {
            if text.contains(literal.as_str()) {
                text = text.replace(literal.as_str(), MASK);
            }
        }
        for pattern in &self.keep_name {
            if pattern.is_match(&text) {
                text = pattern.replace_all(&text, |found: &regex::Captures<'_>| mask_after_name(found)).into_owned();
            }
        }
        for pattern in &self.whole {
            if pattern.is_match(&text) {
                text = pattern.replace_all(&text, MASK).into_owned();
            }
        }
        text
    }
}

/// What a line that would be masked holds, for text people wrote (a pack, a guide) rather than output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Anything that may be a credential: a known token format, a key block, a password in a URL, a value
    /// the environment holds as a secret, or any value beside a secret's name that is not plainly a
    /// reference to one.
    Credential,
    /// A secret's name beside what is plainly not a secret: a variable, a placeholder, a path or a file
    /// name, a type.
    Named,
}

impl Redactor {
    /// What the line holds that `line` would mask, if anything. Prose names secrets often; a value is
    /// taken for prose only when it plainly refers to something else, so a doubt is a credential.
    pub fn shape(&mut self, stream: usize, line: &str) -> Option<Shape> {
        self.shape_in(stream, line, false)
    }

    /// `shape` of a line of source code (`code`): there a credential is written between quotes, so a value
    /// without them is an expression (`token = tokens[0]`, `TOKEN = window.TOKEN`), never one.
    pub fn shape_in(&mut self, stream: usize, line: &str, code: bool) -> Option<Shape> {
        if self.line(stream, line) == line {
            return None;
        }
        let named = &self.keep_name[..KEEP_NAME.len() - 1];
        let credential = line.contains(KEY_OPENS.0)
            || self.literals.iter().any(|literal| line.contains(literal.as_str()))
            || self.whole.iter().any(|pattern| pattern.is_match(line))
            || self.keep_name[KEEP_NAME.len() - 1].is_match(line)
            || named.iter().any(|pattern| {
                pattern.captures_iter(line).any(|found| {
                    let whole = found.get(0).expect("a match");
                    let value = whole.as_str().strip_prefix(&found[1]).unwrap_or(whole.as_str()).trim();
                    // An expression is code, not the inside of a string: `"host=db password=…"` holds a value.
                    let at = whole.start() + found[1].len();
                    let expression = code && !value.starts_with(['"', '\'']) && !in_string(&line[..at]);
                    !expression
                        && !seam(&line[..at], value)
                        && !reference(whole.as_str(), &found[1])
                        && !sentence(whole.as_str(), &found[1], &line[whole.end()..])
                })
            });
        Some(if credential { Shape::Credential } else { Shape::Named })
    }
}

/// A lowercase word that a sentence goes on after (`secrets: deliver its path`): prose, in any language.
/// A word with a digit, a capital or a sign is not taken for prose.
fn sentence(matched: &str, name: &str, rest: &str) -> bool {
    let value = matched.strip_prefix(name).unwrap_or(matched).trim();
    let next = rest.split_whitespace().next().unwrap_or("");
    rest.starts_with(char::is_whitespace)
        && !value.is_empty()
        && value.chars().all(|c| c.is_alphabetic() && c.is_lowercase())
        && next.chars().next().is_some_and(char::is_alphabetic)
}

/// Words that stand for a value's type or for no value at all.
const NOT_VALUES: &[&str] = &[
    "string",
    "str",
    "int",
    "integer",
    "number",
    "bool",
    "boolean",
    "null",
    "none",
    "nil",
    "true",
    "false",
    "required",
    "optional",
    "redacted",
    "[redacted]",
    "secret",
    "token",
    "password",
];

/// A value that plainly refers to a secret instead of being one: a variable (`$TOKEN`, `${{ secrets.X }}`),
/// a placeholder (`<token>`, `{{ token }}`, `...`, `***`), code in backticks, a path (`lib/tokens.css`,
/// `./key.pem`, `~/.netrc`), a file name (`token.txt`), or a type (`string`).
fn reference(matched: &str, name: &str) -> bool {
    let raw = matched.strip_prefix(name).unwrap_or(matched).trim();
    let value = raw.trim_matches(|c| c == '"' || c == '\'');
    value.chars().count() < 4 || templated(value) || masked(value) || NOT_VALUES.contains(&value.to_ascii_lowercase().as_str()) || file_like(value)
}

/// Whether what comes next on a line of code is inside a string literal: an odd number of one kind of
/// quote before it, none of them escaped.
fn in_string(before: &str) -> bool {
    let mut open: Option<char> = None;
    let mut escaped = false;
    for c in before.chars() {
        match (open, c) {
            (_, '\\') if !escaped => {
                escaped = true;
                continue;
            }
            (Some(q), c) if c == q && !escaped => open = None,
            (None, '"' | '\'' | '`') => open = Some(c),
            _ => {}
        }
        escaped = false;
    }
    open.is_some()
}

/// The seam of a string built in code: `'?token=' + TOKEN + '&'`. What looks like a quoted value begins
/// with the quote that closes a string opened before it, and goes on with `+`: code, not a value. A value
/// that merely starts with `+` (`"+Q9…"`) opens its own string, and is a value.
fn seam(before: &str, value: &str) -> bool {
    value.starts_with(['"', '\'']) && in_string(before) && value[1..].trim_start().starts_with('+')
}

/// Code, a variable, a placeholder, a template or a CSS custom property (`--t-h1`) stands where the
/// value would be.
fn templated(value: &str) -> bool {
    const MARKS: &[&str] = &["`", "${", "{{"];
    // `--t-h1`, `--color-primary`: lowercase segments joined by dashes, as CSS names its properties.
    let first = value.split_whitespace().next().unwrap_or("");
    let custom_property = first.strip_prefix("--").is_some_and(|rest| {
        rest.starts_with(|c: char| c.is_ascii_lowercase())
            && rest.contains('-')
            && rest.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    });
    value.starts_with('$') || value.starts_with('<') || custom_property || MARKS.iter().any(|m| value.contains(m))
}

/// A value already hidden: dots, stars, `x`s and dashes.
fn masked(value: &str) -> bool {
    value.chars().all(|c| matches!(c, '.' | '*' | 'x' | 'X' | '-' | '_'))
}

/// A path, or a file's name with one extension (`token.txt`).
fn file_like(value: &str) -> bool {
    let extension = |text: &str| {
        text.rsplit_once('.')
            .is_some_and(|(stem, ext)| !stem.is_empty() && (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphabetic()))
    };
    if ["/", "./", "~/"].iter().any(|start| value.starts_with(start)) {
        return true;
    }
    if value.contains('/') {
        return extension(value);
    }
    extension(value) && value.matches('.').count() == 1
}

/// Keeps the first group (what names the secret) and a closing `@` when the pattern captured one.
fn mask_after_name(found: &regex::Captures<'_>) -> String {
    let closing = found.get(2).map(|m| m.as_str()).filter(|text| *text == "@").unwrap_or("");
    format!("{}{MASK}{closing}", &found[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_that_names_a_secret_is_told_from_a_credential() {
        let mut r = Redactor::new(&[], std::iter::empty());
        // Values are built here so that no line of this file is itself in the shape of a credential.
        let random = "9f8e7d6c".repeat(3);
        assert_eq!(r.shape(0, "plain text"), None);
        for prose in [
            "the tokens live in token: `lib/tokens.css`",
            "send Authorization: Bearer $TOKEN",
            "password: <your password>",
            "secret_file: ./keys/deploy.pem",
            "token: token.txt",
            "password: string",
            "tokens: ninguno de color se escribe a mano",
        ] {
            assert_eq!(r.shape(0, prose), Some(Shape::Named), "{prose}");
        }
        let slashed = format!("{}/{}/{}", "wJalrXUtnFEMI", "K7MDENG", "bPxRfiCYEXAMPLEKEY");
        for held in [
            format!("{} = {random}", "api_key"),
            format!("Authorization: Bearer {random}"),
            format!("Authorization: Bearer {}.{}", "ya29", "a0AfH6SMB"),
            format!("{} = {slashed}", "aws_secret_access_key"),
            format!("{} = {}", "password", "S3cr3tPassw0rd!"),
            format!("{}: {}", "password", "correct-horse"),
            format!("{}: {}", "password", "hunter"),
            format!("postgres://app:{}@db:5432/app", "pw"),
            format!("key {}{}", "gh", "p_".to_string() + &"a".repeat(24)),
        ] {
            assert_eq!(r.shape(0, &held), Some(Shape::Credential), "a doubt is a credential");
        }
        // In source code a credential is written between quotes: a value without them is an expression.
        // The seam of a string built in code, a CSS custom property and a value too short to be one are
        // not credentials anywhere.
        for code in ["const TOKEN = window.__APP_TOKEN__;", "const token = tokens[0];", "out.tokens = [...new Set(found)];"] {
            assert_eq!(r.shape_in(0, code, true), Some(Shape::Named), "{code}");
            assert_eq!(r.shape_in(0, code, false), Some(Shape::Credential), "outside code the same line is a doubt: {code}");
        }
        for anywhere in [
            "fetch('/status?token=' + TOKEN + '&path=' + file)",
            "fetch('http://localhost:' + PORT + '/status?token=' + TOKEN, { cache: 'no-store' })",
            "\"token\": \"--t-h1 (place: 48 / 32)\",",
            "const token = '{' + entry.expr + '}';",
        ] {
            assert_eq!(r.shape(0, anywhere), Some(Shape::Named), "{anywhere}");
        }
        assert_eq!(r.shape_in(0, &format!("const {} = '{random}';", "apiKey"), true), Some(Shape::Credential), "quoted in code, still one");
        assert_eq!(r.shape_in(0, &format!("{} = {random}", "API_KEY"), false), Some(Shape::Credential), "an env file is not code");
        // Inside a string a value is a value, in code too: a connection string, a URL, a header.
        for inside in [
            format!("conn = \"host=db {}={random}\"", "password"),
            format!("url = \"https://x.test/?{}={random}\"", "token"),
            format!("headers = [\"{}: Bearer {random}\"]", "Authorization"),
        ] {
            assert_eq!(r.shape_in(0, &inside, true), Some(Shape::Credential), "{inside}");
        }
        assert_eq!(r.shape_in(0, "const headers = {\"token\": getToken()};", true), Some(Shape::Named), "a key in quotes, an expression after");
        // Only the seam of a joined string is exempt, and only a CSS name in segments.
        for value in [format!("+{random}"), format!("{random}+"), "--hunter2x".to_string()] {
            assert_eq!(r.shape(0, &format!("{} = \"{value}\"", "api_key")), Some(Shape::Credential), "{value}");
        }
    }

    fn redactor() -> Redactor {
        let env = vec![
            ("DB_PASSWORD".to_string(), "correct-horse-battery".to_string()),
            ("HOME".to_string(), "/home/someone".to_string()),
            ("API_TOKEN".to_string(), "short".to_string()),
        ];
        Redactor::new(&[r"\bcust-[0-9]{6}\b".to_string()], env.into_iter())
    }

    #[test]
    fn credentials_in_known_shapes_are_masked_and_their_names_kept() {
        let mut r = redactor();
        // Built from parts so that no scanner takes these fixtures for real credentials.
        let cloud = format!("{}{}", "AKIA", "ABCDEFGHIJKLMNOP");
        let forge = format!("{}_{}", "ghp", "a".repeat(36));
        let signed = format!("{}.{}.{}", "eyJhbGciOiJI", "eyJzdWIiOiIx", "c2lnbmF0dXJl");
        assert_eq!(r.line(0, &format!("key {cloud} used")), "key [redacted] used");
        assert_eq!(r.line(0, &format!("token={forge}")), "token=[redacted]");
        assert_eq!(r.line(0, &format!("Authorization: Bearer {signed}")), "Authorization: Bearer [redacted]");
        assert_eq!(r.line(0, "export API_KEY='abc 123' && run"), "export API_KEY=[redacted] && run");
        assert_eq!(r.line(0, r#"{"client_secret": "s3cr3t", "port": 5432}"#), r#"{"client_secret": [redacted], "port": 5432}"#);
        let url = format!("postgres://app:{}@db.internal:5432/app", "hunter2");
        assert_eq!(r.line(0, &url), "postgres://app:[redacted]@db.internal:5432/app");
        assert_eq!(r.line(0, r#"{"api_key":"k-1"} password: hunter22"#), r#"{"api_key":[redacted]} password: [redacted]"#);
        assert_eq!(r.line(0, "order cust-123456 failed"), "order [redacted] failed", "the machine's own pattern");
    }

    #[test]
    fn the_values_of_secret_variables_are_masked_wherever_they_appear() {
        let mut r = redactor();
        assert_eq!(r.line(0, "connecting with correct-horse-battery to db"), "connecting with [redacted] to db");
        assert_eq!(
            r.line(0, "home is /home/someone and short stays"),
            "home is /home/someone and short stays",
            "not a secret name, or too short to be one"
        );
    }

    #[test]
    fn a_private_key_block_is_masked_line_by_line_per_stream() {
        let mut r = redactor();
        let opens = format!("{} RSA {}-----", KEY_OPENS.0, KEY_OPENS.1);
        let closes = format!("{KEY_CLOSES} RSA {}-----", KEY_OPENS.1);
        assert_eq!(r.line(0, &opens), MASK);
        assert_eq!(r.line(0, "MIIEvQIBADANBgkqhkiG9w0BAQEFAASC"), MASK);
        assert_eq!(r.line(1, "an unrelated line on the other stream"), "an unrelated line on the other stream");
        assert_eq!(r.line(0, &closes), MASK);
        assert_eq!(r.line(0, "after the key"), "after the key");
    }

    #[test]
    fn ordinary_output_is_left_alone() {
        let mut r = redactor();
        for line in [
            "test result: ok. 104 passed; 0 failed",
            "src/auth/token_service.py:12: error",
            "tokens: 3 of 5 consumed",
            "see https://example.com/docs?page=2",
            "max_tokens=512",
        ] {
            assert_eq!(r.line(0, line), line);
        }
    }
}
