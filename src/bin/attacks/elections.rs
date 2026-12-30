//! Ordered elective awards. Evaluate only the facts witnessed at acquisition.
//! The answer describes qualification and provenance, never side effects.
use super::{json, BTreeMap, Deserialize, Digest, Mode, Progression, Sha256, Value};

const PIN: &str = "e49fcd25b4f98c9573ed1cef3ca575ec9fcd7eee673756396fbd79c07003b472";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Elections {
    progression: String,
    grants: String,
    awards: BTreeMap<String, Award>,
    options: BTreeMap<String, Candidate>,
    pending: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Award {
    Fixed {
        owner: String,
        label: String,
        choice: String,
        variant: Option<String>,
    },
    Origin {
        owner: String,
        label: String,
        category: String,
    },
    Rank {
        owner: String,
        track: String,
        label: String,
        anchor: String,
        ranks: Vec<usize>,
        category: Option<String>,
        alternative: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Candidate {
    label: String,
    category: String,
    level: usize,
    features: Vec<(String, String)>,
    any_axis: Vec<String>,
    minimum: Option<usize>,
    repeat: bool,
    variants: Vec<String>,
}

// An empty variant list in a domain means the selection is unqualified.
type Selection = (String, usize, String, Option<String>);
type Scores = BTreeMap<String, usize>;
// The host reports the same final ranks and observed order as an
// acquisition comparison. A score at entry is not a score at a later award.
type Clock = BTreeMap<String, Vec<usize>>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Path {
    ranks: Vec<(String, usize)>,
    order: Vec<String>,
    branches: Vec<(String, String)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    path: Option<Path>,
    owner: String,
    level: usize,
    branch: Option<String>,
    background: String,
    lineage: Option<String>,
    observations: Vec<(usize, Scores)>,
    chosen: Vec<Selection>,
}

struct Window<'a> {
    source: &'a str,
    rank: usize,
    label: &'a str,
    category: Option<&'a str>,
    alternative: Option<&'a str>,
    pending: bool,
}

impl Elections {
    pub fn admit(raw: &str, rank_pin: &str, grant_pin: &str) -> Option<Self> {
        if format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN {
            return None;
        }
        let mut v: Value = serde_json::from_str(raw).ok()?;
        let data: Self = serde_json::from_value(v["ports"]["elections"].take()).ok()?;
        if data.progression != rank_pin
            || data.grants != grant_pin
            || data.options.is_empty()
            || data.pending.keys().any(|k| data.awards.contains_key(k))
        {
            return None;
        }
        Some(data)
    }

    pub fn lookup(&self, p: &Progression, v: Value) -> Option<Value> {
        v.as_object()?;
        if v.get("path").is_some_and(Value::is_null) {
            return None;
        }
        let q: Request = serde_json::from_value(v).ok()?;
        // Both routes feed the same evaluator. Each local coordinate points
        // to the total level when that occurrence first became available.
        let (clock, picks) = if let Some(path) = &q.path {
            if q.branch.is_some() || path.order.first()? != &q.owner || path.ranks.len() < 2 {
                return None;
            }
            let verified = p.lookup(json!({"ranks":path.ranks,"total":q.level,
                "path":{"order":path.order,"observations":[]}}))?;
            let mut clock = Clock::new();
            for step in verified["steps"].as_array()? {
                let at = usize::try_from(step[0].as_u64()?).ok()?;
                clock
                    .entry(step[1].as_str()?.to_owned())
                    .or_default()
                    .push(at);
            }
            (clock, path.branches.clone())
        } else {
            p.tracks.get(&q.owner)?.rows.get(q.level.checked_sub(1)?)?;
            let picks = q
                .branch
                .iter()
                .map(|k| (q.owner.clone(), k.clone()))
                .collect();
            (
                Clock::from([(q.owner.clone(), (1..=q.level).collect())]),
                picks,
            )
        };
        let coords: Vec<_> = clock
            .iter()
            .map(|(k, levels)| (k.clone(), levels.len()))
            .collect();
        let timeline = p.branches.as_ref()?.lookup(&coords, &picks)?;
        let axes = &p.training.as_ref()?.axes;
        let offsets = &p.growth.as_ref()?.modifiers;
        for (_, values) in &q.observations {
            for (axis, score) in values {
                if !axes.contains(axis) {
                    return None;
                }
                offsets.get(score.checked_sub(1)?)?;
            }
        }
        self.resolve(&q, &timeline, &clock)
    }

    fn resolve(&self, q: &Request, timeline: &Value, clock: &Clock) -> Option<Value> {
        let mut obtained = Vec::new();
        let mut windows = Vec::new();
        let Award::Fixed {
            owner,
            choice,
            variant,
            label,
        } = self.awards.get(&q.background)?
        else {
            return None;
        };
        if owner != &q.background || label.is_empty() {
            return None;
        }
        let fixed = self.options.get(choice)?;
        if variant
            .as_ref()
            .map_or(!fixed.variants.is_empty(), |v| !fixed.variants.contains(v))
        {
            return None;
        }
        obtained.push((owner.clone(), 0, choice.clone(), variant.clone()));
        if let Some(origin) = &q.lineage {
            for (key, award) in &self.awards {
                if let Award::Origin {
                    owner,
                    label,
                    category,
                } = award
                {
                    if owner == origin {
                        windows.push(Window {
                            source: key,
                            rank: 0,
                            label,
                            category: Some(category),
                            alternative: None,
                            pending: false,
                        });
                    }
                }
            }
            if windows.is_empty() {
                return None;
            }
        }
        let mut earned = BTreeMap::new();
        for (owner, levels) in clock {
            for e in timeline.get(owner)?["occurrences"].as_array()? {
                let rank = usize::try_from(e["rank"].as_u64()?).ok()?;
                let at = *levels.get(rank.checked_sub(1)?)?;
                earned
                    .entry((owner.as_str(), e["anchor"].as_str()?))
                    .or_insert(at);
            }
        }
        for (key, award) in &self.awards {
            let Award::Rank {
                owner,
                track: class,
                anchor,
                ranks,
                label,
                category,
                alternative,
            } = award
            else {
                continue;
            };
            let Some(levels) = clock.get(class) else {
                continue;
            };
            let track = timeline.get(class)?;
            for &local in ranks.iter().filter(|&&r| r <= levels.len()) {
                let rank = *levels.get(local.checked_sub(1)?)?;
                let pending = owner != class && track["pending"].as_bool()?;
                if !pending {
                    if owner != class && track["selected"].as_str() != Some(owner.as_str()) {
                        continue;
                    }
                    if !track["occurrences"].as_array()?.iter().any(|e| {
                        e["anchor"] == *anchor && e["rank"] == local && e["owner"] == *owner
                    }) {
                        return None;
                    }
                }
                windows.push(Window {
                    source: key,
                    rank,
                    label,
                    category: category.as_deref(),
                    alternative: alternative.as_deref(),
                    pending,
                });
            }
        }
        windows.sort_by_key(|w| w.rank);
        // Require an explicit order contract before adjudicating simultaneous choices.
        if windows.windows(2).any(|w| w[0].rank == w[1].rank) {
            return None;
        }
        let mut facts = BTreeMap::new();
        for (rank, values) in &q.observations {
            if values.is_empty()
                || !windows.iter().any(|w| w.rank == *rank)
                || facts.insert(*rank, values).is_some()
            {
                return None;
            }
        }
        let mut choices = q.chosen.iter();
        for window in windows {
            let Window {
                source,
                rank,
                label,
                category,
                alternative,
                pending,
            } = window;
            if pending {
                choices.next().is_none().then_some(())?;
                return Some(json!({"pending_branch":rank,"obtained":obtained}));
            }
            let mut allowed = BTreeMap::new();
            let mut unresolved = BTreeMap::new();
            for (key, option) in &self.options {
                if category.is_some_and(|c| option.category != c)
                    || rank < option.level
                    || (!option.features.is_empty()
                        && !option.features.iter().any(|(owner, anchor)| {
                            earned
                                .get(&(owner.as_str(), anchor.as_str()))
                                .is_some_and(|when| *when <= rank)
                        }))
                {
                    continue;
                }
                let mut variants = option.variants.clone();
                let mut repeated = false;
                for (_, _, prior, variant) in &obtained {
                    if prior == key {
                        repeated = true;
                        variants.retain(|v| Some(v) != variant.as_ref());
                    }
                }
                if (repeated && !option.repeat)
                    || (!option.variants.is_empty() && variants.is_empty())
                {
                    continue;
                }
                if let Some(min) = option.minimum {
                    let values = facts.get(&rank);
                    match Mode::Any.reduce(
                        option
                            .any_axis
                            .iter()
                            .map(|axis| values?.get(axis).map(|n| *n >= min)),
                    ) {
                        Some(true) => (),
                        Some(false) => continue,
                        None => {
                            let missing: Vec<_> = option
                                .any_axis
                                .iter()
                                .filter(|axis| !values.is_some_and(|map| map.contains_key(*axis)))
                                .collect();
                            unresolved.insert(key, json!({"missing":missing,"minimum":min}));
                            continue;
                        }
                    }
                }
                allowed.insert(
                    key.as_str(),
                    json!({"label":option.label,"variants":variants}),
                );
            }
            let Some((id, when, key, variant)) = choices.next() else {
                return Some(
                    json!({"obtained":obtained,"next":{"id":[source,rank],"label":label,
                    "allowed":allowed,"unresolved":unresolved,"alternative":alternative}}),
                );
            };
            if id != source || *when != rank {
                return None;
            }
            if alternative == Some(key.as_str()) {
                if variant.is_some() {
                    return None;
                }
            } else {
                let variants = allowed.get(key.as_str())?["variants"].as_array()?;
                if variant
                    .as_ref()
                    .map_or(!variants.is_empty(), |v| !variants.iter().any(|n| n == v))
                {
                    return None;
                }
            }
            obtained.push((id.clone(), rank, key.clone(), variant.clone()));
        }
        choices
            .next()
            .is_none()
            .then(|| json!({"obtained":obtained,"complete":true}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn crew() -> Elections {
        serde_json::from_value(json!({
    "progression":"base","grants":"base","pending":{},
    "awards":{
      "yard":{"kind":"fixed","owner":"yard","label":"Yard","choice":"rescue","variant":"sea"},
      "line":{"kind":"origin","owner":"crew","label":"Crew","category":"craft"},
      "seat":{"kind":"rank","owner":"pilot","track":"pilot","anchor":"a","label":"Seat","ranks":[2,5],"category":null}
    },
    "options":{
      "rescue":{"label":"Rescue","category":"craft","level":0,"features":[],"any_axis":[],"repeat":true,"variants":["air","sea"]},
      "lift":{"label":"Lift","category":"air","level":2,"features":[["pilot","b"]],"any_axis":["focus","speed"],"minimum":4,"repeat":false,"variants":[]},
      "winch":{"label":"Winch","category":"craft","level":1,"features":[],"any_axis":[],"repeat":true,"variants":[]}
    }})).unwrap()
    }
    #[test]
    fn qualify_when_earned() {
        let data = crew();
        let track = json!({"pending":false,"occurrences":[{"rank":1,"anchor":"b"},{"rank":2,"anchor":"a","owner":"pilot"},{"rank":5,"anchor":"a","owner":"pilot"}]});
        let mut q:Request=serde_json::from_value(json!({"owner":"pilot","level":5,"background":"yard","lineage":"crew","observations":[[5,{"speed":6}]],"chosen":[]})).unwrap();
        let ask = |q: &Request| {
            data.resolve(
                q,
                &json!({"pilot":track}),
                &Clock::from([("pilot".into(), (1..=5).collect())]),
            )
        };
        assert_eq!(
            ask(&q).unwrap()["next"]["allowed"]["rescue"]["variants"],
            json!(["air"])
        );
        q.chosen
            .push(("line".into(), 0, "rescue".into(), Some("air".into())));
        assert_eq!(ask(&q).unwrap()["next"]["unresolved"]["lift"]["minimum"], 4);
        q.chosen.push(("seat".into(), 2, "lift".into(), None));
        assert!(ask(&q).is_none());
        q.observations
            .push((2, BTreeMap::from([("focus".into(), 4)])));
        let next = ask(&q).unwrap();
        assert_eq!(next["next"]["id"], json!(["seat", 5]));
        assert_eq!(next["next"]["allowed"].as_object().unwrap().len(), 1);
        q.chosen.push(("seat".into(), 5, "winch".into(), None));
        assert_eq!(ask(&q).unwrap()["complete"], true);
        q.chosen.swap(1, 2);
        assert!(ask(&q).is_none());
        q.chosen.clear();
        q.observations.push((2, BTreeMap::new()));
        assert!(ask(&q).is_none());
    }

    #[test]
    fn eligibility_reads_the_acquired_prefix_across_sources() {
        let mut data = crew();
        let lift = data.options.get_mut("lift").unwrap();
        lift.features = vec![("engineer".into(), "b".into())];
        lift.level = 3;
        let track = json!({"pilot":{"pending":false,"occurrences":[{"rank":1,"anchor":"b"},
           {"rank":2,"anchor":"a","owner":"pilot"}]},
           "engineer":{"pending":false,"occurrences":[{"rank":1,"anchor":"b"}]}});
        let mut q: Request = serde_json::from_value(json!({"owner":"pilot","level":3,
            "background":"yard","observations":[[3,{"focus":5}]],"chosen":[]}))
        .unwrap();
        let query = |q: &Request, seats: Vec<usize>, other| {
            data.resolve(
                q,
                &track,
                &Clock::from([("pilot".into(), seats), ("engineer".into(), vec![other])]),
            )
        };
        let result = query(&q, vec![1, 3], 2).unwrap();
        assert_eq!(result["next"]["id"], json!(["seat", 3]));
        assert!(result["next"]["allowed"].get("lift").is_some());
        assert!(query(&q, vec![1, 2], 3).is_none());
        q.observations[0].0 = 2;
        assert!(query(&q, vec![1, 2], 3).unwrap()["next"]["allowed"]
            .get("lift")
            .is_none());
        data.options.get_mut("lift").unwrap().level = 2;
        let early = Clock::from([("pilot".into(), vec![1, 2]), ("engineer".into(), vec![3])]);
        assert!(data.resolve(&q, &track, &early).unwrap()["next"]["allowed"]
            .get("lift")
            .is_none());
    }
}
