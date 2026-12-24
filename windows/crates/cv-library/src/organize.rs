//! `organize.py`, the part that uses the database. The rules are in `cv_rules::organize`.

use std::collections::{BTreeSet, HashSet};

use cv_core::pytext::{self, Counter};
use cv_core::{Json, Result, pyjson};
use cv_rules::games;
use cv_rules::organize::{GAME_COLORS, GAME_MINIMUM, MOMENT_MINIMUM, MOMENTS, game_icon, rules};
use indexmap::IndexMap;
use rusqlite::Connection;

use crate::Storage;
use crate::storage::{execute, rows};

/// (clip id, game, rules) for every finished clip.
pub fn finished(db: &Connection) -> Result<Vec<(i64, String, BTreeSet<String>)>> {
    let found: Vec<(i64, String, Option<String>)> = rows(
        db,
        "SELECT c.id,c.game,json_extract(h.facts,'$.events') FROM clips c
        JOIN jobs j ON j.clip_id=c.id AND j.state='complete'
        LEFT JOIN highlights h ON h.clip_id=c.id",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    found
        .into_iter()
        .map(|(clip, game, events)| {
            let events = match events.filter(|text| !text.is_empty()) {
                Some(text) => pyjson::loads(&text)?,
                None => Json::Null,
            };
            let met = rules(&game, events.as_array().map(Vec::as_slice).unwrap_or_default());
            Ok((clip, game, met))
        })
        .collect()
}

fn free_name(name: &str, taken: &HashSet<String>) -> String {
    let others = (2..1000).map(|n| format!("{name} (auto {n})"));
    let mut choices = [name.to_string(), format!("{name} (auto)")].into_iter().chain(others);
    choices.find(|choice| !taken.contains(&pytext::casefold(choice))).unwrap_or_else(|| name.to_string())
}

/// The least used color that differs from the folder above.
fn next_color(used: &[String]) -> &'static str {
    let last = used.last().map(String::as_str);
    let choices = GAME_COLORS.iter().filter(|color| Some(**color) != last);
    choices.min_by_key(|color| used.iter().filter(|name| name == *color).count()).unwrap_or(&GAME_COLORS[0])
}

/// Creates the automatic folders this library is missing. Returns their ids.
pub fn generate(storage: &Storage) -> Result<Vec<i64>> {
    storage.write(|db| {
        let clips = finished(db)?;
        let folders: Vec<(String, String, String, i64)> =
            rows(db, "SELECT name,color,rule,position FROM folders ORDER BY position,id", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
        let mut taken: HashSet<String> = folders.iter().map(|(name, ..)| pytext::casefold(name)).collect();
        let mut used: Vec<String> =
            folders.iter().filter(|(_, _, rule, _)| rule.starts_with("game:")).map(|(_, color, ..)| color.clone()).collect();
        let mut position = folders.iter().map(|(.., position)| *position).max().unwrap_or(-1);

        let mut counts: IndexMap<&str, usize> = IndexMap::new();
        let mut spellings: IndexMap<String, Counter<&str>> = IndexMap::new();
        for (_, game, met) in &clips {
            for rule in met {
                *counts.entry(rule).or_default() += 1;
            }
            spellings.entry(format!("game:{}", games::key(game))).or_default().add(game, 1);
        }
        let mut wanted: Vec<(&str, &str, Option<(&str, &str)>)> = counts
            .iter()
            .filter(|(rule, count)| rule.starts_with("game:") && **count >= GAME_MINIMUM)
            .map(|(rule, _)| (*rule, *spellings[*rule].most_common()[0].0, None))
            .collect();
        wanted.sort_by_key(|(rule, ..)| (std::cmp::Reverse(counts[rule]), *rule));
        for (rule, name, icon, color) in MOMENTS {
            if counts.get(rule).is_some_and(|count| *count >= MOMENT_MINIMUM) {
                wanted.push((rule, name, Some((icon, color))));
            }
        }

        let mut created = Vec::new();
        for (rule, name, look) in wanted {
            if folders.iter().any(|(_, _, present, _)| present == rule) {
                continue;
            }
            let (icon, color) = look.unwrap_or_else(|| (game_icon(name), next_color(&used)));
            if look.is_none() {
                used.push(color.to_string());
            }
            let name = free_name(name, &taken);
            taken.insert(pytext::casefold(&name));
            position += 1;
            execute(
                db,
                "INSERT INTO folders(name,position,icon,color,kind,rule) VALUES(?,?,?,?,'auto',?)",
                (name, position, icon, color, rule),
            )?;
            created.push(db.last_insert_rowid());
        }
        Ok(created)
    })
}
