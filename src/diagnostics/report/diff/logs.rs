use super::{
    BTreeMap, BTreeSet, CaseRecord, GuidanceKey, Value, case, collect_issues_set, guidance_keys,
    push_unique,
};

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Scope<'a> {
    channel: &'a str,
    source: Option<&'a str>,
    level: Option<&'a str>,
    ids: BTreeSet<u64>,
    duration: Option<time::Duration>,
    page: Option<u64>,
    limit: Option<u64>,
}

fn scope(q: &Value) -> Option<Scope<'_>> {
    let channel = q["channel"].as_str()?;
    let source = q["source"].as_str();
    let level = q["level"].as_str();
    // Sanitization collapses unknown providers to "other". They cannot be paired safely.
    if channel == "other" || source == Some("other") || level == Some("other") {
        return None;
    }
    let ids = match &q["id"] {
        Value::Null => BTreeSet::new(),
        Value::Array(ids) => ids.iter().map(Value::as_u64).collect::<Option<_>>()?,
        id => BTreeSet::from([id.as_u64()?]),
    };
    let duration = match (&q["from"], &q["to"]) {
        (Value::Null, Value::Null) => None,
        (from, to) => {
            let span =
                case::timestamp(to.as_str()?).ok()? - case::timestamp(from.as_str()?).ok()?;
            if !span.is_positive() {
                return None;
            }
            Some(span)
        }
    };
    Some(Scope {
        channel,
        source,
        level,
        ids,
        duration,
        page: q["page"].as_u64(),
        limit: q["limit"].as_u64(),
    })
}

fn complete(r: &CaseRecord) -> bool {
    let d = &r.data;
    d["has_more"] != true
        && d["truncated"] != true
        && d["coverage"]["truncated"] != true
        && d["query"]["page"].as_u64().unwrap_or(1) == 1
        && collect_issues_set(d, true).is_empty()
}

pub(super) fn compare<'a>(
    before: &'a [CaseRecord],
    after: &'a [CaseRecord],
    limits: &mut Vec<&'static str>,
    mut paired: impl FnMut(&'a CaseRecord, &'a CaseRecord),
) -> BTreeSet<GuidanceKey> {
    let mut scopes = BTreeMap::new();
    let mut unknown = BTreeSet::new();
    for (side, records) in [before, after].into_iter().enumerate() {
        for rec in records
            .iter()
            .filter(|r| r.kind == "logs" && r.event == "completed")
        {
            let Some(key) = scope(&rec.data["query"]) else {
                push_unique(limits, "logs_not_comparable");
                unknown.extend(guidance_keys(rec));
                continue;
            };
            let pair = scopes.entry(key).or_insert([None, None]);
            if pair[side].replace(rec).is_some() {
                push_unique(limits, "multiple_snapshots_used_latest");
            }
        }
    }
    for pair in scopes.into_values() {
        match pair {
            [Some(b), Some(a)] if complete(b) && complete(a) => paired(b, a),
            _ => {
                push_unique(limits, "logs_not_comparable");
                unknown.extend(pair.into_iter().flatten().flat_map(guidance_keys));
            }
        }
    }
    unknown
}
