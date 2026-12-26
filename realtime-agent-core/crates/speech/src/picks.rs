use std::cmp::Ordering;
use std::collections::HashMap;

use serde::Serialize;

use crate::catalog::{Catalog, Methodology, Model};
use crate::languages::{
    detector_codes, language_identity, model_matches_language, undetectable_preferences,
};

/// What a pick is for, one card each, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The best trade of errors against waiting, within 5 s for 30 s of speech.
    Recommended,
    /// The fewest errors within 4 s for 30 s of speech on a CPU alone.
    Faster,
    /// The fewest errors within 10 s for 30 s of speech.
    MoreAccurate,
}

/// A recommended model.
#[derive(Debug, Clone, Copy)]
pub struct Pick<'a> {
    pub model: &'a Model,
    pub role: Role,
}

/// Which of the catalog's speeds stands for this machine's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// With a GPU, as on a Mac with Apple silicon.
    Accelerated,
    /// On the CPU alone.
    Cpu,
}

/// A model as a line of the list, for the user's languages.
#[derive(Debug, Clone)]
pub struct Row<'a> {
    pub model: &'a Model,
    /// Its role, when it is one of the picks.
    pub role: Option<Role>,
    /// The user's languages it does not speak.
    pub missing: Vec<String>,
    /// The geometric mean of its errors in the user's languages, in percent, when each was
    /// measured.
    pub error: Option<f64>,
    /// The seconds it was measured to take for 30 s of speech on this tier.
    pub wait_seconds: Option<f64>,
}

/// The offered models for the user's languages, each in one group.
#[derive(Debug, Clone)]
pub struct Groups<'a> {
    /// The picks, in the order of their roles.
    pub picks: Vec<Row<'a>>,
    /// The others that speak every one of the languages, the best fit first.
    pub others: Vec<Row<'a>>,
    /// Those that miss one of the languages or more: the fewest missing first, then the most
    /// accurate.
    pub partial: Vec<Row<'a>>,
}

/// The seconds of speech the waits shown are for.
const SHOWN_DICTATION_SECONDS: f64 = 30.0;

impl Catalog {
    /// The models recommended for someone who speaks `languages` (codes such as "zh" or "en-US"), from the
    /// offered ones: at most one per role, in the order of the roles. A model that gets several roles keeps
    /// the first of them, so there may be fewer than three. None when no language is given or no offered
    /// model speaks them all.
    pub fn picks<S: AsRef<str>>(&self, languages: &[S]) -> Vec<Pick<'_>> {
        let languages: Vec<String> = languages.iter().map(|l| l.as_ref().to_string()).collect();
        let mut picks: Vec<Pick> = self
            .recommend(&self.offered(), &languages)
            .into_iter()
            .map(|(model, roles)| Pick {
                model,
                role: *roles.iter().min().expect("every recommendation has a role"),
            })
            .collect();
        picks.sort_by_key(|pick| pick.role);
        picks
    }

    /// The offered models for `languages` on a machine of `tier`, with `picks` (from
    /// [`Catalog::picks`]) first.
    pub fn groups<'a, S: AsRef<str>>(
        &'a self,
        languages: &[S],
        tier: Tier,
        picks: &[Pick<'a>],
    ) -> Groups<'a> {
        let languages: Vec<String> = languages.iter().map(|l| l.as_ref().to_string()).collect();
        let offered = self.offered();
        let rank = self.rank(&languages, tier, &offered);
        let rows: Vec<Row> = offered
            .iter()
            .map(|&model| {
                let errors: Option<Vec<f64>> = languages
                    .iter()
                    .map(|language| self.error(model, language))
                    .collect();
                Row {
                    model,
                    role: picks
                        .iter()
                        .find(|pick| pick.model.id == model.id)
                        .map(|pick| pick.role),
                    missing: languages
                        .iter()
                        .filter(|language| !model_matches_language(model, language))
                        .cloned()
                        .collect(),
                    error: errors.map(|errors| geometric_mean(&errors)),
                    wait_seconds: self.wait(model, tier),
                }
            })
            .collect();
        let score = |row: &Row| {
            rank.get(row.model.id.as_str())
                .map(|&rank| rank as f64)
                .unwrap_or(100.0 + row.error.unwrap_or(99.0))
        };
        let mut others: Vec<Row> = rows
            .iter()
            .filter(|row| row.role.is_none() && row.missing.is_empty())
            .cloned()
            .collect();
        others.sort_by(|a, b| score(a).total_cmp(&score(b)));
        let mut partial: Vec<Row> = rows
            .iter()
            .filter(|row| row.role.is_none() && !row.missing.is_empty())
            .cloned()
            .collect();
        partial.sort_by(|a, b| {
            a.missing
                .len()
                .cmp(&b.missing.len())
                .then(a.error.unwrap_or(99.0).total_cmp(&b.error.unwrap_or(99.0)))
        });
        Groups {
            picks: picks
                .iter()
                .filter_map(|pick| rows.iter().find(|row| row.model.id == pick.model.id))
                .cloned()
                .collect(),
            others,
            partial,
        }
    }

    /// The model's measured error in a language ("zh", "en-US"), in percent: word error, or
    /// character error for languages written without spaces. None when it was not measured.
    pub fn error(&self, model: &Model, language: &str) -> Option<f64> {
        self.results
            .get(&model.id)?
            .accuracy
            .get(&language_identity(language))
            .map(|cell| cell.error)
    }

    /// The seconds the model was measured to take for 30 s of speech on this tier.
    fn wait(&self, model: &Model, tier: Tier) -> Option<f64> {
        let performance = &self.results.get(&model.id)?.performance;
        let speed = match tier {
            Tier::Accelerated => performance.accelerated,
            Tier::Cpu => performance.cpu,
        }?;
        (speed != 0.0).then(|| SHOWN_DICTATION_SECONDS / speed)
    }

    /// The position of each model that speaks every language and was measured on all of them, by
    /// its score on this tier, the usable ones only when there are any.
    fn rank<'a>(
        &self,
        languages: &[String],
        tier: Tier,
        models: &[&'a Model],
    ) -> HashMap<&'a str, usize> {
        let method = &self.methodology;
        let mut scored: Vec<(&Model, f64, f64)> = models
            .iter()
            .filter(|model| {
                languages
                    .iter()
                    .all(|language| model_matches_language(model, language))
            })
            .filter_map(|&model| {
                let errors: Vec<f64> = languages
                    .iter()
                    .map(|language| self.error(model, language))
                    .collect::<Option<_>>()?;
                let wait = self.wait(model, tier)?;
                let error = geometric_mean(&errors);
                let worst = errors.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let cost = best_score(method, error, worst, wait, model.capabilities.streaming);
                Some((model, worst, cost))
            })
            .collect();
        if scored
            .iter()
            .any(|(_, worst, _)| *worst <= method.max_language_error_percent)
        {
            scored.retain(|(_, worst, _)| *worst <= method.max_language_error_percent);
        }
        scored.sort_by(|a, b| a.2.total_cmp(&b.2));
        scored
            .into_iter()
            .enumerate()
            .map(|(index, (model, _, _))| (model.id.as_str(), index))
            .collect()
    }

    /// The models for the overall ("best"), fast and accurate roles, each with the roles it got,
    /// in the order the roles were given.
    fn recommend<'a>(
        &'a self,
        models: &[&'a Model],
        languages: &[String],
    ) -> Vec<(&'a Model, Vec<Role>)> {
        if languages.is_empty() {
            return Vec::new();
        }
        let scored = self.score(models, languages);
        if scored.is_empty() {
            return self.fallback(models, languages);
        }
        let method = &self.methodology;
        let within_floor: Vec<&Scored> = scored
            .iter()
            .filter(|c| c.worst_error < method.max_language_error_percent)
            .collect();
        let detecting: Vec<&Scored> = within_floor.iter().copied().filter(|c| !c.manual).collect();
        let usable = !within_floor.is_empty();
        let pool: Vec<&Scored> = if !detecting.is_empty() {
            detecting
        } else if usable {
            within_floor
        } else {
            scored.iter().collect()
        };
        let within = |seconds: f64| -> Vec<&Scored> {
            pool.iter()
                .copied()
                .filter(|c| c.wait_seconds <= seconds)
                .collect()
        };
        let overall = if usable {
            lowest(&within(method.overall_max_wait_seconds), |c| c.score)
                .or_else(|| lowest(&within(method.accurate_max_wait_seconds), |c| c.score))
                .or_else(|| lowest(&pool, |c| c.wait_seconds + c.error / 1000.0))
        } else {
            lowest(&pool, |c| c.worst_error + c.error / 1000.0)
        }
        .expect("the pool is not empty");
        let fast = if usable {
            let on_cpu: Vec<&Scored> = pool
                .iter()
                .copied()
                .filter(|c| c.cpu_wait_seconds.is_some())
                .collect();
            let within_cpu: Vec<&Scored> = on_cpu
                .iter()
                .copied()
                .filter(|c| {
                    c.cpu_wait_seconds
                        .is_some_and(|wait| wait <= method.fast_cpu_max_wait_seconds)
                })
                .collect();
            lowest(&within_cpu, |c| c.error)
                .or_else(|| {
                    lowest(&on_cpu, |c| {
                        c.cpu_wait_seconds.unwrap_or_default() + c.error / 1000.0
                    })
                })
                .unwrap_or(overall)
        } else {
            overall
        };
        let accurate = if usable {
            lowest(&within(method.accurate_max_wait_seconds), |c| c.error)
                .or_else(|| lowest(&pool, |c| c.error))
                .unwrap_or(overall)
        } else {
            overall
        };
        let mut picked: Vec<(&Model, Vec<Role>)> = Vec::new();
        for (candidate, role) in [
            (overall, Role::Recommended),
            (fast, Role::Faster),
            (accurate, Role::MoreAccurate),
        ] {
            match picked
                .iter_mut()
                .find(|(model, _)| model.id == candidate.model.id)
            {
                Some((_, roles)) => roles.push(role),
                None => picked.push((candidate.model, vec![role])),
            }
        }
        picked
    }

    /// Each model that speaks every language and was measured on all of them and with a GPU, with
    /// what the picks are made from.
    fn score<'a>(&self, models: &[&'a Model], languages: &[String]) -> Vec<Scored<'a>> {
        let wanted = identities(languages);
        if wanted.is_empty() {
            return Vec::new();
        }
        let method = &self.methodology;
        let detector = detector_codes(self);
        models
            .iter()
            .filter(|model| {
                wanted
                    .iter()
                    .all(|language| model_matches_language(model, language))
            })
            .filter_map(|&model| {
                let data = self.results.get(&model.id)?;
                let speed = data.performance.accelerated.filter(|&speed| speed != 0.0)?;
                let errors: Vec<f64> = wanted
                    .iter()
                    .map(|language| data.accuracy.get(language).map(|cell| cell.error))
                    .collect::<Option<_>>()?;
                let error = geometric_mean(&errors);
                let wait_seconds = method.dictation_seconds / speed;
                let worst_error = errors.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                Some(Scored {
                    model,
                    error,
                    worst_error,
                    wait_seconds,
                    cpu_wait_seconds: data
                        .performance
                        .cpu
                        .filter(|&speed| speed != 0.0)
                        .map(|speed| method.dictation_seconds / speed),
                    manual: wanted.len() > 1
                        && !undetectable_preferences(&detector, model, languages).is_empty(),
                    score: best_score(
                        method,
                        error,
                        worst_error,
                        wait_seconds,
                        model.capabilities.streaming,
                    ),
                })
            })
            .collect()
    }

    /// For when no model was measured on every language: the model that speaks them all and can
    /// tell them apart, else any that speaks them all, with every role.
    fn fallback<'a>(
        &self,
        models: &[&'a Model],
        languages: &[String],
    ) -> Vec<(&'a Model, Vec<Role>)> {
        let wanted = identities(languages);
        let detector = detector_codes(self);
        let speaking: Vec<&Model> = models
            .iter()
            .copied()
            .filter(|model| {
                wanted
                    .iter()
                    .all(|language| model_matches_language(model, language))
            })
            .collect();
        let detecting: Vec<&Model> = speaking
            .iter()
            .copied()
            .filter(|model| {
                wanted.len() == 1
                    || undetectable_preferences(&detector, model, languages).is_empty()
            })
            .collect();
        let mut ranked = if detecting.is_empty() {
            speaking
        } else {
            detecting
        };
        // Every one here speaks all the languages and nothing measured tells them apart, so the name decides,
        // without regard to case first.
        ranked.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.name.cmp(&b.name))
        });
        ranked
            .first()
            .map(|&model| {
                vec![(
                    model,
                    vec![Role::Recommended, Role::Faster, Role::MoreAccurate],
                )]
            })
            .into_iter()
            .flatten()
            .collect()
    }
}

/// One model's numbers for the chosen languages.
struct Scored<'a> {
    model: &'a Model,
    /// The geometric mean of its errors.
    error: f64,
    worst_error: f64,
    /// The seconds it was measured to take for a dictation, with a GPU and on the CPU alone.
    wait_seconds: f64,
    cpu_wait_seconds: Option<f64>,
    /// It speaks the languages but cannot tell all of them apart, so the user would switch it
    /// between them by hand.
    manual: bool,
    score: f64,
}

/// The lowest wins: a model three times as fast may make `speed_trade_error_share` more errors.
fn best_score(
    method: &Methodology,
    error: f64,
    worst_error: f64,
    wait_seconds: f64,
    streaming: bool,
) -> f64 {
    let weight = method.worst_language_weight;
    let blended = (1.0 - weight) * error + weight * worst_error;
    let accuracy = if streaming {
        blended * (1.0 - method.streaming_error_discount)
    } else {
        blended
    };
    let beta = (1.0 / (1.0 - method.speed_trade_error_share)).ln() / 3f64.ln();
    (accuracy + method.error_offset_percent).ln()
        + beta * wait_seconds.max(method.instant_wait_seconds).ln()
}

fn geometric_mean(values: &[f64]) -> f64 {
    (values.iter().map(|value| value.ln()).sum::<f64>() / values.len() as f64).exp()
}

/// The languages' identities, each once, in their order.
fn identities(languages: &[String]) -> Vec<String> {
    let mut wanted: Vec<String> = Vec::new();
    for identity in languages.iter().map(|language| language_identity(language)) {
        if !wanted.contains(&identity) {
            wanted.push(identity);
        }
    }
    wanted
}

/// The first of the items with the lowest key.
fn lowest<'a, 'b>(
    items: &[&'b Scored<'a>],
    key: impl Fn(&Scored) -> f64,
) -> Option<&'b Scored<'a>> {
    let mut best: Option<&Scored> = None;
    for &item in items {
        if best.is_none_or(|best| key(item).partial_cmp(&key(best)) == Some(Ordering::Less)) {
            best = Some(item);
        }
    }
    best
}
