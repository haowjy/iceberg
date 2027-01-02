//! A Mermaid diagram of one projected view. It keeps names and links and drops the rest.
use super::*;
use crate::dsl::nfc;
use crate::projections::*;
use crate::schema::*;
use crate::snapshot::Records;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MermaidView {
    /// Nodes boxed by place, with what breaks a rule in red.
    #[default]
    Cluster,
    /// An `implies` edge that backs another edge is drawn as a warrant on it.
    Causal,
    /// Signals over time.
    Dynamics,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum Direction {
    #[default]
    LR,
    TD,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct MermaidOptions {
    pub view: MermaidView,
    /// Draw only what lies within `hops` of this node.
    pub center_id: Option<String>,
    pub hops: usize,
    pub max_nodes: usize,
    pub direction: Direction,
    pub pack: Pack,
}

impl Default for MermaidOptions {
    fn default() -> Self {
        Self {
            view: Default::default(),
            center_id: None,
            hops: 2,
            max_nodes: 35,
            direction: Default::default(),
            pack: Default::default(),
        }
    }
}

fn mermaid_id(raw: &str, prefix: &str) -> String {
    let safe = |c: &char| c.is_ascii_alphanumeric() || *c == '_';
    let chars: Vec<_> = raw.chars().collect();
    let slug: String = chars
        .chunk_by(|a, b| !safe(a) && !safe(b))
        .map(|run| if safe(&run[0]) { run[0] } else { '_' })
        .collect();
    let slug: String = slug.trim_matches('_').chars().take(24).collect();
    let slug = if slug.is_empty() { "id" } else { &slug };
    let hash = &format!("{:x}", Sha256::digest(raw.as_bytes()))[..6];
    format!("{prefix}_{slug}_{hash}")
}

fn node_id(raw: &str) -> String {
    mermaid_id(raw, "n")
}

fn label(text: &str, max: usize) -> String {
    let mut plain = String::new();
    let mut rest = text;
    while let Some((before, tag)) = rest.split_once('<') {
        let Some((_, after)) = tag.split_once('>') else {
            break;
        };
        plain += before;
        rest = after;
    }
    plain += rest;
    let plain = one_line(&plain).replace('"', "'");
    if plain.is_empty() {
        return "unnamed".into();
    }
    if plain.chars().count() <= max {
        return plain;
    }
    let cut: String = plain.chars().take(max - 3).collect();
    format!("{}...", cut.trim_end())
}

/// Draw what `key` may see.
pub fn to_mermaid(
    maps: &RawKbMaps,
    key: &ProjectionKey,
    options: &MermaidOptions,
) -> Result<String, ProjectionError> {
    if options.max_nodes == 0 {
        return Err(ProjectionError::Invalid(
            "max_nodes must be at least 1".into(),
        ));
    }
    let snap = project_snapshot(maps, key)?;
    let near = match &options.center_id {
        Some(center) => Some(near(&snap, &nfc(center), options.hops)?),
        None => None,
    };
    if options.view == MermaidView::Dynamics {
        return dynamics(&snap, near.as_ref());
    }
    let selected: Vec<&Record> = snap
        .nodes()
        .filter(|r| near.as_ref().is_none_or(|near| near.contains(&r.id)))
        .collect();
    let mut lines = vec![format!("flowchart {:?}", options.direction)];
    if selected.len() > options.max_nodes {
        lines.push(format!(
            "%% Truncated: showing {} of {} nodes; pass --center --hops to narrow",
            options.max_nodes,
            selected.len()
        ));
    }
    let kept = &selected[..selected.len().min(options.max_nodes)];
    lines.extend(if options.view == MermaidView::Causal {
        causal(&snap, kept)
    } else {
        by_place(&snap, kept, options.pack)
    });
    Ok(lines.join("\n"))
}

fn near(snap: &Snapshot, center: &str, hops: usize) -> Result<BTreeSet<String>, ProjectionError> {
    let center = snap.node(center).ok_or(ProjectionError::NotFoundOrHidden)?;
    let mut links = node_links(snap);
    // A closure connects a diagram, but does not rank a scene's neighbors.
    for (r, t) in snap.threads() {
        for id in &t.closed_by {
            link(&mut links, &r.id, id);
        }
    }
    for (r, e) in snap.edges() {
        // A warrant or objection concerns whatever the edge it targets connects.
        let mut seen = HashSet::from([r.id.as_str()]);
        let mut stack: Vec<&str> = e.dst.iter().collect();
        while let Some(backed) = stack.pop() {
            if let Some(target) = snap.edge(backed).filter(|_| seen.insert(backed)) {
                link(&mut links, &e.src, &target.src);
                for dst in target.dst.iter() {
                    link(&mut links, &e.src, dst);
                    stack.push(dst);
                }
            }
        }
    }
    Ok(distances([center.id.as_str()], &links)
        .into_iter()
        .filter(|&(id, hop)| hop <= hops && snap.node(id).is_some())
        .map(|(id, _)| id.to_string())
        .collect())
}

fn draw_node(r: &Record) -> String {
    format!(
        "{}[\"{}\"]",
        node_id(&r.id),
        label(r.label().unwrap_or_default(), 64)
    )
}

fn shown_edges<'a>(snap: &'a Snapshot, shown: &HashSet<&str>) -> Vec<(&'a Record, &'a Edge)> {
    snap.edges()
        .filter(|(_, e)| shown.contains(e.src.as_str()) && e.dst.iter().all(|d| shown.contains(d)))
        .collect()
}

fn arrow(e: &Edge) -> String {
    format!(
        "  {} -->|{}| {}",
        node_id(&e.src),
        label(&word(&e.rel), 32),
        e.dst.iter().map(node_id).collect::<Vec<_>>().join(" & ")
    )
}

/// The place each node is boxed under: where it is, else where what it concerns is.
fn homes(snap: &Snapshot) -> HashMap<&str, &str> {
    let mut homes: HashMap<&str, &str> = snap
        .nodes()
        .filter(|r| matches!(r.body, Body::Place(_)))
        .map(|r| (r.id.as_str(), r.id.as_str()))
        .collect();
    for (r, e) in snap.events() {
        if let Some(at) = e.location_id.as_deref().filter(|at| homes.contains_key(at)) {
            homes.insert(&r.id, at);
        }
    }
    // Without a cutoff the snapshot holds every past location, so the latest wins.
    let mut at: Vec<_> = snap
        .edges()
        .filter(|(_, e)| e.rel == Rel::LocatedAt && homes.contains_key(e.dst.first()))
        .filter(|(_, e)| {
            matches!(snap.get(&e.src), Some(r) if matches!(r.body, Body::Char(_) | Body::Object(_)))
        })
        .collect();
    at.sort_by_key(|(r, _)| (r.valid_from_story, r.valid_from_page, &r.id));
    for (_, e) in at {
        homes.insert(&e.src, e.dst.first());
    }
    // A fact may be about a rule, so rules are placed first.
    for rel in [Rel::BoundBy, Rel::About] {
        let mut found: Vec<(&str, &str)> = snap
            .edges()
            .filter(|(_, e)| e.rel == rel)
            .filter_map(|(_, e)| {
                let (known, new) = if rel == Rel::BoundBy {
                    (e.src.as_str(), e.dst.first())
                } else {
                    (e.dst.first(), e.src.as_str())
                };
                Some((*homes.get(known)?, new))
            })
            .collect();
        found.sort_unstable();
        for (place, new) in found {
            homes.entry(new).or_insert(place);
        }
    }
    homes
}

fn by_place(snap: &Snapshot, kept: &[&Record], pack: Pack) -> Vec<String> {
    let homes = homes(snap);
    let mut boxes: BTreeMap<&str, Vec<&Record>> = BTreeMap::new();
    for &r in kept {
        let home = homes.get(r.id.as_str()).copied().unwrap_or_default();
        boxes.entry(home).or_default().push(r);
    }
    let mut lines = Vec::new();
    for (place, members) in boxes {
        let (id, title) = match snap.get(place).and_then(Record::label) {
            Some(title) => (place, title),
            None => ("unassigned", "Unassigned"),
        };
        lines.push(format!(
            "  subgraph {}[\"{}\"]",
            mermaid_id(id, "sg"),
            label(title, 64)
        ));
        lines.extend(members.into_iter().map(|r| format!("    {}", draw_node(r))));
        lines.push("  end".into());
    }
    let shown: HashSet<&str> = kept.iter().map(|r| r.id.as_str()).collect();
    let edges = shown_edges(snap, &shown);
    lines.extend(edges.iter().map(|(_, e)| arrow(e)));
    // Mermaid styles a link by its position among the links.
    let mut position = edges
        .iter()
        .map(|(_, e)| e.dst.as_slice().len())
        .sum::<usize>();
    let mut styles = Vec::new();
    for d in graph_errors(&snap.records, pack) {
        let subject = d.subject_id.as_str();
        let ends = match snap.edge(subject) {
            Some(e) => e
                .dst
                .iter()
                .find(|dst| shown.contains(dst))
                .map(|dst| (e.src.as_str(), dst)),
            None => d
                .witness_ids
                .iter()
                .find(|w| *w != subject && shown.contains(w.as_str()))
                .map(|w| (subject, w.as_str())),
        };
        let Some((a, b)) = ends.filter(|(a, b)| shown.contains(a) && shown.contains(b)) else {
            continue;
        };
        lines.push(format!(
            "  {} -.->|{}| {}",
            node_id(a),
            label(&d.rule_id, 32),
            node_id(b)
        ));
        styles.push(format!(
            "  linkStyle {position} stroke:#dc2626,stroke-width:2px,stroke-dasharray:5 5"
        ));
        position += 1;
    }
    lines.extend(styles);
    lines
}

/// Only what is visible is validated, so an error cannot point to a hidden record.
fn graph_errors(records: &Records, pack: Pack) -> Vec<Diagnostic> {
    let mut report = Report::default();
    for r in records.values() {
        check_record(r, None, &mut report);
    }
    check_graph(records, pack, None, &[], &mut report);
    let mut found = dedup(report.items.into_iter().map(|(_, d)| d).collect());
    found.retain(|d| d.severity == "error");
    found
}

fn causal(snap: &Snapshot, kept: &[&Record]) -> Vec<String> {
    let shown: HashSet<&str> = kept.iter().map(|r| r.id.as_str()).collect();
    let edges = shown_edges(snap, &shown);
    let mut lines: Vec<_> = kept.iter().map(|r| format!("  {}", draw_node(r))).collect();
    lines.extend(edges.iter().map(|(_, e)| arrow(e)));
    // What a warrant on each drawn edge attaches to.
    let mut drawn: HashMap<&str, Vec<String>> = edges
        .iter()
        .map(|(r, e)| {
            (
                r.id.as_str(),
                std::iter::once(node_id(&e.src))
                    .chain(e.dst.iter().map(node_id))
                    .collect(),
            )
        })
        .collect();
    let mut waiting: Vec<_> = snap
        .edges()
        .filter(|(_, e)| {
            e.rel == Rel::Implies
                && e.dst.single().is_some_and(|d| snap.edge(d).is_some())
                && shown.contains(e.src.as_str())
        })
        .collect();
    // A warrant can back another warrant, so each is drawn once its target is.
    loop {
        let (ready, rest): (Vec<_>, Vec<_>) = waiting
            .into_iter()
            .partition(|(_, e)| drawn.contains_key(e.dst.first()));
        if ready.is_empty() {
            return lines;
        }
        for (r, e) in ready {
            let mark = mermaid_id(&r.id, "w");
            let claim = snap.get(&e.src).and_then(Record::label).unwrap_or_default();
            lines.push(format!(
                "  {mark}{{\"{}\"}}",
                label(&format!("warrant: {claim}"), 48)
            ));
            lines.push(format!("  {} -.->|warrants| {mark}", node_id(&e.src)));
            let ends = &drawn[e.dst.first()];
            for (i, end) in ends.iter().enumerate() {
                let role = if i + 1 == ends.len() {
                    "supports"
                } else {
                    "on"
                };
                lines.push(format!("  {mark} -.->|{role}| {end}"));
            }
            drawn.insert(&r.id, vec![mark]);
        }
        waiting = rest;
    }
}

fn dynamics(snap: &Snapshot, near: Option<&BTreeSet<String>>) -> Result<String, ProjectionError> {
    let mut signals: Vec<_> = snap
        .signals()
        .filter(|(_, s)| match (near, &s.target) {
            (Some(near), Some(target)) => near.contains(target),
            _ => true,
        })
        .collect();
    if signals.is_empty() {
        return Err(ProjectionError::Invalid(
            "No signals to chart in this view".into(),
        ));
    }
    let use_page = signals.iter().any(|(_, s)| s.t_page.is_some());
    signals.sort_by_key(|(r, s)| {
        (
            s.t_page.is_none(),
            s.t_page,
            s.t_story.is_none(),
            s.t_story,
            &r.id,
        )
    });
    let mut series: BTreeMap<(&str, &str), BTreeMap<i64, f64>> = BTreeMap::new();
    let mut first: HashMap<(&str, &str), f64> = HashMap::new();
    for (i, (_, s)) in signals.into_iter().enumerate() {
        let name = (s.concept.as_str(), s.target.as_deref().unwrap_or_default());
        let page = s.t_page.filter(|_| use_page);
        let tick = page.or(s.t_story).unwrap_or(i as i64 + 1);
        first.entry(name).or_insert(s.value);
        series.entry(name).or_default().insert(tick, s.value);
    }
    let ticks: BTreeSet<i64> = series.values().flat_map(|p| p.keys().copied()).collect();
    let listed: Vec<_> = ticks.iter().map(i64::to_string).collect();
    let mut lines = vec![
        "xychart-beta".to_string(),
        "    title \"Story Dynamics\"".into(),
        format!("    x-axis [{}]", listed.join(", ")),
    ];
    for (name @ (concept, target), points) in &series {
        let mut value = first[name];
        let values: Vec<_> = ticks
            .iter()
            .map(|tick| {
                value = points.get(tick).copied().unwrap_or(value);
                significant(value)
            })
            .collect();
        let about = snap.get(target).and_then(Record::label).unwrap_or(target);
        let title = if about.is_empty() {
            concept.to_string()
        } else {
            format!("{concept} ({about})")
        };
        lines.push(format!(
            "    line \"{}\" [{}]",
            label(&title, 48),
            values.join(", ")
        ));
    }
    Ok(lines.join("\n"))
}

/// Six significant digits, never with an exponent.
fn significant(value: f64) -> String {
    let rounded: f64 = format!("{value:.5e}").parse().expect("a float");
    format!("{}", rounded + 0.0)
}
