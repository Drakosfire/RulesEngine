//! Immutable progression coordinates and prospective score checks. These confer no ownership or permission.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[path = "accounts.rs"]
mod accounts;
#[path = "acquisition.rs"]
mod acquisition;
#[path = "advances.rs"]
pub mod advances;
#[path = "allowances.rs"]
mod allowances;
#[path = "elections.rs"]
pub mod elections;
#[path = "payments.rs"]
mod payments;
#[path = "scores.rs"]
pub mod scores;
#[path = "skills.rs"]
pub mod skills;
const ALLOWANCE_PIN: &str = "8b38556ef0b39b51baad100d73debb2b3ce9ff90009ee76b731c825bfedb680d";
#[path = "alternatives.rs"]
mod alternatives;
#[path = "branches.rs"]
mod branches;
#[path = "capacity.rs"]
mod capacity;
#[path = "collections.rs"]
mod collections;
#[path = "equipment_training.rs"]
mod equipment_training;
#[path = "fixed.rs"]
mod fixed;
#[path = "growth.rs"]
mod growth;
#[path = "offsets.rs"]
mod offsets;
#[path = "option_contributions.rs"]
mod option_contributions;
#[path = "ranked_selection.rs"]
mod ranked_selection;
#[path = "training.rs"]
mod training;
const TRAINING_PIN: &str = "e6a99904b8da18e1cf6fb9f1a75e4e1d1f359f0bd69f7017029ad50dc715a352";
#[path = "selection.rs"]
mod selection;

const GROWTH_PIN: &str = "31a43165ff56357ae394f8f5a5c86915759efc6e9850aba3ff6e96ecb773bea3";
const BRANCH_PIN: &str = "6de76a40e5d988ea7aef13138a6fb482c03b38fdd6243ed8b55257d598808cd4";
const CHANGE_PIN: &str = "09a667bc28dc0e5716e0e1ffe775b3d13e46bfdfabe1ed1e054e6c9a328cd166";
const SELECTION_PIN: &str = "fcc1bd36809a1579315d2f8f79c694d5cf92215027607f676ec0ce109725bc14";

const POOL_PIN: &str = "efaee9509ebf20fdbf184ae1bc49242fdff9297f12c2b53456f63783245a1766";
const PIN: &str = "31703a00ee6a583bc355907eaaf820756daa630f70428d9722ad49fffd069ef5";

const ENTRY_PIN: &str = "8dea94f04dbc2bbb76f0ea1a946bb087a02fd5a9a39cb493ecc6558341adb76f";

#[derive(Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Mode {
    All,
    Any,
}

impl Mode {
    // One decisive observation settles a group even with missing inputs.
    fn reduce(self, values: impl Iterator<Item = Option<bool>>) -> Option<bool> {
        let decisive = matches!(self, Self::Any);
        let mut result = Some(!decisive);
        for value in values {
            if value == Some(decisive) {
                return value;
            }
            if value.is_none() {
                result = None;
            }
        }
        result
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clause {
    mode: Mode,
    fields: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    scope: String,
    minimum: i32,
    clauses: BTreeMap<String, Clause>,
}

impl Entry {
    fn evaluate<T>(
        &self,
        held: &BTreeMap<String, T>,
        scores: &BTreeMap<String, i32>,
        at_cap: bool,
    ) -> Value {
        let mut checks = BTreeMap::new();
        let mut outcomes = BTreeMap::new();
        for (key, clause) in &self.clauses {
            let met = clause.mode.reduce(
                clause
                    .fields
                    .iter()
                    .map(|f| scores.get(f).map(|v| *v >= self.minimum)),
            );
            checks.insert(
                key,
                json!({"mode":clause.mode,"fields":clause.fields,"met":met}),
            );
            outcomes.insert(key, met);
        }
        let current = Mode::All.reduce(held.keys().map(|key| outcomes[key]));
        let mut candidates = BTreeMap::new();
        if !at_cap {
            for (key, outcome) in outcomes {
                if !held.contains_key(key) {
                    candidates.insert(key, Mode::All.reduce([current, outcome].into_iter()));
                }
            }
        }
        json!({"minimum":self.minimum,"checks":checks,"candidates":candidates,"at_cap":at_cap})
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Level {
    threshold: u64,
    bonus: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Track {
    table: String,
    rows: Vec<BTreeMap<String, Option<String>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progression {
    #[serde(skip)]
    fixed: Option<Vec<fixed::Grant>>,
    #[serde(skip)]
    collections: Option<Vec<collections::Rule>>,
    #[serde(skip)]
    alternatives: Option<BTreeMap<String, alternatives::Group>>,
    #[serde(skip)]
    equipment_training: Option<equipment_training::Terms>,
    #[serde(skip)]
    ranked_selection: Option<ranked_selection::Domains>,
    #[serde(skip)]
    contributions: Option<option_contributions::Terms>,
    #[serde(skip)]
    offsets: Option<offsets::Terms>,
    #[serde(skip)]
    accounts: Option<accounts::Accounts>,
    #[serde(skip)]
    payments: Option<payments::Payments>,
    aggregate: String,
    levels: Vec<Level>,
    tracks: BTreeMap<String, Track>,
    entry: Option<Entry>,
    pools: Option<capacity::Pools>,
    selection: Option<selection::Selection>,
    branches: Option<branches::Schedules>,
    growth: Option<growth::Profile>,
    training: Option<training::Profile>,
    allowances: Option<allowances::Allowances>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, untagged)]
enum Request {
    Path {
        ranks: Vec<(String, usize)>,
        total: usize,
        path: acquisition::Path,
    },
    Limits {
        ranks: Vec<(String, usize)>,
        total: usize,
        allowances: bool,
    },
    Training {
        ranks: Vec<(String, usize)>,
        total: usize,
        training: training::Observation,
    },
    Growth {
        ranks: Vec<(String, usize)>,
        total: usize,
        growth: growth::Observation,
    },
    Options {
        ranks: Vec<(String, usize)>,
        total: usize,
        branch_options: bool,
    },
    Milestones {
        ranks: Vec<(String, usize)>,
        total: usize,
        branches: Vec<(String, String)>,
    },
    Accounts {
        ranks: Vec<(String, usize)>,
        total: usize,
        accounts: accounts::Observation,
    },
    Payment {
        ranks: Vec<(String, usize)>,
        total: usize,
        payment: selection::Observation,
        tiers: Vec<u32>,
    },
    Membership {
        ranks: Vec<(String, usize)>,
        total: usize,
        membership: selection::Observation,
    },
    Offsets {
        ranks: Vec<(String, usize)>,
        total: usize,
        offsets: BTreeMap<String, usize>,
    },
    Contributions {
        ranks: Vec<(String, usize)>,
        total: usize,
        contributions: option_contributions::Observed,
    },
    RankedSelection {
        ranks: Vec<(String, usize)>,
        total: usize,
        ranked_selection: ranked_selection::Observation,
    },
    EquipmentTraining {
        ranks: Vec<(String, usize)>,
        total: usize,
        equipment_training: equipment_training::Observation,
    },
    Alternatives {
        ranks: Vec<(String, usize)>,
        total: usize,
        alternatives: alternatives::Inquiry,
    },
    Collection {
        ranks: Vec<(String, usize)>,
        total: usize,
        collection: collections::Inquiry,
    },
    Fixed {
        ranks: Vec<(String, usize)>,
        total: usize,
        fixed_choices: Vec<(String, String)>,
    },
    Roster {
        ranks: Vec<(String, usize)>,
        total: usize,
        roster: selection::Roster,
    },
    FreeRevise {
        ranks: Vec<(String, usize)>,
        total: usize,
        free_proposal: selection::Proposal,
    },
    FreeWindows {
        ranks: Vec<(String, usize)>,
        total: usize,
        free_windows: bool,
    },
    Revise {
        ranks: Vec<(String, usize)>,
        total: usize,
        proposal: selection::Proposal,
    },
    Windows {
        ranks: Vec<(String, usize)>,
        total: usize,
        windows: bool,
    },
    Choices {
        ranks: Vec<(String, usize)>,
        total: usize,
        selection: bool,
    },
    Pools {
        ranks: Vec<(String, usize)>,
        total: usize,
        pools: bool,
    },
    Entry {
        ranks: Vec<(String, usize)>,
        total: usize,
        scores: BTreeMap<String, i32>,
    },
    Points {
        points: u64,
    },
    Ranks {
        ranks: Vec<(String, usize)>,
        total: usize,
    },
}

impl Progression {
    pub fn admit(raw: &str) -> Option<Self> {
        let hash = format!("{:x}", Sha256::digest(raw.as_bytes()));
        if hash != PIN
            && hash != ENTRY_PIN
            && hash != POOL_PIN
            && hash != SELECTION_PIN
            && hash != CHANGE_PIN
            && hash != BRANCH_PIN
            && hash != GROWTH_PIN
            && hash != TRAINING_PIN
            && hash != ALLOWANCE_PIN
        {
            return None;
        }
        let mut program: Value = serde_json::from_str(raw).ok()?;
        if program["schema"] != "h4.action/1"
            || program["held"] != json!([])
            || program["ports"].as_object()?.len() != 1
        {
            return None;
        }
        Self::parse(program["ports"]["progression"].take())
    }

    fn parse(body: Value) -> Option<Self> {
        let profile: Self = serde_json::from_value(body).ok()?;
        if profile.aggregate != "sum"
            || profile.levels.first()?.threshold != 0
            || profile
                .levels
                .windows(2)
                .any(|w| w[0].threshold >= w[1].threshold)
            || profile.tracks.is_empty()
            || profile.tracks.iter().any(|(k, t)| {
                k.is_empty() || t.table.is_empty() || t.rows.len() != profile.levels.len()
            })
        {
            return None;
        }
        if let Some(entry) = &profile.entry {
            if entry.scope != "all_held_and_new"
                || !entry.clauses.keys().eq(profile.tracks.keys())
                || entry.clauses.values().any(|clause| {
                    clause.fields.is_empty()
                        || clause.fields.iter().any(|f| f.trim().is_empty())
                        || clause.fields.iter().collect::<BTreeSet<_>>().len()
                            != clause.fields.len()
                })
            {
                return None;
            }
        }
        if let Some(pools) = &profile.pools {
            pools.validate(&profile.tracks, profile.levels.len())?;
        }
        if let Some(choices) = &profile.selection {
            choices.validate(&profile.tracks, profile.pools.as_ref()?)?;
        }
        if let Some(schedules) = &profile.branches {
            schedules.validate(&profile.tracks)?;
        }
        if let Some(profile_growth) = &profile.growth {
            profile_growth.validate(&profile.tracks)?;
        }
        if let Some(training) = &profile.training {
            profile.growth.as_ref()?;
            training.validate(&profile.tracks)?;
        }
        if let Some(limits) = &profile.allowances {
            limits.validate(&profile.tracks)?;
        }
        Some(profile)
    }

    // Validate the complete coordinate once. Derive local ranks and maxima
    // from that same input before resolving any payment.
    pub fn quantities(&self, context: Value) -> Option<Value> {
        context.as_object()?;
        let Request::Ranks { ranks, total } = serde_json::from_value(context.clone()).ok()? else {
            return None;
        };
        let mut query = context;
        query["allowances"] = json!(true);
        let mut limits = self.lookup(query)?;
        let ranks: BTreeMap<_, _> = ranks.into_iter().collect();
        for v in limits.as_object_mut()?.values_mut() {
            let rank = *ranks.get(v["owner"].as_str()?)?;
            v["rank"] = json!(rank);
        }
        Some(
            json!({"total":total,"bonus":self.levels.get(total.checked_sub(1)?)?.bonus,"limits":limits}),
        )
    }

    pub fn attach_free_changes(&mut self, raw: &str, rank_digest: &str) -> Option<()> {
        if format!("{:x}", Sha256::digest(raw.as_bytes()))
            != "5ea98cc319d9ad4227d39f90714edcaebbb1e7c9bcc199c910bf0098355524bb"
        {
            return None;
        }
        let mut program: Value = serde_json::from_str(raw).ok()?;
        if program["schema"] != "h4.action/1"
            || program["held"] != json!([])
            || program["ports"].as_object()?.len() != 1
            || program["ports"]["free_changes"]["progression"] != rank_digest
        {
            return None;
        }
        self.selection
            .as_mut()?
            .attach(program["ports"]["free_changes"]["rules"].take())
    }

    pub fn lookup(&self, input: Value) -> Option<Value> {
        input.as_object()?;
        let query: Request = serde_json::from_value(input).ok()?;
        let scores = match &query {
            Request::Entry { scores, .. } => Some(scores),
            _ => None,
        };
        let mut local = BTreeMap::new();
        let total = match &query {
            Request::Points { points } => {
                self.levels.partition_point(|row| row.threshold <= *points)
            }
            Request::Path { ranks, total, .. }
            | Request::Limits { ranks, total, .. }
            | Request::Training { ranks, total, .. }
            | Request::Growth { ranks, total, .. }
            | Request::Options { ranks, total, .. }
            | Request::Milestones { ranks, total, .. }
            | Request::Accounts { ranks, total, .. }
            | Request::Payment { ranks, total, .. }
            | Request::Membership { ranks, total, .. }
            | Request::Offsets { ranks, total, .. }
            | Request::Contributions { ranks, total, .. }
            | Request::RankedSelection { ranks, total, .. }
            | Request::EquipmentTraining { ranks, total, .. }
            | Request::Alternatives { ranks, total, .. }
            | Request::Collection { ranks, total, .. }
            | Request::Fixed { ranks, total, .. }
            | Request::Roster { ranks, total, .. }
            | Request::FreeRevise { ranks, total, .. }
            | Request::FreeWindows { ranks, total, .. }
            | Request::Revise { ranks, total, .. }
            | Request::Windows { ranks, total, .. }
            | Request::Choices { ranks, total, .. }
            | Request::Pools { ranks, total, .. }
            | Request::Ranks { ranks, total }
            | Request::Entry { ranks, total, .. } => {
                let total = *total;
                if total == 0 || total > self.levels.len() || ranks.len() > self.tracks.len() {
                    return None;
                }
                let mut sum = 0usize;
                for (key, rank) in ranks {
                    sum = sum.checked_add(*rank)?;
                    let row = self.tracks.get(key)?.rows.get(rank.checked_sub(1)?)?;
                    if local.insert(key.clone(), row).is_some() {
                        return None;
                    }
                }
                if sum != total {
                    return None;
                }
                total
            }
        };
        if let Request::Path { ranks, path, .. } = &query {
            return self.acquisition(ranks, total, path);
        }
        if let Request::Limits { allowances, .. } = &query {
            if !allowances {
                return None;
            }
            return self.allowances.as_ref()?.lookup(&local);
        }
        if let Request::Training {
            ranks, training, ..
        } = &query
        {
            return self.training.as_ref()?.lookup(
                ranks,
                training,
                &self.growth.as_ref()?.modifiers,
                self.levels.get(total.checked_sub(1)?)?.bonus,
            );
        }
        if let Request::Growth { ranks, growth, .. } = &query {
            return self.growth.as_ref()?.lookup(ranks, growth);
        }
        if let Request::Options {
            ranks,
            branch_options,
            ..
        } = &query
        {
            if !branch_options {
                return None;
            }
            return self.branches.as_ref()?.options(ranks);
        }
        if let Request::Milestones {
            ranks, branches, ..
        } = &query
        {
            return self.branches.as_ref()?.lookup(ranks, branches);
        }
        if let Request::Accounts {
            ranks, accounts, ..
        } = &query
        {
            let capacities = self.pools.as_ref()?.lookup(ranks, &local)?;
            return self.accounts.as_ref()?.project(capacities, accounts);
        }
        if let Request::Membership {
            ranks, membership, ..
        }
        | Request::Payment {
            ranks,
            payment: membership,
            ..
        } = &query
        {
            let pools = self.pools.as_ref()?;
            let bonus = self.levels.get(total.checked_sub(1)?)?.bonus;
            let values = self.offsets.as_ref()?.observe(
                ranks,
                &membership.scores,
                &self.training.as_ref()?.axes,
                &self.growth.as_ref()?.modifiers,
                bonus,
            )?;
            let result = self
                .selection
                .as_ref()?
                .membership(pools, &local, membership, &values, bonus, ranks)?;
            if let Request::Payment { tiers, .. } = &query {
                return self.payments.as_ref()?.project(result, tiers);
            }
            return Some(result);
        }
        if let Request::Offsets { ranks, offsets, .. } = &query {
            return self.offsets.as_ref()?.observe(
                ranks,
                offsets,
                &self.training.as_ref()?.axes,
                &self.growth.as_ref()?.modifiers,
                self.levels.get(total.checked_sub(1)?)?.bonus,
            );
        }
        if let Request::Contributions {
            ranks,
            contributions,
            ..
        } = query
        {
            return self.contributions(&ranks, &local, contributions);
        }
        if let Request::RankedSelection {
            ranks,
            ranked_selection,
            ..
        } = query
        {
            return self.ranked_selection(ranks.as_slice(), total, ranked_selection);
        }
        if let Request::EquipmentTraining {
            ranks,
            equipment_training,
            ..
        } = query
        {
            return self.equipment_training(ranks.as_slice(), equipment_training);
        }
        if let Request::Alternatives {
            ranks,
            alternatives,
            ..
        } = &query
        {
            return self.alternatives(ranks, alternatives);
        }
        if let Request::Collection {
            ranks, collection, ..
        } = &query
        {
            return self.collection(ranks, collection);
        }
        if let Request::Fixed {
            ranks,
            fixed_choices,
            ..
        } = &query
        {
            return self.fixed_choices(ranks, fixed_choices);
        }
        if let Request::Roster { roster, .. } = &query {
            return self
                .selection
                .as_ref()?
                .roster(roster, self.pools.as_ref()?, &local);
        }
        if let Request::Revise {
            ranks, proposal, ..
        }
        | Request::FreeRevise {
            ranks,
            free_proposal: proposal,
            ..
        } = &query
        {
            return self.selection.as_ref()?.revise(
                proposal,
                matches!(query, Request::FreeRevise { .. }),
                ranks,
                &self.tracks,
                self.pools.as_ref()?,
            );
        }
        if let Request::Windows { windows, .. }
        | Request::FreeWindows {
            free_windows: windows,
            ..
        } = &query
        {
            if !windows {
                return None;
            }
            return self
                .selection
                .as_ref()?
                .windows(&local, matches!(query, Request::FreeWindows { .. }));
        }
        if let Request::Choices { selection, .. } = &query {
            if !selection {
                return None;
            }
            return self
                .selection
                .as_ref()?
                .lookup(self.pools.as_ref()?, &local);
        }
        if let Request::Pools { ranks, pools, .. } = &query {
            if !pools {
                return None;
            }
            return self.pools.as_ref()?.lookup(ranks, &local);
        }
        if let Some(values) = scores {
            return Some(
                self.entry
                    .as_ref()?
                    .evaluate(&local, values, total == self.levels.len()),
            );
        }
        let row = self.levels.get(total.checked_sub(1)?)?;
        Some(json!({"total":total,"threshold":row.threshold,"bonus":row.bonus,"tracks":local}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> Value {
        json!({"aggregate":"sum","levels":[{"threshold":0,"bonus":1},{"threshold":7,"bonus":4},{"threshold":10,"bonus":6}],
      "tracks":{"alpha":{"table":"A","rows":[{"p":null},{"p":"x"},{"p":"z"}]},"beta":{"table":"B","rows":[{"q":"1"},{"q":"3"},{"q":"7"}]}}})
    }
    #[test]
    fn independent_rank_limits() {
        let mut data = example();
        data["tracks"]["alpha"]["rows"] = json!([{"fuel":null},{"fuel":"3"},{"fuel":"6"}]);
        data["tracks"]["beta"]["rows"] = json!([{"fuel":"2"},{"fuel":"4"},{"fuel":"8"}]);
        let query = json!({"ranks":[["beta",1],["alpha",2]],"total":3,"allowances":true});
        assert!(Progression::parse(data.clone())
            .unwrap()
            .lookup(query.clone())
            .is_none());
        data["allowances"] = json!({"pilot":{"owner":"alpha","rank":2,"column":"fuel"},"crew":{"owner":"beta","rank":1,"column":"fuel"}});
        let p = Progression::parse(data.clone()).unwrap();
        assert_eq!(
            p.lookup(query).unwrap(),
            json!({"pilot":{"owner":"alpha","column":"fuel","capacity":3},"crew":{"owner":"beta","column":"fuel","capacity":2}})
        );
        assert_eq!(
            p.lookup(json!({"ranks":[["alpha",1]],"total":1,"allowances":true})),
            Some(json!({}))
        );
        for bad in [json!(false), json!(null), json!("true")] {
            assert!(p
                .lookup(json!({"ranks":[["beta",1]],"total":1,"allowances":bad}))
                .is_none());
        }
        for bad in [
            json!("0"),
            json!("+1"),
            json!("02"),
            json!("65536"),
            json!(null),
        ] {
            let mut changed = data.clone();
            changed["tracks"]["alpha"]["rows"][1]["fuel"] = bad;
            assert!(Progression::parse(changed).is_none());
        }
        data["allowances"]["pilot"]["rank"] = json!(1);
        assert!(Progression::parse(data).is_none());
    }
    #[test]
    fn split_and_total() {
        let p = Progression::parse(example()).unwrap();
        let request = json!({"ranks":[["alpha",1],["beta",2]],"total":3});
        let result = p.lookup(request.clone()).unwrap();
        assert_eq!(
            result,
            json!({"total":3,"threshold":10,"bonus":6,"tracks":{"alpha":{"p":null},"beta":{"q":"3"}}})
        );
        assert_eq!(
            p.lookup(json!({"ranks":[["beta",2],["alpha",1]],"total":3}))
                .unwrap(),
            result
        );
        for (points, total) in [(0, 1), (6, 1), (7, 2), (9, 2), (10, 3), (100, 3)] {
            let answer = p.lookup(json!({"points":points})).unwrap();
            assert_eq!(answer["total"], total);
            assert_eq!(answer["tracks"], json!({}));
        }
        assert_eq!(p.lookup(request).unwrap(), result);
    }
    #[test]
    fn no_guessing() {
        let p = Progression::parse(example()).unwrap();
        for bad in [
            json!([1]),
            json!({"points":1,"total":1,"ranks":[["alpha",1]]}),
            json!({"points":-1}),
            json!({"points":2.1}),
            json!({"points":0,"grant":true}),
            json!({"ranks":[],"total":0}),
        ] {
            assert!(p.lookup(bad).is_none());
        }
        for ranks in [
            json!([["beta", 1], ["beta", 1]]),
            json!([["a", 2]]),
            json!([["alpha", 1]]),
            json!([["alpha", 0], ["beta", 2]]),
            json!([["alpha", true]]),
        ] {
            assert!(p.lookup(json!({"ranks":ranks,"total":2})).is_none());
        }
        let mut config = example();
        config["levels"][2]["threshold"] = json!(7);
        assert!(Progression::parse(config).is_none());
        assert!(Progression::admit(&example().to_string()).is_none());
    }

    fn extended() -> Value {
        let mut program = example();
        program["entry"] = json!({"scope":"all_held_and_new","minimum":-2,"clauses":{
            "alpha":{"mode":"any","fields":["oak","elm"]},
            "beta":{"mode":"all","fields":["ash","yew"]}
        }});
        program
    }

    #[test]
    fn check_first_entry_before_acquisition_and_skip_returns() {
        let p = Progression::parse(extended()).unwrap();
        let mut q = json!({"ranks":[["beta",1],["alpha",2]],"total":3,
            "path":{"order":["alpha","beta","alpha"],"observations":[[2,{"oak":-2,"ash":-1,"yew":0}]]}});
        let answer = p.lookup(q.clone()).unwrap();
        assert_eq!(
            answer["steps"],
            json!([[1, "alpha", 1, 1], [2, "beta", 1, 4], [3, "alpha", 2, 6]])
        );
        assert_eq!(answer["entries"].as_array().unwrap().len(), 1);
        assert_eq!(answer["entries"][0]["met"], true);
        assert_eq!(answer["entries"][0]["level"], 2);
        assert_eq!(answer["minimum"], -2);
        assert_eq!(answer["entries"][0]["checks"]["beta"]["mode"], "all");
        q["path"]["observations"] = json!([]);
        assert_eq!(
            p.lookup(q.clone()).unwrap()["entries"][0]["met"],
            Value::Null
        );
        q["path"]["observations"] = json!([[2,{"oak":-3,"elm":-3}]]);
        assert_eq!(p.lookup(q.clone()).unwrap()["entries"][0]["met"], false);
        assert!(Progression::parse(example())
            .unwrap()
            .lookup(q.clone())
            .is_none());
        for bad in [
            json!([]),
            json!(["alpha", "alpha", "alpha"]),
            json!(["alpha", "beta", "beta"]),
            json!(["alpha", "unknown", "alpha"]),
        ] {
            let mut bad_q = q.clone();
            bad_q["path"]["order"] = bad;
            assert!(p.lookup(bad_q).is_none());
        }
        for bad in [
            json!([[1,{"oak":2}]]),
            json!([[3,{"oak":2}]]),
            json!([[2, {}]]),
            json!([[2,{"alien":4}]]),
            json!([[2,{"oak":1}],[2,{"oak":1}]]),
            json!([[2,{"oak":true}]]),
        ] {
            q["path"]["observations"] = bad;
            assert!(p.lookup(q.clone()).is_none());
        }
    }

    #[test]
    fn prospective_only() {
        let p = Progression::parse(extended()).unwrap();
        let old = Progression::parse(example()).unwrap();
        let mut query = json!({"ranks":[["alpha",1]],"total":1});
        assert_eq!(p.lookup(query.clone()), old.lookup(query.clone()));
        query["scores"] = json!({"oak":-2,"ash":-1,"yew":0});
        assert!(old.lookup(query.clone()).is_none());
        let yes = p.lookup(query.clone()).unwrap();
        assert_eq!(yes["candidates"], json!({"beta":true}));
        assert_eq!(
            yes["checks"]["alpha"],
            json!({"met":true,"fields":["oak","elm"],"mode":"any"})
        );
        for (values, outcome) in [
            (json!({"oak":-3,"ash":-2,"yew":0}), Value::Null),
            (json!({"oak":-2,"ash":-2}), Value::Null),
            (json!({"oak":-3,"elm":-3}), json!(false)),
            (json!({"yew":-3}), json!(false)),
        ] {
            query["scores"] = values;
            assert_eq!(
                p.lookup(query.clone()).unwrap()["candidates"],
                json!({"beta":outcome})
            );
        }
        query["total"] = json!(3);
        query["ranks"] = json!([["alpha", 3]]);
        let capped = p.lookup(query).unwrap();
        assert_eq!(capped["at_cap"], json!(true));
        assert_eq!(capped["candidates"], json!({}));
    }

    #[test]
    fn entry_validation() {
        let p = Progression::parse(extended()).unwrap();
        for scores in [
            Value::Null,
            json!([]),
            json!({"elm":true}),
            json!({"elm":4.5}),
            json!({"oak":"2"}),
        ] {
            assert!(p
                .lookup(json!({"ranks":[["alpha",1]],"total":1,"scores":scores}))
                .is_none());
        }
        for (path, bad) in [
            ("/entry/scope", json!("new")),
            ("/entry/clauses", json!({})),
            ("/entry/clauses/alpha/mode", json!("one")),
            ("/entry/clauses/alpha/fields", json!([])),
            ("/entry/clauses/beta/fields", json!(["", "x"])),
            ("/entry/clauses/beta/fields", json!(["x", "x"])),
        ] {
            let mut program = extended();
            *program.pointer_mut(path).unwrap() = bad;
            assert!(Progression::parse(program).is_none());
        }
    }

    #[test]
    fn observations_keep_sources_separate_without_a_change_event() {
        let mut p = capacity();
        p["selection"] = json!({"labels":{"x":"Rope","y":"Wire","z":"Drum","t":"Sand","v":"Stone"},
        "sources":{
          "alpha":{"prepared":"p","requires_collection":true,"options":{"x":1,"y":2},"holds":{"t":"missing_row"}},
          "beta":{"prepared":"q","requires_collection":false,"options":{"x":1},"holds":{}},
          "other":{"prepared":"u","cantrips":"v","requires_collection":false,"options":{"y":2,"z":0,"v":0},"holds":{}}
        }});
        let model = Progression::parse(p).unwrap();
        let mut q = json!({"ranks":[["alpha",1],["other",2]],"total":3,
          "roster":{"source":"other","cantrips":["z","v"],"prepared":{"selected":["y"]}}});
        assert_eq!(
            model.lookup(q.clone()).unwrap(),
            json!({"source":"other",
          "cantrips":[{"id":"v","label":"Stone","tier":0},{"id":"z","label":"Drum","tier":0}],
          "prepared":[{"id":"y","label":"Wire","tier":2}]})
        );
        for free in [
            json!(["v", "v"]),
            json!(["z"]),
            json!(["y", "v"]),
            json!(["v", "x"]),
        ] {
            q["roster"]["cantrips"] = free;
            assert!(model.lookup(q.clone()).is_none());
        }
        q["roster"] = json!({"source":"alpha","cantrips":[],"prepared":{"selected":["x"],"collection":["x"]}});
        assert!(model.lookup(q.clone()).is_some());
        for set in [
            json!({"selected":["x"]}),
            json!({"selected":["y"],"collection":["y"]}),
            json!({"selected":["x"],"collection":["x","t"]}),
            json!({"selected":["x"],"collection":[]}),
        ] {
            q["roster"]["prepared"] = set;
            assert!(model.lookup(q.clone()).is_none());
        }
    }

    #[test]
    fn proposal_checks_distinct_observed_sets_at_each_local_rank() {
        let mut p = capacity();
        p["selection"] = json!({"labels":{"x":"Rope","y":"Wire","z":"Drum","t":"Sand"},
        "changes":{"alpha":{"event":"refresh","limit":"all"},"beta":{"event":"advance","limit":"one"},"other":{"event":"advance","limit":"one"}},
        "sources":{
         "alpha":{"prepared":"p","requires_collection":true,"options":{"x":1,"y":1},"holds":{"t":"missing_row"}},
         "beta":{"prepared":"q","requires_collection":false,"options":{"x":1,"y":1,"t":1},"holds":{}},
         "other":{"prepared":"u","cantrips":"v","requires_collection":false,"options":{"y":2,"z":0},"holds":{}}
        }});
        let model = Progression::parse(p.clone()).unwrap();
        let mut q = json!({"ranks":[["alpha",2],["beta",1]],"total":3,
          "proposal":{"source":"alpha","moment":"refresh",
            "before":{"selected":["x"],"collection":["x"]},
            "after":{"selected":["y"],"collection":["y"]}}});
        let run = |v: &Value| model.lookup(v.clone());
        assert_eq!(
            run(&q).unwrap(),
            json!({"within_limit":true,"allowance":1,"growth":0,"removed":1})
        );
        q["proposal"]["moment"] = json!("advance");
        assert_eq!(run(&q).unwrap()["within_limit"], false);
        for after in [
            json!({"selected":["y"]}),
            json!({"selected":["y"],"collection":["x"]}),
            json!({"selected":["x"],"collection":["x","x"]}),
            json!({"selected":["t"],"collection":["t"]}),
            json!({"selected":["x","x"],"collection":["x"]}),
        ] {
            q["proposal"]["after"] = after;
            assert!(run(&q).is_none());
        }
        let advance = json!({"ranks":[["beta",2]],"total":2,"proposal":{
           "source":"beta","moment":"advance","before":{"selected":["x"]},
           "after":{"selected":["x","t","y"]}}});
        assert_eq!(
            run(&advance).unwrap(),
            json!({"within_limit":true,"allowance":1,"growth":2,"removed":0})
        );
        p["selection"]["changes"]
            .as_object_mut()
            .unwrap()
            .remove("beta");
        assert!(Progression::parse(p).is_none());
    }

    #[test]
    fn source_choices_do_not_combine() {
        let mut p = capacity();
        p["selection"] = json!({"labels":{"x":"Rope","y":"Wire","z":"Drum","t":"Sand"},
        "sources":{
         "alpha":{"prepared":"p","requires_collection":true,"options":{"x":1,"y":2},"holds":{"t":"missing_row"}},
         "beta":{"prepared":"q","requires_collection":false,"options":{"x":1},"holds":{}},
         "other":{"prepared":"u","cantrips":"v","requires_collection":false,"options":{"y":2,"z":0},"holds":{}}
        }});
        let profile = Progression::parse(p.clone()).unwrap();
        let query =
            json!({"ranks":[["alpha",1],["beta",1],["other",1]],"total":3,"selection":true});
        let output = profile.lookup(query.clone()).unwrap();
        let s = &output["sources"];
        assert_eq!(s["alpha"]["options"]["x"][2], "collection");
        assert_eq!(s["alpha"]["options"]["t"][2], "missing_row");
        assert_eq!(s["alpha"]["options"]["y"][2], "higher");
        assert_eq!(s["beta"]["options"]["x"][2], "ordinary");
        assert_eq!(s["other"]["options"]["z"][2], "cantrip");
        assert_eq!(s["other"]["options"]["y"][2], "higher");
        assert!(Progression::parse(capacity())
            .unwrap()
            .lookup(query)
            .is_none());
        for (field, value) in [
            ("holds", json!({"x":"missing_row"})),
            ("holds", json!({"t":"invented"})),
            ("prepared", json!("bad")),
            ("options", json!({"x":0})),
            ("options", json!({"alien":1})),
        ] {
            let mut bad = p.clone();
            bad["selection"]["sources"]["alpha"][field] = value;
            assert!(Progression::parse(bad).is_none());
        }
    }

    #[test]
    fn independent_group_growth_and_removal() {
        let mut p = capacity();
        p["selection"] = json!({"labels":{"x":"Rope","y":"Wire","z":"Drum","t":"Sand","v":"Stone","w":"Iron"},
        "changes":{"alpha":{"event":"advance","limit":"one"},"beta":{"event":"advance","limit":"one"},"other":{"event":"refresh","limit":"all"}},
        "sources":{
            "alpha":{"prepared":"p","requires_collection":true,"options":{"x":1,"y":2},"holds":{"t":"missing_row"}},
            "beta":{"prepared":"q","requires_collection":false,"options":{"x":1},"holds":{}},
            "other":{"prepared":"u","cantrips":"v","requires_collection":false,"options":{"y":2,"z":0,"v":0,"w":0},"holds":{}}
        }});
        let mut model = Progression::parse(p).unwrap();
        let mut q = json!({"ranks":[["alpha",1],["other",2]],"total":3,"free_proposal":{
            "source":"other","moment":"advance","before":{"selected":["z"]},"after":{"selected":["v","w"]}}});
        assert!(model.lookup(q.clone()).is_none());
        let s = model.selection.as_mut().unwrap();
        assert!(s.attach(json!({})).is_none());
        assert!(s
            .attach(json!({"alpha":{"event":"advance","limit":"one"}}))
            .is_none());
        let policy = json!({"other":{"event":"advance","limit":"one"}});
        assert!(s.attach(policy.clone()).is_some());
        assert!(s.attach(policy.clone()).is_none());
        assert_eq!(
            model.lookup(json!({"ranks":[["other",2]],"total":2,"free_windows":true})),
            Some(policy)
        );
        assert_eq!(
            model.lookup(q.clone()),
            Some(json!({"within_limit":true,"allowance":1,"growth":1,"removed":1}))
        );
        q["free_proposal"]["moment"] = json!("refresh");
        assert!(model.lookup(q.clone()).is_none());
        q["free_proposal"]["before"] = json!({"selected":["z","w"]});
        assert_eq!(
            model.lookup(q.clone()),
            Some(json!({"within_limit":false,"allowance":0,"growth":0,"removed":1}))
        );
        for bad in [
            json!({"selected":["w","w"]}),
            json!({"selected":["y","w"]}),
            json!({"selected":["z","v"],"collection":["z","v"]}),
        ] {
            q["free_proposal"]["after"] = bad;
            assert!(model.lookup(q.clone()).is_none());
        }
    }

    fn capacity() -> Value {
        let mut p = example();
        p["tracks"]["alpha"]["rows"] = json!([{"p":"1"},{"p":"1"},{"p":"2"}]);
        p["tracks"]["other"] =
            json!({"table":"Z","rows":[{"u":"2","v":"1"},{"u":"1","v":"2"},{"u":"1","v":"2"}]});
        p["pools"] = json!({"minimum":2,"rounding":"ceil_agreement","sources":{"alpha":{"fields":["p"],"divisor":2},"beta":{"fields":["q"],"divisor":2}},"independent":{"other":{"count":"u","tier":"v"}},"schedule":[[1,null],[3,1],[3,2]]});
        p
    }

    #[test]
    fn membership_is_local_even_with_shared_capacity() {
        let mut p = capacity();
        p["selection"] = json!({"labels":{"x":"Rope","y":"Wire","z":"Drum","t":"Sand"},
        "sources":{
          "alpha":{"prepared":"p","requires_collection":true,"options":{"x":1,"y":2},"holds":{"t":"missing_row"}},
          "beta":{"prepared":"q","requires_collection":false,"options":{"x":1},"holds":{}},
          "other":{"prepared":"u","cantrips":"v","requires_collection":false,"options":{"y":2,"z":0},"holds":{}}
        }});
        let mut model = Progression::parse(p).unwrap();
        let mut q = json!({"ranks":[["alpha",2],["beta",1]],"total":3,"membership":{
            "source":"alpha","option":"x","selected":true,"collected":true,"scores":{"oak":2,"elm":1}
        }});
        assert!(model.lookup(q.clone()).is_none());
        model.training = serde_json::from_value(
            json!({"axes":["oak","elm"],"limit":2,"initial":{},"grants":{}}),
        )
        .unwrap();
        model.growth=serde_json::from_value(json!({"attribute":"elm","minimum":0,"units":1,"initial":"start","fixed_below":"hold","pool":"faces","sources":{},"modifiers":[-1,3]})).unwrap();
        model.offsets=serde_json::from_value(json!({"progression":"custom","inputs":{"alpha":"oak","beta":"elm","other":"oak"},"bases":{"strength":7}})).unwrap();
        let answer = model.lookup(q.clone()).unwrap();
        assert_eq!(
            answer["profile"],
            json!({"axis":"oak","values":{"strength":16}})
        );
        assert_eq!(answer["pools"]["shared"]["counts"], json!([3, 1]));
        assert_eq!(answer["basis"], "collection");
        for (field, value, why) in [
            ("option", json!("z"), "outside"),
            ("option", json!("y"), "higher"),
            ("option", json!("t"), "missing_row"),
            ("selected", json!(false), "selection"),
            ("collected", json!(false), "collection"),
            ("scores", json!({"elm":1}), "score"),
        ] {
            let mut sample = q.clone();
            sample["membership"][field] = value;
            assert_eq!(
                model.lookup(sample),
                Some(json!({"status":"hold","reason":why}))
            );
        }
        for (field, value) in [
            ("option", json!("absent")),
            ("source", json!("other")),
            ("selected", json!(1)),
            ("override", json!(true)),
            ("scores", json!({"oak":0})),
        ] {
            let mut sample = q.clone();
            sample["membership"][field] = value;
            assert!(model.lookup(sample).is_none());
        }
        q["membership"]["source"] = json!("beta");
        q["membership"]["collected"] = json!(false);
        let second = model.lookup(q.clone()).unwrap();
        assert_eq!(second["profile"]["values"]["strength"], 12);
        assert_eq!(second["basis"], "ordinary");
        q["ranks"] = json!([["beta", 1], ["alpha", 2]]);
        assert_eq!(model.lookup(q).unwrap(), second);
    }

    #[test]
    fn separate_accounts_recover_through_their_own_clock() {
        let mut model = Progression::parse(capacity()).unwrap();
        let request = json!({"ranks":[["alpha",1],["beta",1],["other",1]],"total":3,
            "accounts":{"occurrence":"dock"}});
        assert!(model.lookup(request.clone()).is_none());
        let terms = json!({"progression":"local","independent":{
            "other":{"resource":"power","recover":{"dock":"full"}}}});
        for wrong in [
            json!({"progression":"local","independent":{}}),
            json!({"progression":"local","independent":{
                "alpha":{"resource":"power","recover":{"dock":"full"}}}}),
            json!({"progression":"local","independent":{
                "other":{"resource":"power","recover":{"dock":1}}}}),
        ] {
            assert!(model
                .install_accounts(serde_json::from_value(wrong).unwrap(), "local")
                .is_none());
        }
        let read = || serde_json::from_value(terms.clone()).unwrap();
        assert!(model.install_accounts(read(), "foreign").is_none());
        model.install_accounts(read(), "local").unwrap();
        assert_eq!(
            model.lookup(request.clone()).unwrap(),
            json!({"other":{
            "tier":1,"capacity":2,"resource":"power","recover":{"dock":"full"},"restored":2}})
        );
        let mut input = json!({"ranks":[["other",2]],"total":2,"accounts":{"occurrence":"rest"}});
        let active = model.lookup(input.clone()).unwrap();
        assert_eq!(active["other"]["tier"], 2);
        assert_eq!(active["other"]["capacity"], 1);
        assert!(active["other"]["restored"].is_null());
        input["accounts"]["capacity"] = json!(9);
        assert!(model.lookup(input).is_none());
    }

    #[test]
    fn independent_even_during_hold() {
        let p = Progression::parse(capacity()).unwrap();
        let run = |ranks: Value| {
            p.lookup(json!({"ranks":ranks,"total":3,"pools":true}))
                .unwrap()
        };
        assert_eq!(
            run(json!([["other", 1], ["beta", 1], ["alpha", 1]])),
            json!({"independent":{"other":[1,2]},"shared":{"owners":["alpha","beta"],"held":true}})
        );
        assert_eq!(
            run(json!([["other", 1], ["alpha", 2]])),
            json!({"independent":{"other":[1,2]},"shared":{"owners":["alpha"],"rank":2,"counts":[1]}})
        );
        assert_eq!(
            run(json!([["beta", 1], ["alpha", 2]])),
            json!({"independent":{},"shared":{"owners":["alpha","beta"],"rank":2,"counts":[3,1]}})
        );
        assert_eq!(
            run(json!([["other", 3]])),
            json!({"independent":{"other":[2,1]},"shared":null})
        );
        let query = json!({"ranks":[["alpha",1]],"total":1,"pools":true});
        assert!(Progression::parse(example())
            .unwrap()
            .lookup(query)
            .is_none());
        assert!(p
            .lookup(json!({"ranks":[["alpha",1]],"total":1,"pools":false}))
            .is_none());
    }

    #[test]
    fn incomplete_pool_is_not_absence() {
        for (path, value) in [
            ("/pools/sources/alpha/divisor", json!(0)),
            ("/pools/sources/alpha/fields", json!(["missing"])),
            ("/pools/independent/other/count", json!("v")),
            ("/pools/rounding", json!("choose")),
            ("/pools/schedule/1", json!([null, null])),
            ("/tracks/other/rows/0/v", json!("3")),
            ("/tracks/alpha/rows/2/p", json!("broken")),
        ] {
            let mut program = capacity();
            *program.pointer_mut(path).unwrap() = value;
            assert!(Progression::parse(program).is_none());
        }
    }
}
