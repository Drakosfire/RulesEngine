//! Rank-local award selections. Elective ownership and acquisition rank
//! come from observations. Missing decisions never yield a subtotal.
use super::super::elections::{Path, Scope};
use super::{json, BTreeMap, BTreeSet, Deserialize, Digest, Progression, Sha256, Value};

const PIN: &str = "17186cd32ad4308fcaeaf3a58850e07e6ff63a5f2301e345a0d55c751e73fff1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grants {
    #[serde(skip)]
    joined: bool,
    skills: String,
    factor: i32,
    tools: BTreeMap<String, String>,
    offers: BTreeMap<String, Offer>,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Entry,
    Lineage,
    Elective,
    Award,
    Upgrade,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    #[serde(default)]
    fixed: bool,
    kind: Kind,
    owner: String,
    label: String,
    track: Option<String>,
    anchor: Option<String>,
    repeatable: Option<bool>,
    allowed: Vec<String>,
    awards: Vec<Award>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Award {
    rank: usize,
    count: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    path: Option<Path>,
    core: super::Input,
    level: usize,
    lineage: Option<String>,
    branch: Option<String>,
    electives: Vec<(String, usize, String)>,
    chosen: Vec<(Id, Vec<String>)>,
}

// Source, earned level (zero for origin), and distinct elective witness.
type Id = (String, usize, String);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Joining {
    grants: String,
    sources: BTreeMap<String, String>,
    offers: BTreeMap<String, Offer>,
}

impl Grants {
    pub fn attach(&mut self, raw: &str, skills: &super::Profile) -> Option<()> {
        const JOINING: &str = "49a13d8cd9237b6540b085f3d25d7b0678470e52a1deeb6c2223ab26280f72e0";
        if self.joined || format!("{:x}", Sha256::digest(raw.as_bytes())) != JOINING {
            return None;
        }
        let mut data: Value = serde_json::from_str(raw).ok()?;
        let mut entry: Joining = serde_json::from_value(data["ports"]["joining"].take()).ok()?;
        if entry.grants != PIN || !entry.sources.keys().eq(skills.choices.keys()) {
            return None;
        }
        for (key, v) in &entry.offers {
            let source = entry.sources.get(v.track.as_ref()?)?;
            let [a] = v.awards.as_slice() else {
                return None;
            };
            if self.offers.contains_key(key)
                || v.kind != Kind::Entry
                || &v.owner != source
                || v.anchor.is_some()
                || v.repeatable.is_some()
                || a.rank != 1
                || a.count == 0
                || a.count > v.allowed.len()
                || (v.fixed && a.count != v.allowed.len())
                || v.allowed.windows(2).any(|p| p[0] >= p[1])
                || v.allowed
                    .iter()
                    .any(|k| !skills.skills.contains_key(k) && !self.tools.contains_key(k))
            {
                return None;
            }
        }
        self.offers.append(&mut entry.offers);
        self.joined = true;
        Some(())
    }

    pub fn admit(raw: &str, skills: &super::Profile) -> Option<Self> {
        if format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN {
            return None;
        }
        let mut data: Value = serde_json::from_str(raw).ok()?;
        let result: Self = serde_json::from_value(data["ports"]["grants"].take()).ok()?;
        if result.skills != super::PIN || result.factor <= 1 || result.offers.is_empty() {
            return None;
        }
        for v in result.offers.values() {
            if v.awards.is_empty()
                || v.allowed.windows(2).any(|p| p[0] >= p[1])
                || v.awards
                    .iter()
                    .any(|a| a.count == 0 || a.count > v.allowed.len())
                || v.allowed.iter().any(|k| {
                    !skills.skills.contains_key(k)
                        && !(v.kind == Kind::Elective && result.tools.contains_key(k))
                })
            {
                return None;
            }
        }
        Some(result)
    }

    pub fn lookup(&self, ranks: &Progression, skills: &super::Profile, v: Value) -> Option<Value> {
        v.as_object()?;
        v.get("core")?.as_object()?;
        let q: Request = serde_json::from_value(v).ok()?;
        let owner = q.core.owner.clone();
        if q.path.is_some() && !self.joined {
            return None;
        }
        let scope = Scope::for_path(ranks, &owner, q.level, q.branch.as_ref(), q.path.as_ref())?;
        let bonus = ranks.levels.get(q.level.checked_sub(1)?)?.bonus;
        let rows = skills.baseline(
            &ranks.training.as_ref()?.axes,
            &ranks.growth.as_ref()?.modifiers,
            0,
            q.core,
        )?;
        self.resolve(
            &owner,
            &scope,
            bonus,
            rows,
            q.level,
            q.lineage,
            q.electives,
            q.chosen,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve(
        &self,
        owner: &str,
        scope: &Scope,
        bonus: i32,
        mut rows: Value,
        level: usize,
        lineage: Option<String>,
        electives: Vec<Id>,
        chosen: Vec<(Id, Vec<String>)>,
    ) -> Option<Value> {
        let mut due = Vec::new();
        let mut found = false;
        for (key, offer) in &self.offers {
            match offer.kind {
                Kind::Lineage if Some(&offer.owner) == lineage.as_ref() => {
                    found = true;
                    due.push((
                        (key.clone(), 0, String::new()),
                        offer,
                        offer.awards.first()?.count,
                    ));
                }
                Kind::Entry | Kind::Award | Kind::Upgrade => {
                    let name = offer.track.as_ref()?;
                    let Some(levels) = scope.clock.get(name) else {
                        continue;
                    };
                    if offer.kind == Kind::Entry {
                        if name != owner {
                            due.push((
                                (key.clone(), *levels.first()?, String::new()),
                                offer,
                                offer.awards.first()?.count,
                            ));
                        }
                        continue;
                    }
                    let track = &scope.timeline[name];
                    let anchor = offer.anchor.as_ref()?;
                    for a in &offer.awards {
                        if track["occurrences"].as_array()?.iter().any(|row| {
                            row["anchor"] == *anchor
                                && row["owner"] == offer.owner
                                && row["rank"] == a.rank
                        }) {
                            due.push((
                                (
                                    key.clone(),
                                    *levels.get(a.rank.checked_sub(1)?)?,
                                    String::new(),
                                ),
                                offer,
                                a.count,
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        if lineage.is_some() && !found {
            return None;
        }
        let mut unique = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for id in electives {
            let offer = self.offers.get(&id.0)?;
            if offer.kind != Kind::Elective
                || id.1 > level
                || id.2.trim().is_empty()
                || !unique.insert(id.2.clone())
                || (!offer.repeatable? && !seen.insert(id.0.clone()))
            {
                return None;
            }
            due.push((id, offer, offer.awards.first()?.count));
        }
        // A same-rank grant may supply an upgrade, a later one cannot.
        due.sort_by(|(a, x, _), (b, y, _)| {
            (a.1, x.kind == Kind::Upgrade, a).cmp(&(b.1, y.kind == Kind::Upgrade, b))
        });
        let mut selections = BTreeMap::new();
        for (id, items) in chosen {
            if selections.insert(id, items).is_some() {
                return None;
            }
        }
        let mut trained: BTreeSet<_> = rows["baseline"]
            .as_object()?
            .iter()
            .filter_map(|(k, v)| (!v["sources"].as_array()?.is_empty()).then(|| k.clone()))
            .collect();
        let mut upgraded = BTreeSet::new();
        let mut history = Vec::new();
        for (id, offer, count) in due {
            let upgrade = offer.kind == Kind::Upgrade;
            let allowed: Vec<_> = offer
                .allowed
                .iter()
                .filter(|item| !upgrade || (trained.contains(*item) && !upgraded.contains(*item)))
                .collect();
            let selected = if offer.fixed {
                Some(offer.allowed.clone())
            } else {
                selections.remove(&id)
            };
            let Some(mut picks) = selected else {
                if !selections.is_empty() {
                    return None;
                }
                return Some(
                    json!({"next":{"id":id,"label":offer.label,"count":count,"allowed":allowed,
                    "insufficient":allowed.len()<count}}),
                );
            };
            picks.sort();
            if picks.len() != count
                || picks.windows(2).any(|p| p[0] == p[1])
                || picks.iter().any(|k| allowed.binary_search(&k).is_err())
            {
                return None;
            }
            for item in &picks {
                if upgrade {
                    upgraded.insert(item.clone());
                } else {
                    trained.insert(item.clone());
                }
            }
            history.push(json!([id, picks]));
        }
        if !selections.is_empty() {
            return None;
        }
        for (key, v) in rows["baseline"].as_object_mut()? {
            let scale = if upgraded.contains(key) {
                self.factor
            } else if trained.contains(key) {
                1
            } else {
                0
            };
            let base = i32::try_from(v["value"].as_i64()?).ok()?;
            v["value"] = json!(base.checked_add(bonus.checked_mul(scale)?)?);
            v["scale"] = json!(scale);
        }
        rows["awards"] = json!(history);
        let mut pending = false;
        for name in scope.clock.keys() {
            pending |= scope.timeline[name]["pending"].as_bool()?;
        }
        rows["pending_branch"] = json!(pending);
        Some(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crew() -> Grants {
        serde_json::from_value(json!({"skills":"prior","factor":3,"tools":{"radio":"Radio"},"offers":{
        "staff":{"kind":"elective","owner":"staff","label":"Course","repeatable":true,"allowed":["nav","radio"],"awards":[{"rank":0,"count":1}]},
        "watch":{"kind":"upgrade","owner":"bridge","track":"crew","anchor":"duty","label":"Watch","allowed":["nav"],"awards":[{"rank":2,"count":1}]}
    }})).unwrap()
    }

    fn lookup(at: usize, chosen: Vec<(Id, Vec<String>)>) -> Option<Value> {
        let track =
            json!({"pending":false,"occurrences":[{"rank":2,"owner":"bridge","anchor":"duty"}]});
        let current = json!({"baseline":{"nav":{"value":-1,"sources":[]}}});
        crew().resolve(
            "crew",
            &Scope {
                clock: BTreeMap::from([("crew".into(), vec![1, 2, 3])]),
                timeline: json!({"crew":track}),
            },
            4,
            current,
            3,
            None,
            vec![("staff".into(), at, "one".into())],
            chosen,
        )
    }

    #[test]
    fn a_later_course_cannot_unlock_an_earlier_upgrade() {
        let upgrade = (("watch".into(), 2, "".into()), vec!["nav".into()]);
        let course = |at| (("staff".into(), at, "one".into()), vec!["nav".into()]);
        let missing = lookup(3, vec![]).unwrap();
        assert_eq!(missing["next"]["insufficient"], true);
        assert!(missing.get("baseline").is_none());
        assert!(lookup(3, vec![course(3), upgrade.clone()]).is_none());
        let row = lookup(1, vec![upgrade.clone(), course(1)]).unwrap();
        assert_eq!(row["baseline"]["nav"]["value"], 11);
        assert_eq!(row["awards"][0][0][0], "staff");
        assert!(lookup(1, vec![course(1), upgrade.clone(), upgrade]).is_none());
        assert!(lookup(1, vec![course(2)]).is_none());
    }

    #[test]
    fn repeated_courses_retain_two_sources_and_one_contribution() {
        let current = json!({"baseline":{"nav":{"value":1,"sources":["entry"]}}});
        let track = json!({"pending":true,"occurrences":[]});
        let key = |s: &str| ("staff".to_string(), 1, s.to_string());
        let run = |s: &str| {
            crew().resolve(
                "crew",
                &Scope {
                    clock: BTreeMap::from([("crew".into(), vec![1, 2, 3])]),
                    timeline: json!({"crew":track}),
                },
                2,
                current.clone(),
                1,
                None,
                vec![key("a"), key(s)],
                vec![(key("a"), vec!["nav".into()]), (key(s), vec!["nav".into()])],
            )
        };
        let v = run("b").unwrap();
        assert_eq!(v["baseline"]["nav"]["value"], 3);
        assert_eq!(v["awards"].as_array().unwrap().len(), 2);
        assert_eq!(v["pending_branch"], true);
        assert!(run("a").is_none());
    }
    #[test]
    fn a_joining_course_can_supply_a_same_step_upgrade_only_once() {
        let mut v = crew();
        let entry = |fixed: bool| {
            serde_json::from_value(json!({
            "kind":"entry","owner":"entry","track":"crew","label":"Course",
            "allowed":[if fixed {"radio"}else{"nav"}],"awards":[{"rank":1,"count":1}],"fixed":fixed
        })).unwrap()
        };
        v.offers.insert("cert".into(), entry(true));
        v.offers.insert("nav".into(), entry(false));
        let watch = v.offers.get_mut("watch").unwrap();
        watch.awards[0].rank = 1;
        let info = json!({"crew":{"pending":false,"occurrences":[{"rank":1,"owner":"bridge","anchor":"duty"}]},
            "science":{"pending":true,"occurrences":[]}});
        let scope = Scope {
            clock: BTreeMap::from([("crew".into(), vec![2, 4]), ("science".into(), vec![1, 3])]),
            timeline: info,
        };
        let baseline = json!({"baseline":{"nav":{"value":-1,"sources":[]}}});
        let lookup = |selections| {
            v.resolve(
                "science",
                &scope,
                3,
                baseline.clone(),
                4,
                None,
                vec![],
                selections,
            )
        };
        let pick = |name: &str, at: usize, value: &str| {
            (
                (name.to_string(), at, String::new()),
                vec![value.to_string()],
            )
        };
        let first = pick("nav", 2, "nav");
        let second = pick("watch", 2, "nav");
        assert_eq!(lookup(vec![]).unwrap()["next"]["id"], json!(["nav", 2, ""]));
        assert_eq!(
            lookup(vec![first.clone()]).unwrap()["next"]["allowed"],
            json!(["nav"])
        );
        let result = lookup(vec![first.clone(), second.clone()]).unwrap();
        assert_eq!(
            result["awards"],
            json!([pick("cert", 2, "radio"), first, second])
        );
        assert_eq!(result["baseline"]["nav"]["value"], 8);
        assert_eq!(result["pending_branch"], true);
        assert!(lookup(vec![
            pick("cert", 2, "radio"),
            first.clone(),
            second.clone()
        ])
        .is_none());
        assert!(lookup(vec![pick("nav", 4, "nav"), second]).is_none());
    }
}
