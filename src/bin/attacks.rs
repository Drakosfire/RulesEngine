//! Read-only attacks. Optional local JSON lines mode admits the bundle once.
#[path = "attacks/eligibility.rs"]
mod eligibility;
#[path = "attacks/instance_lifecycle.rs"]
mod instance_lifecycle;
#[path = "attacks/instance_limits.rs"]
mod instance_limits;
#[path = "attacks/item_modifiers.rs"]
mod item_modifiers;
#[path = "attacks/permissions.rs"]
mod permissions;
#[path = "attacks/progression.rs"]
mod progression;
use rulesengine::{
    damage::allocation,
    lifecycle::subscriptions::{
        self,
        life::{self, applicability},
    },
};
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, Write};
use std::{env, fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().collect();
    if args.len() != 3 {
        return Err("expected directory and trial".into());
    }
    let read =
        |name: &str| fs::read_to_string(PathBuf::from(&args[1]).join(format!("{name}.json")));
    let sub = subscriptions::admit(&read("subscriptions")?).map_err(|e| format!("{e:?}"))?;
    let life = life::admit(&read("life")?, &sub).map_err(|e| format!("{e:?}"))?;
    let policy = allocation::admit(&read("allocation")?).map_err(|e| format!("{e:?}"))?;
    let selectors = applicability::admit(&read("selectors")?).map_err(|e| format!("{e:?}"))?;
    let engine = applicability::interactions::admit(&read("interactions")?, selectors)
        .map_err(|e| format!("{e:?}"))?;
    let attacks = applicability::interactions::attacks::admit(&read("attacks")?, engine)
        .map_err(|e| format!("{e:?}"))?;
    if args[2] == "--stdio" {
        // Both files are reviewed release inputs in the installation directory.
        let dir = PathBuf::from(&args[1]);
        let roster = if dir.join("owned_attacks.json").try_exists()?
            || dir.join("owned_attacks.sha256").try_exists()?
        {
            let expected = fs::read_to_string(dir.join("owned_attacks.sha256"))?;
            Some(
                life::composition::roster::Roster::install(
                    &read("owned_attacks")?,
                    expected.trim(),
                )
                .map_err(|e| format!("owned attack release: {e:?}"))?,
            )
        } else {
            None
        };
        let mut recipient_digest = None;
        let recipients = if PathBuf::from(&args[1])
            .join("recipient_requirements.json")
            .try_exists()?
        {
            let raw = read("recipient_requirements")?;
            recipient_digest = Some(format!("{:x}", Sha256::digest(raw.as_bytes())));
            Some(
                applicability::recipients::Requirements::admit(&raw)
                    .ok_or("recipient bundle mismatch")?,
            )
        } else {
            None
        };
        let mut rank_digest = None;
        let mut progression = if PathBuf::from(&args[1])
            .join("progression.json")
            .try_exists()?
        {
            let raw = read("progression")?;
            rank_digest = Some(format!("{:x}", Sha256::digest(raw.as_bytes())));
            Some(progression::Progression::admit(&raw).ok_or("progression bundle mismatch")?)
        } else {
            None
        };
        let mut limit_digest = None;
        let limits = if PathBuf::from(&args[1])
            .join("instance_limits.json")
            .try_exists()?
        {
            let raw = read("instance_limits")?;
            limit_digest = Some(format!("{:x}", Sha256::digest(raw.as_bytes())));
            Some(
                instance_limits::Limits::admit(
                    &raw,
                    rank_digest.as_deref().ok_or("progression missing")?,
                    recipient_digest.as_deref().ok_or("recipients missing")?,
                )
                .ok_or("capacity bundle mismatch")?,
            )
        } else {
            None
        };
        let lifecycle = if PathBuf::from(&args[1])
            .join("instance_lifecycle.json")
            .try_exists()?
        {
            Some(
                instance_lifecycle::Lifecycle::admit(
                    &read("instance_lifecycle")?,
                    limit_digest.as_deref().ok_or("limits missing")?,
                )
                .ok_or("lifecycle bundle mismatch")?,
            )
        } else {
            None
        };
        if PathBuf::from(&args[1])
            .join("ranked_offsets.json")
            .try_exists()?
        {
            progression
                .as_mut()
                .ok_or("progression missing")?
                .attach_offsets(
                    &read("ranked_offsets")?,
                    rank_digest.as_deref().ok_or("progression missing")?,
                )
                .ok_or("offset bundle mismatch")?;
        }
        if PathBuf::from(&args[1])
            .join("ranked_accounts.json")
            .try_exists()?
        {
            progression
                .as_mut()
                .ok_or("progression missing")?
                .attach_accounts(
                    &read("ranked_accounts")?,
                    rank_digest.as_deref().ok_or("progression missing")?,
                )
                .ok_or("account bundle mismatch")?;
        }
        if PathBuf::from(&args[1])
            .join("ranked_payments.json")
            .try_exists()?
        {
            progression
                .as_mut()
                .ok_or("progression missing")?
                .attach_payments(&read("ranked_payments")?)
                .ok_or("payment bundle mismatch")?;
        }
        if PathBuf::from(&args[1])
            .join("free_changes.json")
            .try_exists()?
        {
            progression
                .as_mut()
                .ok_or("progression missing")?
                .attach_free_changes(
                    &read("free_changes")?,
                    rank_digest.as_deref().ok_or("progression missing")?,
                )
                .ok_or("choice policy bundle mismatch")?;
        }
        if PathBuf::from(&args[1])
            .join("fixed_choices.json")
            .try_exists()?
        {
            progression
                .as_mut()
                .ok_or("progression missing")?
                .attach_fixed(
                    &read("fixed_choices")?,
                    rank_digest.as_deref().ok_or("progression missing")?,
                )
                .ok_or("fixed choice bundle mismatch")?;
        }
        if PathBuf::from(&args[1])
            .join("collections.json")
            .try_exists()?
        {
            progression
                .as_mut()
                .ok_or("progression missing")?
                .attach_collections(
                    &read("collections")?,
                    rank_digest.as_deref().ok_or("progression missing")?,
                )
                .ok_or("collection bundle mismatch")?;
        }
        if PathBuf::from(&args[1])
            .join("alternatives.json")
            .try_exists()?
        {
            progression
                .as_mut()
                .ok_or("progression missing")?
                .attach_alternatives(
                    &read("alternatives")?,
                    rank_digest.as_deref().ok_or("progression missing")?,
                )
                .ok_or("alternatives bundle mismatch")?;
        }
        if PathBuf::from(&args[1])
            .join("equipment_training.json")
            .try_exists()?
        {
            progression
                .as_mut()
                .ok_or("progression missing")?
                .attach_equipment_training(
                    &read("equipment_training")?,
                    rank_digest.as_deref().ok_or("progression missing")?,
                )
                .ok_or("equipment training bundle mismatch")?;
        }
        if PathBuf::from(&args[1])
            .join("ranked_selection.json")
            .try_exists()?
        {
            progression
                .as_mut()
                .ok_or("progression missing")?
                .attach_ranked_selection(
                    &read("ranked_selection")?,
                    rank_digest.as_deref().ok_or("progression missing")?,
                )
                .ok_or("ranked selection bundle mismatch")?;
        }
        let assignment = if PathBuf::from(&args[1])
            .join("starting_scores.json")
            .try_exists()?
        {
            Some(
                progression::scores::Assignment::admit(
                    &read("starting_scores")?,
                    progression.as_ref().ok_or("progression missing")?,
                    rank_digest.as_deref().ok_or("progression missing")?,
                )
                .ok_or("assignment bundle mismatch")?,
            )
        } else {
            None
        };
        let skills = if PathBuf::from(&args[1])
            .join("starting_skills.json")
            .try_exists()?
        {
            let raw_skills = read("starting_skills")?;
            if PathBuf::from(&args[1])
                .join("option_contributions.json")
                .try_exists()?
            {
                progression
                    .as_mut()
                    .ok_or("progression missing")?
                    .attach_contributions(
                        &read("option_contributions")?,
                        rank_digest.as_deref().ok_or("progression missing")?,
                        &format!("{:x}", Sha256::digest(raw_skills.as_bytes())),
                    )
                    .ok_or("option contributions bundle mismatch")?;
            }
            Some(
                progression::skills::Profile::admit(
                    &raw_skills,
                    progression.as_ref().ok_or("progression missing")?,
                    rank_digest.as_deref().ok_or("progression missing")?,
                    assignment.as_ref().ok_or("assignment missing")?,
                )
                .ok_or("skill bundle mismatch")?,
            )
        } else {
            None
        };
        if skills.is_none()
            && PathBuf::from(&args[1])
                .join("option_contributions.json")
                .try_exists()?
        {
            return Err("skills missing".into());
        }
        let mut grants = if PathBuf::from(&args[1])
            .join("training_grants.json")
            .try_exists()?
        {
            Some(
                progression::skills::grants::Grants::admit(
                    &read("training_grants")?,
                    skills.as_ref().ok_or("skills missing")?,
                )
                .ok_or("training grants bundle mismatch")?,
            )
        } else {
            None
        };
        if PathBuf::from(&args[1]).join("joining.json").try_exists()? {
            grants
                .as_mut()
                .ok_or("training grants missing")?
                .attach(&read("joining")?, skills.as_ref().ok_or("skills missing")?)
                .ok_or("joining bundle mismatch")?;
        }
        let elections = if PathBuf::from(&args[1])
            .join("elections.json")
            .try_exists()?
        {
            grants.as_ref().ok_or("training grants missing")?;
            Some(
                progression::elections::Elections::admit(
                    &read("elections")?,
                    rank_digest.as_deref().ok_or("progression missing")?,
                    &format!("{:x}", Sha256::digest(read("training_grants")?.as_bytes())),
                )
                .ok_or("elections bundle mismatch")?,
            )
        } else {
            None
        };
        let advances = if PathBuf::from(&args[1]).join("advances.json").try_exists()? {
            assignment.as_ref().ok_or("assignment missing")?;
            elections.as_ref().ok_or("elections missing")?;
            Some(
                progression::advances::Advances::admit(
                    &read("advances")?,
                    &format!("{:x}", Sha256::digest(read("starting_scores")?.as_bytes())),
                    &format!("{:x}", Sha256::digest(read("elections")?.as_bytes())),
                )
                .ok_or("advances bundle mismatch")?,
            )
        } else {
            None
        };
        let mut permissions = if PathBuf::from(&args[1])
            .join("permissions.json")
            .try_exists()?
        {
            Some(
                permissions::Permissions::admit(
                    &read("permissions")?,
                    &read("catalog")?,
                    &read("saves")?,
                )
                .ok_or("permissions bundle mismatch")?,
            )
        } else {
            None
        };
        // Validate and install the same funding bytes, including during a release swap.
        let funding_raw = if PathBuf::from(&args[1]).join("funding.json").try_exists()? {
            Some(read("funding")?)
        } else {
            None
        };
        let choices = if PathBuf::from(&args[1]).join("binding.json").try_exists()? {
            Some(
                permissions
                    .as_mut()
                    .ok_or("binding needs permissions")?
                    .install(&read("binding")?, |k| {
                        if k == "funding" {
                            funding_raw.clone()
                        } else {
                            read(k).ok()
                        }
                    })
                    .ok_or("binding release mismatch")?,
            )
        } else {
            None
        };
        let (choices, windows) = choices
            .map(|(selection, windows)| (Some(selection), windows))
            .unwrap_or_default();
        // Only names from the admitted composition artifact may select files.
        // Attack-only releases remain compatible with this worker.
        let factory = if PathBuf::from(&args[1]).join("factory.json").try_exists()? {
            Some(
                rulesengine::action_factory::SaveFactory::admit(&read("factory")?)
                    .map_err(|e| format!("{e:?}"))?,
            )
        } else {
            None
        };
        let observer = if PathBuf::from(&args[1])
            .join("illumination.json")
            .try_exists()?
        {
            Some(
                rulesengine::illumination::Observer::admit(&read("illumination")?)
                    .map_err(|e| format!("{e:?}"))?,
            )
        } else {
            None
        };
        let items = if PathBuf::from(&args[1]).join("items.json").try_exists()? {
            Some(
                life::composition::items::Factory::admit(&read("items")?)
                    .map_err(|e| format!("{e:?}"))?,
            )
        } else {
            None
        };
        let items = if PathBuf::from(&args[1])
            .join("immediate.json")
            .try_exists()?
        {
            Some(
                items
                    .ok_or("Missing equipment")?
                    .with_immediate(&read("immediate")?)
                    .map_err(|e| format!("{e:?}"))?,
            )
        } else {
            items
        };
        let items = if PathBuf::from(&args[1])
            .join("interventions.json")
            .try_exists()?
        {
            Some(
                items
                    .ok_or("Missing equipment")?
                    .with_interventions(&read("interventions")?)
                    .map_err(|e| format!("{e:?}"))?,
            )
        } else {
            items
        };
        let mut economy = if PathBuf::from(&args[1]).join("economy.json").try_exists()? {
            Some(
                life::composition::economy::Policy::admit(&read("economy")?)
                    .map_err(|e| format!("{e:?}"))?,
            )
        } else {
            None
        };
        let funding = if let Some(raw) = funding_raw {
            Some(
                life::composition::economy::funding::ranked::Schedule::install(
                    &raw,
                    rank_digest.as_deref().filter(|_| choices.is_some()),
                )
                .map_err(|e| format!("{e:?}"))?,
            )
        } else {
            None
        };
        let activations = if PathBuf::from(&args[1])
            .join("activated.json")
            .try_exists()?
        {
            Some(
                life::composition::economy::activated::Grants::install(
                    &read("activated")?,
                    economy.as_mut().ok_or("missing policy")?,
                )
                .map_err(|e| format!("{e:?}"))?,
            )
        } else {
            None
        };
        let standard = if PathBuf::from(&args[1]).join("standard.json").try_exists()? {
            Some(
                life::composition::economy::standard::Standard::install(
                    &read("standard")?,
                    economy.as_mut().ok_or("missing policy")?,
                )
                .map_err(|e| format!("{e:?}"))?,
            )
        } else {
            None
        };
        let mut programs = std::collections::BTreeMap::new();
        let saves = if PathBuf::from(&args[1])
            .join("multitarget.json")
            .try_exists()?
        {
            let selectors =
                applicability::admit(&read("selectors")?).map_err(|e| format!("{e:?}"))?;
            let engine = applicability::interactions::admit(&read("interactions")?, selectors)
                .map_err(|e| format!("{e:?}"))?;
            let raw = read("multitarget")?;
            let compiled = match &factory {
                Some(f) => applicability::interactions::multitarget::admit_release(&raw, engine, f),
                None => applicability::interactions::multitarget::admit(&raw, engine),
            }
            .map_err(|e| format!("{e:?}"))?;
            let artifact: serde_json::Value = serde_json::from_str(&raw)?;
            for route in artifact["decision"]["routes"].as_array().ok_or("routes")? {
                let name = route["id"].as_str().ok_or("action")?;
                if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                {
                    return Err("action".into());
                }
                let program = compiled
                    .admit_damage(name, &read(name)?)
                    .map_err(|e| format!("{e:?}"))?;
                programs.insert(name.to_string(), program);
            }
            Some(compiled)
        } else {
            None
        };
        let mut output = io::stdout().lock();
        for line in io::stdin().lock().lines() {
            let line = line?;
            if line.len() > 4194304 {
                return Err("request too large".into());
            }
            let reply = serde_json::from_str::<serde_json::Value>(&line)
                .ok()
                .and_then(|mut v| {
                    if let Some(request) = v.get("owned_attack") {
                        if v.as_object()?.len() != 1 {
                            return None;
                        }
                        return roster.as_ref()?.resolve(&life, &policy, request).ok();
                    }
                    if v.get("item_modifiers").is_some() {
                        if v.as_object()?.len() != 1 {
                            return None;
                        }
                        return item_modifiers::evaluate(
                            v["item_modifiers"].take(),
                            items.as_ref()?,
                            limits.as_ref()?,
                            progression.as_ref()?,
                            recipients.as_ref()?,
                        );
                    }
                    if v.get("instance_lifecycle").is_some() {
                        if v.as_object()?.len() != 1 {
                            return None;
                        }
                        return lifecycle.as_ref()?.evaluate(
                            v["instance_lifecycle"].take(),
                            limits.as_ref()?,
                            progression.as_ref()?,
                            recipients.as_ref()?,
                        );
                    }
                    if v.get("instance_limits").is_some() {
                        if v.as_object()?.len() != 1 {
                            return None;
                        }
                        return limits.as_ref()?.evaluate(
                            v["instance_limits"].take(),
                            progression.as_ref()?,
                            recipients.as_ref()?,
                        );
                    }
                    if v.get("recipient_requirements").is_some() {
                        if v.as_object()?.len() != 1 {
                            return None;
                        }
                        return recipients
                            .as_ref()?
                            .evaluate(v["recipient_requirements"].take());
                    }
                    if v.get("score_history").is_some() {
                        if v.as_object()?.len() != 1 {
                            return None;
                        }
                        return advances.as_ref()?.lookup(
                            progression.as_ref()?,
                            assignment.as_ref()?,
                            elections.as_ref()?,
                            v["score_history"].take(),
                        );
                    }
                    if v.get("elective_choices").is_some() {
                        if v.as_object()?.len() != 1 {
                            return None;
                        }
                        return elections
                            .as_ref()?
                            .lookup(progression.as_ref()?, v["elective_choices"].take());
                    }
                    if v.get("training_grants").is_some() {
                        if v.as_object()?.len() != 1 {
                            return None;
                        }
                        return grants.as_ref()?.lookup(
                            progression.as_ref()?,
                            skills.as_ref()?,
                            v["training_grants"].take(),
                        );
                    }
                    if v.get("starting_skills").is_some() {
                        if v.as_object()?.len() != 1 {
                            return None;
                        }
                        return skills
                            .as_ref()?
                            .lookup(progression.as_ref()?, v["starting_skills"].take());
                    }
                    if v.get("starting_scores").is_some() {
                        if v.as_object()?.len() != 1 {
                            return None;
                        }
                        return assignment
                            .as_ref()?
                            .lookup(progression.as_ref()?, v["starting_scores"].take());
                    }
                    if v.get("rank_lookup").is_some() {
                        if v.as_object()?.len() != 1 {
                            return None;
                        }
                        return progression.as_ref()?.lookup(v["rank_lookup"].take());
                    }
                    if v.get("funding_sources").is_some() {
                        if v.as_object()?.len() != 1 {
                            return None;
                        }
                        return windows
                            .as_ref()?
                            .lookup(progression.as_ref()?, v["funding_sources"].take());
                    }
                    if v.get("capability").is_some() || v.get("funding").is_some() {
                        if v.as_object()?.len() != 1 {
                            return None;
                        }
                        let schedule = funding.as_ref()?;
                        let field = if v.get("capability").is_some() {
                            "capability"
                        } else {
                            "funding"
                        };
                        let requested = v[field]["sources"].clone();
                        let resolve = |context| match &windows {
                            Some(w) => w.authorize(progression.as_ref()?, context, &requested),
                            None => progression.as_ref()?.quantities(context),
                        };
                        if let Some(input) = v.get_mut("capability") {
                            let reference = standard.as_ref()?;
                            return schedule
                                .run(input.take(), resolve, |bound, q| {
                                    bound.evaluate(&life, &policy, reference, q)
                                })
                                .ok();
                        }
                        return schedule
                            .run(v["funding"].take(), resolve, |bound, q| bound.project(q))
                            .ok();
                    }
                    if let Some(input) = v.get_mut("standard") {
                        if input["facts"].get("posture_source").is_some() {
                            standard
                                .as_ref()?
                                .with_posture(input, roster.as_ref()?)
                                .ok()?;
                        }
                        return standard
                            .as_ref()?
                            .evaluate(&life, &policy, input.take())
                            .ok();
                    }
                    if let Some(input) = v.get_mut("activate") {
                        return activations.as_ref()?.project(input.take()).ok();
                    }
                    if let Some(input) = v.get_mut("economy") {
                        return economy.as_ref()?.project(input.take()).ok();
                    }
                    if let Some(input) = v.get_mut("item") {
                        return items.as_ref()?.resolve(&life, &policy, input.take()).ok();
                    }
                    if let Some(input) = v.get_mut("binding") {
                        return permissions::selection(choices.as_ref()?, input.take());
                    }
                    if let Some(input) = v.get_mut("permission") {
                        return permissions.as_ref()?.check(input.take());
                    }
                    if let Some(trial) = v.get_mut("settle_damage") {
                        let program = programs.get(trial["due"]["action"].as_str()?);
                        return attacks
                            .settle(&life, &sub, &policy, program, trial.take())
                            .ok();
                    }
                    if let Some(input) = v.get("derived_ac") {
                        return factory.as_ref()?.armor(input).ok();
                    }
                    if let Some(input) = v.get_mut("illumination") {
                        return observer
                            .as_ref()?
                            .sample(factory.as_ref()?, input.take())
                            .ok();
                    }
                    if let Some(input) = v.get("sight") {
                        return factory.as_ref()?.sight(input).ok();
                    }
                    if let Some(input) = v.get("roll_cast") {
                        return attacks.roll_cast(factory.as_ref()?, input.clone()).ok();
                    }
                    if let Some(input) = v.get("save_quote") {
                        return factory.as_ref()?.quote(input).ok();
                    }
                    if let Some(trial) = v.get_mut("save_condition") {
                        return saves
                            .as_ref()?
                            .condition(&life, &sub, &policy, factory.as_ref()?, trial.take())
                            .ok();
                    }
                    if v.get("save_damage").is_some() {
                        let trial = v.get_mut("save_damage")?.take();
                        let program = programs.get(trial["cast"]["action"].as_str()?)?;
                        let solver = saves.as_ref()?;
                        match factory.as_ref() {
                            Some(f) => {
                                solver.funded_damage(&life, &sub, &policy, program, f, trial)
                            }
                            None => solver.evaluate(&life, &sub, &policy, program, &[], trial),
                        }
                        .ok()
                    } else {
                        if v["snapshot"]["review"].get("condition_sources").is_some() {
                            factory
                                .as_ref()?
                                .apply_attack_conditions(&mut v, |program| {
                                    attacks.condition_by_digest(program)
                                })
                                .ok()?;
                        }
                        attacks
                            .evaluate_with_factory(&life, &sub, &policy, v, factory.as_ref())
                            .ok()
                    }
                })
                .unwrap_or_else(|| serde_json::json!({"status":"invalid"}));
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
        return Ok(());
    }
    let input = fs::read(&args[2])?;
    if input.len() > 4194304 {
        return Err("trial too large".into());
    }
    let result = attacks
        .evaluate(&life, &sub, &policy, serde_json::from_slice(&input)?)
        .map_err(|e| format!("{e:?}"))?;
    println!("{result}");
    Ok(())
}
