use super::ResearchFormat;
use crate::error::{AppError, AppResult};
use crate::formats::blueprint::{slugify, FormatBlueprint, Slot, MAX_SLOTS};
use crate::formats::repo::{insert_format, list_formats, FormatRecord, FormatSort};
use rusqlite::Connection;

const WHOLE_POST: &str = "point";

fn skeleton(structure: &str) -> (String, Vec<Slot>) {
    let mut text = String::new();
    let mut slots: Vec<Slot> = vec![];
    let mut rest = structure;
    while let Some((before, after)) = rest.split_once('[') {
        let Some((label, tail)) = after.split_once(']') else { break };
        text.push_str(before);
        let key = slugify(label);
        let is_known = slots.iter().any(|slot| slot.key == key);
        if key.is_empty() || (!is_known && slots.len() == MAX_SLOTS) {
            text.push_str(label);
        } else {
            text.push_str(&format!("{{{key}}}"));
            if !is_known {
                slots.push(Slot { key, label: label.trim().to_string(), hint: String::new() });
            }
        }
        rest = tail;
    }
    text.push_str(rest);
    if slots.is_empty() {
        slots.push(Slot { key: WHOLE_POST.into(), label: "The point".into(), hint: String::new() });
        return (format!("{{{WHOLE_POST}}}"), slots);
    }
    (text, slots)
}

fn blueprint(format: ResearchFormat) -> FormatBlueprint {
    let (skeleton, slots) = skeleton(&format.structure.replace(['{', '}'], ""));
    FormatBlueprint {
        name: format.name,
        archetype: "research".into(),
        hook_formula: format.structure.split_inclusive(['.', ',']).next().unwrap_or(&format.structure).to_string(),
        structural_pattern: format.structure,
        skeleton,
        slots,
        media_hint: "text_only".into(),
    }
}

pub fn from_format(conn: &Connection, profile_id: &str, run_id: &str, index: usize) -> AppResult<FormatRecord> {
    let run = super::get(conn, profile_id, run_id)?.ok_or_else(|| AppError::Validation("That research run is gone. Run research again.".into()))?;
    let format = run.formats.into_iter().nth(index).ok_or_else(|| AppError::Validation("That format is gone. Run research again.".into()))?;
    let known = list_formats(conn, profile_id, false, FormatSort::Working)?.into_iter().find(|f| f.structural_pattern == format.structure);
    if let Some(known) = known {
        return Ok(known);
    }
    let blueprint = blueprint(format).validated(None).map_err(AppError::Validation)?;
    insert_format(conn, profile_id, &blueprint, "manual", None, None)
}
