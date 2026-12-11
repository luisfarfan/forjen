//! One row per skill for the Skills screen: the packs installed say which skills exist, the lab's report
//! says how each was used. The report counts a skill per version (`lab-report` `Usage`: "one skill at one
//! version"); a row adds its versions together and says when it did, because a session that used two
//! versions of a skill is then counted twice.

use std::collections::BTreeMap;

use crate::model::lab::{Tokens, Usage};

/// What the screen shows of one skill.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkillRow {
    pub name: String,
    /// The pack that ships it: from the installed catalogue, else as the lab recorded it; `None` when
    /// neither knows it.
    pub pack: Option<String>,
    /// `None`: the lab's report has no row for it (not seen in the period, or the report was not read).
    pub use_: Option<SkillUse>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkillUse {
    pub sessions: u32,
    pub invocations: u32,
    pub troubled: u32,
    pub tokens: Tokens,
    /// How many of the report's rows (versions) were added to make this one.
    pub versions: usize,
}

impl SkillUse {
    pub fn used(&self) -> bool {
        self.sessions > 0 || self.invocations > 0
    }
}

/// The skills of `packs` (pack name, its skills) and of `usage`, the most used first, then by name.
pub fn rows<'a>(packs: impl IntoIterator<Item = (&'a str, &'a [String])>, usage: &[Usage]) -> Vec<SkillRow> {
    // A skill is its name in its pack: two packs may ship a skill of the same name, and they stay apart.
    let mut by: BTreeMap<(String, Option<String>), SkillRow> = BTreeMap::new();
    for (pack, skills) in packs {
        for skill in skills {
            let key = (skill.clone(), Some(pack.to_owned()));
            by.entry(key).or_insert_with(|| SkillRow { name: skill.clone(), pack: Some(pack.to_owned()), use_: None });
        }
    }
    for u in usage {
        let pack = if u.pack.is_empty() {
            // The lab did not say which pack: the one pack installed here that ships it, else none.
            let mut shipping = by.keys().filter(|(n, p)| n == &u.name && p.is_some());
            match (shipping.next(), shipping.next()) {
                (Some((_, p)), None) => p.clone(),
                _ => None,
            }
        } else {
            Some(u.pack.clone())
        };
        let row = by.entry((u.name.clone(), pack.clone())).or_insert_with(|| SkillRow { name: u.name.clone(), pack, use_: None });
        let s = row.use_.get_or_insert_with(SkillUse::default);
        s.sessions += u.sessions;
        s.invocations += u.invocations;
        s.troubled += u.troubled;
        s.tokens.input += u.tokens.input;
        s.tokens.output += u.tokens.output;
        s.tokens.cache_read += u.tokens.cache_read;
        s.tokens.cache_write += u.tokens.cache_write;
        s.versions += 1;
    }
    let mut list: Vec<SkillRow> = by.into_values().collect();
    list.sort_by(|a, b| {
        let s = |r: &SkillRow| r.use_.as_ref().map_or(0, |u| u.sessions);
        s(b).cmp(&s(a)).then_with(|| a.name.cmp(&b.name)).then_with(|| a.pack.cmp(&b.pack))
    });
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(name: &str, version: &str, sessions: u32, invocations: u32) -> Usage {
        Usage { name: name.into(), version: version.into(), sessions, invocations, ..Default::default() }
    }

    #[test]
    fn the_versions_of_a_skill_are_added_never_replaced() {
        let skills = ["rein-audit".to_owned(), "unused".to_owned()];
        let list =
            rows([("engineering", &skills[..])], &[usage("rein-audit", "", 106, 110), usage("rein-audit", "04c6", 0, 0), usage("x", "", 3, 4)]);
        assert_eq!(list[0].name, "rein-audit");
        let u = list[0].use_.as_ref().unwrap();
        assert_eq!((u.sessions, u.invocations, u.versions), (106, 110, 2));
        assert_eq!(list[0].pack.as_deref(), Some("engineering"));
        assert_eq!(list[1].name, "x");
        assert_eq!(list[1].pack, None);
        // Installed, never in the report: not seen, never zero.
        assert_eq!(list[2].name, "unused");
        assert_eq!(list[2].use_, None);
    }

    #[test]
    fn a_name_two_packs_ship_is_two_skills() {
        let (a, b) = (["review".to_owned()], ["review".to_owned()]);
        let used = |pack: &str, sessions| Usage { pack: pack.into(), ..usage("review", "", sessions, sessions) };
        let list = rows([("a", &a[..]), ("b", &b[..])], &[used("a", 5), used("b", 2), used("", 1)]);
        let found = |pack: Option<&str>| list.iter().find(|r| r.pack.as_deref() == pack).and_then(|r| r.use_.as_ref()).map(|u| u.sessions);
        assert_eq!((found(Some("a")), found(Some("b"))), (Some(5), Some(2)), "each pack's use stays its own");
        assert_eq!(found(None), Some(1), "a use whose pack two packs could be is not given to either");
    }
}
