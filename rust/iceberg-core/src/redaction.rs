//! What is left of a record rated above the caller's ceiling.
//!
//! What the validator reads keeps its truth value (a stub for non-empty prose, tags and references untouched), so
//! a redacted snapshot breaks the same rules as the real one. Prose that no rule reads is cleared, and so is a
//! field that nobody listed here.
use crate::schema::*;

pub const REDACTED: &str = "[REDACTED: content_rating exceeds route clearance]";

fn stub(text: &str) -> String {
    if text.is_empty() { "" } else { REDACTED }.into()
}

/// `rec` as a route cleared up to `ceiling` may see it.
pub fn redact_for_rating(rec: &Record, ceiling: ContentRating) -> Record {
    if rec.content_rating <= ceiling {
        return rec.clone();
    }
    Record {
        id: rec.id.clone(),
        frame_id: rec.frame_id.clone(),
        true_in_story: rec.true_in_story,
        canon_status: rec.canon_status,
        disposition_reason: String::new(),
        scaffolding: rec.scaffolding,
        keep: rec.keep,
        content_rating: rec.content_rating,
        provenance: rec.provenance,
        variance: rec.variance,
        attestation: rec.attestation,
        valid_from_story: rec.valid_from_story,
        valid_until_story: rec.valid_until_story,
        valid_from_page: rec.valid_from_page,
        valid_until_page: rec.valid_until_page,
        supersedes: rec.supersedes.clone(),
        spans: Vec::new(),
        meta: Default::default(),
        body: body(rec.body.clone()),
    }
}

fn body(body: Body) -> Body {
    match body {
        Body::Char(x) => Body::Char(Char {
            tags: x.tags,
            name: x.name,
            public_name: x.public_name,
            aliases: x.aliases,
            lang: x.lang,
            lifecycle: x.lifecycle,
            external_id: x.external_id,
            ..Default::default()
        }),
        Body::Place(x) => Body::Place(Place {
            tags: x.tags,
            name: x.name,
            aliases: x.aliases,
            lang: x.lang,
            parent_place_id: x.parent_place_id,
            external_id: x.external_id,
            ..Default::default()
        }),
        Body::Object(x) => Body::Object(Object {
            tags: x.tags,
            name: x.name,
            aliases: x.aliases,
            lang: x.lang,
            unique: x.unique,
            concealed: x.concealed,
            condition: x.condition,
            quantity: x.quantity,
            external_id: x.external_id,
            ..Default::default()
        }),
        Body::Event(x) => Body::Event(Event {
            tags: x.tags,
            summary: stub(&x.summary),
            t_story: x.t_story,
            t_page: x.t_page,
            location_id: x.location_id,
            role: x.role,
            track: x.track,
            turn_type: x.turn_type,
            actors: x.actors,
            participants: x.participants,
            observers: x.observers,
            kills: x.kills,
            posthumous_actors: x.posthumous_actors,
            mentions: x.mentions,
            teller: x.teller,
            staging_pos: x.staging_pos,
            external_id: x.external_id,
            ..Default::default()
        }),
        Body::Thread(x) => Body::Thread(Thread {
            tags: x.tags,
            summary: stub(&x.summary),
            status: x.status,
            affect_type: x.affect_type,
            mode: x.mode,
            truth_mode: x.truth_mode,
            track: x.track,
            parent_id: x.parent_id,
            setup_event_id: x.setup_event_id,
            payoff_event_id: x.payoff_event_id,
            deadline: x.deadline,
            visibility: x.visibility,
            closed_by: x.closed_by,
            stakes: x.stakes.map(|s| Stakes {
                at_risk: s.at_risk,
                for_char: s.for_char,
                ..Default::default()
            }),
            commitment: x.commitment,
            target_payoff_page: x.target_payoff_page,
            last_touched_page: x.last_touched_page,
            needs_plant_before_page: x.needs_plant_before_page,
            ..Default::default()
        }),
        Body::Want(x) => Body::Want(Want {
            owner: x.owner,
            for_who: x.for_who,
            from: x.from,
            aim: x.aim,
            text: stub(&x.text),
            visibility: x.visibility,
            tags: x.tags,
            ..Default::default()
        }),
        Body::Expectation(x) => Body::Expectation(Expectation {
            target: x.target,
            text: x.text.as_deref().map(stub),
            outcome: x.outcome,
            because_of: x.because_of,
            tags: x.tags,
            ..Default::default()
        }),
        Body::Fact(x) => Body::Fact(Fact {
            tags: x.tags,
            text: stub(&x.text),
            visibility: x.visibility,
            truth_mode: x.truth_mode,
            role: x.role,
            mutability: x.mutability,
            decay_after_story: x.decay_after_story,
            ..Default::default()
        }),
        Body::Group(x) => Body::Group(Group {
            tags: x.tags,
            name: x.name,
            aliases: x.aliases,
            lang: x.lang,
            leader_id: x.leader_id,
            home_place_id: x.home_place_id,
            dissolved: x.dissolved,
            ..Default::default()
        }),
        Body::Constraint(x) => Body::Constraint(Constraint {
            tags: x.tags,
            name: x.name,
            layer: x.layer,
            rigor: x.rigor,
            statement: stub(&x.statement),
            cost_or_consequence: stub(&x.cost_or_consequence),
            enforced_by: x.enforced_by,
            forbids_tags: x.forbids_tags,
            ..Default::default()
        }),
        Body::Part(x) => Body::Part(Part {
            tags: x.tags,
            summary: stub(&x.summary),
            level: x.level,
            parent_id: x.parent_id,
            from_page: x.from_page,
            voice: x.voice,
            seen_by: x.seen_by,
            distance: x.distance,
            dominant: x.dominant,
            ..Default::default()
        }),
        Body::Voice(x) => Body::Voice(Voice {
            tags: x.tags,
            name: x.name,
            char_id: x.char_id,
            person: x.person,
            tense: x.tense,
            knows: x.knows,
            to: x.to,
            ..Default::default()
        }),
        Body::Image(x) => Body::Image(Image {
            tags: x.tags,
            name: x.name,
            parent_id: x.parent_id,
            ..Default::default()
        }),
        Body::Scheme(x) => Body::Scheme(Scheme {
            name: x.name,
            tags: x.tags,
            clock: x.clock,
            roles: x.roles,
            steps: x
                .steps
                .into_iter()
                .map(|s| Step {
                    name: s.name,
                    by: s.by,
                    optional: s.optional,
                    means: None,
                })
                .collect(),
            ..Default::default()
        }),
        Body::Parallel(x) => Body::Parallel(Parallel {
            sides: x.sides,
            parent: x.parent,
            kind: x.kind,
            ground: stub(&x.ground),
            through: x.through,
            measure: x.measure,
            unspoken: x.unspoken,
            tags: x.tags,
            ..Default::default()
        }),
        Body::Play(p) => Body::Play(Play {
            what: p.what,
            scheme: p.scheme,
            name: p.name,
            storyline: p.storyline,
            implied: p.implied,
            reversed: p.reversed,
        }),
        Body::Problem(x) => Body::Problem(Problem {
            tags: x.tags,
            text: stub(&x.text),
            on: x.on,
            because_of: x.because_of,
            status: x.status,
            ..Default::default()
        }),
        Body::Edge(x) => Body::Edge(Edge {
            props: x
                .props
                .into_iter()
                .filter_map(|(key, v)| match Prop::of(x.rel, &key)? {
                    Prop::Text if key == "ground" => Some((
                        key,
                        serde_json::Value::from(stub(v.as_str().unwrap_or_default())),
                    )),
                    Prop::Text => None,
                    _ => Some((key, v)),
                })
                .collect(),
            src: x.src,
            rel: x.rel,
            dst: x.dst,
        }),
        Body::Delivery(x) => Body::Delivery(Delivery {
            recipient_id: x.recipient_id,
            event_id: x.event_id,
            fact_id: x.fact_id,
            channel: x.channel,
            summary: stub(&x.summary),
            t_story: x.t_story,
            seq: x.seq,
        }),
        Body::Belief(x) => Body::Belief(Belief {
            holder: x.holder,
            target: x.target,
            epistemic_state: x.epistemic_state,
            value: if x.value.is_string() {
                Default::default()
            } else {
                x.value
            },
            acquisition: x.acquisition,
            modality: x.modality,
            origin_event_id: x.origin_event_id,
            source_event: x.source_event,
            delivery_id: x.delivery_id,
        }),
        Body::Reader(x) => Body::Reader(Reader {
            target: x.target,
            revealed_at_page: x.revealed_at_page,
            reliability: x.reliability,
            exposure: x.exposure,
        }),
        Body::Signal(x) => Body::Signal(Signal {
            concept: x.concept,
            target: x.target,
            t_page: x.t_page,
            t_story: x.t_story,
            value: x.value,
            phase: x.phase,
            cycle: x.cycle,
            secret: x.secret,
            ..Default::default()
        }),
        Body::Saying(x) => Body::Saying(Saying {
            speaker: x.speaker,
            target: x.target,
            how: x.how,
            // Blank words authorize nothing, so they must not become a stub that does.
            words: if x.words.trim().is_empty() {
                String::new()
            } else {
                REDACTED.into()
            },
            to: x.to,
            private: x.private,
            event_id: x.event_id,
            t_page: x.t_page,
            t_story: x.t_story,
            liken_as: x.liken_as,
            form: x.form,
            ground: String::new(),
            colored_by: x.colored_by,
            angle: x.angle,
            recognized_at: x.recognized_at,
        }),
    }
}
