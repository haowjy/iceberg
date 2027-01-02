//! What a view shows, and that a hidden record never changes a byte of it.
use iceberg_core::schema::*;
use iceberg_core::*;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// The records of some Line-DSL.
fn kb(text: &str) -> RawKbMaps {
    let parsed = parse_dsl_files(&[("story.ikb".into(), text.into())]);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    parsed.maps
}
fn view(text: &str, key: &ProjectionKey) -> Snapshot {
    project_snapshot(&kb(text), key).unwrap()
}
fn ids(snap: &Snapshot) -> Vec<&str> {
    snap.records.keys().map(String::as_str).collect()
}
fn at_page(page: i64, key: ProjectionKey) -> ProjectionKey {
    ProjectionKey {
        as_of_page: Some(page),
        ..key
    }
}

#[test]
fn the_specific_room_places_both_the_observer_and_their_bag() {
    let story = r#"
:: a [Char] {"name":"Al"}
:: b [Char] {"name":"Bea"}
:: house [Place] {"name":"House"}
:: attic [Place] {"name":"Attic","parent_place_id":"house"}
:: bag [Object] {"name":"Bag","unique":true}
:: visit [Event] {"summary":"Bea watches","actors":["a"],"observers":["b"],"location_id":"attic","t_story":3}
b -located_at-> house ^at {"valid_from_story":3}
b -holds-> bag ^held {"valid_from_story":3}
"#;
    for key in [ProjectionKey::pov("a"), ProjectionKey::author()] {
        let seen = view(story, &at_story(3, key));
        assert_eq!(seen.locations["b"], "attic");
        assert_eq!(seen.locations["bag"], "attic");
    }
}

#[test]
fn visible_positions_stop_once_and_only_for_the_witness() {
    let story = r#"
:: a [Char] {"name":"Ada"}
:: b [Char] {"name":"Ben"}
:: c [Char] {"name":"Cy"}
:: p [Place] {"name":"Pool"}
:: q [Place] {"name":"Quay"}
a -located_at-> p ^here {"valid_from_story":1}
b -located_at-> p ^there {"valid_from_story":1}
:: go [Event] {"summary":"Ada leaves","actors":["a"],"location_id":"q","t_story":2}
:: r [Place] {"name":"Ridge"}
a -located_at-> r ^back {"valid_from_story":6,"valid_until_story":7}
"#;
    let hidden = r#"
:: s [Place] {"name":"Shed"}
:: hide [Event] {"summary":"Ben walks out","participants":["b"],"location_id":"s","t_story":3}
c -located_at-> p ^late {"valid_from_story":4,"valid_until_story":5}
"#;
    let full = format!("{story}{hidden}");
    for time in [4, 5, 7] {
        let key = at_story(time, ProjectionKey::pov("a"));
        let seen = view(story, &key);
        assert_eq!(seen, view(&full, &key));
        assert_eq!(seen.locations["b"], "p");
        assert_eq!(
            seen.locations.get("a").map(String::as_str),
            (time < 7).then_some("q")
        );
        assert!(seen.get("^here").is_none());
        assert!(seen.get("r").is_none());
    }
    let actual = view(&full, &at_story(7, ProjectionKey::author()));
    assert!(!actual.locations.contains_key("a"));
    assert_eq!(actual.locations["b"], "s");
    assert!(actual.get("^there").is_none());
}

#[test]
fn departures_and_handoffs_stop_later_witnessing_without_closing_by_hand() {
    let story = r#"
:: ann [Char committed] {"name":"Ann"}
:: bo [Char committed] {"name":"Bo"}
:: cy [Char committed] {"name":"Cy"}
:: kitchen [Place committed] {"name":"Kitchen"}
:: garden [Place committed] {"name":"Garden"}
:: knife [Object committed] {"name":"Knife","unique":true}
:: ring [Object committed] {"name":"Ring","unique":true}
bo -located_at-> kitchen ^bo_k [committed] {"valid_from_story":10}
bo -holds-> ring ^bo_ring [committed] {"valid_from_story":10}
bo -located_at-> garden ^bo_g [committed] {"valid_from_story":20}
:: give [Event committed] {"summary":"Bo hands ring to Ann","actors":["bo","ann"],"location_id":"garden","mentions":["ring"],"t_story":20}
ann -holds-> ring ^ann_ring [committed] {"valid_from_story":20}
bo -holds-> knife ^bo_knife [committed] {"valid_from_story":25}
cy -located_at-> kitchen ^cy_k [committed] {"valid_from_story":25}
:: meet [Event committed] {"summary":"Cy meets Bo","actors":["cy","bo"],"location_id":"garden","t_story":30}
"#;
    let cy = view(story, &at_story(35, ProjectionKey::pov("cy")));
    assert!(cy.get("^bo_k").is_none());
    assert!(cy.get("^bo_ring").is_none());
    assert!(cy.get("^bo_knife").is_some());
}

#[test]
fn valid_until_ends_same_start_event_and_flashback_keeps_story_clock_and_tales_keep_history() {
    let story = r#"
:: ann [Char committed] {"name":"Ann"}
:: bo [Char committed] {"name":"Bo"}
:: hero [Char committed] {"name":"Hero"}
:: london [Place committed] {"name":"London"}
:: paris [Place committed] {"name":"Paris"}
:: cafe [Place committed] {"name":"Cafe"}
:: castle [Place committed] {"name":"Castle"}
:: forest [Place committed] {"name":"Forest"}
:: e_now [Event committed] {"summary":"Now","actors":["ann"],"location_id":"london","t_page":1,"t_story":100}
ann -located_at-> cafe ^c [committed] {"valid_from_page":2}
:: e_past [Event committed] {"summary":"Past","actors":["ann"],"location_id":"paris","t_page":20,"t_story":10}
:: e_bo [Event committed] {"summary":"Bo here","actors":["bo"],"location_id":"london","t_page":1,"t_story":10}
bo -located_at-> london ^bo_end [committed] {"valid_from_story":10,"valid_until_story":20}
:: tale [Event committed] {"summary":"A tale","teller":"ann","actors":["ann","bo"],"location_id":"london","t_page":1,"t_story":10}
hero -located_at-> castle ^t1 [committed] {"frame_id":"tale","valid_from_story":1,"valid_from_page":1}
hero -located_at-> forest ^t2 [committed] {"frame_id":"tale","valid_from_story":2,"valid_from_page":2}
"#;
    let by_page = view(story, &at_page(20, ProjectionKey::author()));
    assert_eq!(by_page.locations["ann"], "london");
    let at_25 = view(story, &at_story(25, ProjectionKey::author()));
    assert!(!at_25.locations.contains_key("bo"));
    let bo = view(story, &at_page(5, ProjectionKey::pov("bo")));
    assert!(bo.get("^t1").is_some());
    assert!(bo.get("^t2").is_some());
}

#[test]
fn tentative_traces_and_derived_locations_are_marked() {
    let story = r#"
:: ann [Char committed] {"name":"Ann"}
:: bo [Char committed] {"name":"Bo"}
:: kitchen [Place committed] {"name":"Kitchen"}
:: garden [Place committed] {"name":"Garden"}
:: f1 [Fact tentative] {"text":"Maybe a secret door","visibility":"common","observable_sign":"Draft under the bookcase"}
:: e1 [Event committed] {"summary":"Bo in kitchen","actors":["bo"],"location_id":"kitchen","t_story":10}
:: e2 [Event tentative] {"summary":"Maybe Bo walks out","actors":["bo"],"location_id":"garden","t_story":20}
"#;
    let maps = kb(story);
    let packet =
        build_world_packet(&maps, &ProjectionKey::pov("ann"), "kitchen", &[], false, 15).unwrap();
    assert!(packet
        .render(Detail::Compact)
        .contains("observable [tentative]: Draft under the bookcase"));
    let md = render_pov_markdown(
        &ProjectionKey::pov("ann"),
        packet.items.iter().map(|i| &i.record),
        &packet.traces,
        false,
    );
    assert!(md.contains("- [tentative] Draft under the bookcase"));
    let rel = run_slice(&maps, Slice::Relations, Some("bo"), &Default::default()).unwrap();
    assert_eq!(rel.notes["bo"]["located_at"], "garden");
    assert_eq!(rel.notes["bo"]["located_at_tentative"], true);
}

fn at_story(story: i64, key: ProjectionKey) -> ProjectionKey {
    ProjectionKey {
        as_of_story: Some(story),
        ..key
    }
}

const BASE: &str = r#"
:: c:ann [Char committed] {"name":"Ann"}
:: c:bob [Char committed] {"name":"Bob"}
:: c:cat [Char committed] {"name":"Cat"}
:: p:hall [Place committed] {"name":"Hall"}
:: p:port [Place committed] {"name":"Port"}
:: g:watch [Group committed] {"name":"Watch"}
:: o:lamp [Object committed] {"name":"Lamp"}
:: f:oil [Fact committed] {"spans":[{"doc_id":"ch1","quote":"lamp"}],"text":"The lamp burns oil"}
:: f:tide [Fact committed] {"text":"The tide is out","visibility":"common"}
:: t:who [Thread committed] {"setup_event_id":"e:meet","summary":"Who did it?"}
:: e:meet [Event committed] {"actors":["c:ann","c:bob"],"location_id":"p:hall","summary":"They meet","t_page":2,"t_story":6}
:: e:past [Event committed] {"actors":["c:ann"],"location_id":"p:port","summary":"Years before","t_page":3,"t_story":1}
:: e:trip [Event committed] {"actors":["c:ann","c:cat"],"location_id":"p:port","summary":"They sail","t_page":4,"t_story":8}
c:ann -located_at-> p:hall ^at_ann [committed] {"valid_from_page":1}
c:bob -located_at-> p:hall ^at_bob [committed] {"valid_from_page":1}
c:cat -located_at-> p:port ^at_cat [committed] {"valid_from_page":1}
o:lamp -located_at-> p:hall ^lamp [committed] {"valid_from_page":1}
p:hall -connected_to-> p:port ^road [committed] {"props":{"door":"open"},"valid_from_page":1}
f:oil -about-> o:lamp ^oil [committed] {"valid_from_page":1}
f:tide -about-> p:port ^tide [committed] {"valid_from_page":1}
c:cat -member_of-> g:watch ^watch [committed] {"valid_from_page":1}
e:meet -foreshadows-> e:trip ^sets_up [committed] {"valid_from_page":1}
believes(c:ann, f:oil, knows_true) ^b_oil [committed] {"acquisition":"assumed","valid_from_page":1}
believes(c:ann, f:tide, unaware) ^b_tide [committed] {"acquisition":"assumed","valid_from_page":1}
reader_knows(f:oil, 3, reliable) ^r_oil [committed] {}
reader_knows(f:tide, 4, reliable) ^r_tide [committed] {"exposure":"buried"}
reader_knows(^road, 2, reliable) ^r_road [committed] {}
reader_knows(o:lamp, 3, reliable) ^r_lamp [committed] {}
signal(tension, -, 0.4) ^sig_tension [committed] {"note":"Meeting opens","t_page":2,"t_story":6}
signal(fortune, c:ann, 0.7) ^sig_fortune [committed] {"note":"Ann gains footing","t_page":3,"t_story":1}
"#;

/// Each hidden record is tied to one that both views can see, so a filter that runs too late shows.
const HIDDEN: &[(&str, &str)] = &[
    (
        "parallels",
        r#"
:: par:sides [Parallel committed] {"valid_from_page":1,"sides":["c:ann","c:bob"],"measure":"c:cat","through":["e:meet"]}
:: par:return [Parallel committed] {"in":"par:sides","sides":{"c:ann":"e:meet","c:bob":"e:trip"},"match":"opposite","ground":"UNSEEN difference","unspoken":true}
:: par:gap [Parallel committed] {"in":"par:sides","sides":{"c:bob":"^lamp"}}
:: par:three [Parallel committed] {"valid_from_page":1,"sides":["o:lamp","f:tide","e:meet"]}
says(c:bob,par:return,asserts) ^says_it [committed] {"event_id":"e:meet","words":"UNSEEN echo"}
reader_knows(par:return,4,reliable) ^read_echo [committed] {}
"#,
    ),
    (
        "tellings",
        r#"
:: yarn [Event committed] {"teller":"c:bob","observers":["c:ann"],"summary":"UNSEEN tale","t_page":50,"t_story":50}
:: invented [Event committed] {"frame_id":"yarn","true_in_story":false,"summary":"UNSEEN alibi","actors":["c:ann"],"t_page":50,"t_story":1}
:: history [Event committed] {"frame_id":"yarn","true_in_story":true,"summary":"UNSEEN memory","actors":["c:ann"],"t_page":51,"t_story":2}
:: lore [Fact committed] {"frame_id":"yarn","text":"UNSEEN law","visibility":"common"}
:: taleq [Thread committed] {"summary":"UNSEEN?","setup_event_id":"invented","payoff_event_id":"history","visibility":"common"}
history -caused_by-> invented ^story [committed] {}
reader_knows(^story,51,reliable) ^late_story [committed] {}
reader_knows(lore,50,reliable) ^heard_lore [committed] {}
says(c:bob,f:oil,asserts) ^yarn [committed] {"event_id":"yarn","to":["c:ann"],"words":"UNSEEN oil"}
believes(c:ann,f:oil,knows_true) ^changed [committed] {"source_event":"yarn","acquisition":"inferred","value":"UNSEEN","valid_from_page":50}
believes(c:ann,invented,knows_true) ^taken [committed] {"acquisition":"lied_to","source_event":"yarn","valid_from_page":50}
"#,
    ),
    (
        "reasons",
        r#"
e:trip -caused_by-> e:meet ^undated_reason [committed] {}

f:oil -depends_on-> e:meet + o:lamp ^pair [committed] {"valid_from_page":1}
f:oil -caused_by-> e:meet + o:lamp ^joint_cause [committed] {"valid_from_page":1}
f:oil -depends_on-> e:trip ^scope [committed] {"props":{"ground":"UNSEEN exception"},"valid_from_page":1}
f:tide -counts_against-> f:oil ^against [committed] {"valid_from_page":1}
o:lamp -counts_against-> ^road ^objection [committed] {"valid_from_page":1}
f:tide -counts_against-> ^objection ^rebut [committed] {"valid_from_page":1}
says(c:bob,^road,denies) ^view [committed] {"event_id":"e:meet","words":"UNSEEN denial","supersedes":"^r_oil"}
believes(c:bob,^pair,knows_true) ^b_pair [committed] {"acquisition":"assumed","valid_from_page":1}
reader_knows(^pair,3,reliable) ^pair_read [committed] {}
:: k:style [Constraint committed] {"name":"UNSEEN rule","statement":"UNSEEN style","layer":"style"}
:: v:clerk [Voice committed] {"name":"UNSEEN clerk"}
v:clerk -bound_by-> k:style ^rule [committed] {"props":{"ground":"UNSEEN reason"}}
v:clerk -violates-> k:style ^once [committed] {}
e:meet -violates-> k:style ^v_style [committed] {"props":{"public":true},"valid_from_page":1}
reader_knows(k:style,3,reliable) ^read_rule [committed] {}
"#,
    ),
    (
        "wants and expectations",
        r#"
:: w:oil [Want committed] {"owner":"c:ann","for":"c:bob","text":"UNSEEN fuel","visibility":"secret","valid_from_page":1,"supersedes":"e:past"}
:: w:dark [Want committed] {"owner":"c:bob","from":"w:oil","text":"UNSEEN darkness"}
believes(c:bob, w:dark, unaware) ^blind [committed] {"acquisition":"initial","valid_from_story":1}
w:oil -opposes-> w:dark ^opposed [committed] {}
e:meet -caused_by-> w:oil ^motive [committed] {}
e:meet -grants-> w:oil ^got [committed] {}
e:meet -costs-> w:dark ^paid [committed] {"props":{"price":"UNSEEN price"}}
e:meet -hinders-> w:dark ^blocks [committed] {"valid_from_page":2}
:: x:oil [Expectation committed] {"target":"f:oil","text":"UNSEEN water","outcome":"overturned","because_of":["e:meet"]}
:: x:tide [Expectation committed] {"target":"f:tide","because_of":["e:meet"]}
:: x:bob [Expectation committed] {"target":"c:bob","text":"UNSEEN saint","because_of":["e:meet"]}
e:meet -payoff_for-> x:bob ^turn_bob [committed] {}
e:meet -needs-> f:oil ^need [committed] {"valid_from_page":2}
reader_knows(^need, 2, reliable) ^r_need [committed] {}
says(c:ann, w:oil, hides) ^s_want [committed] {"event_id":"e:meet"}
says(c:bob, w:dark, denies) ^s_dark [committed] {"event_id":"e:meet"}
says(c:bob, x:oil, asserts) ^s_guess [committed] {"event_id":"e:meet","words":"UNSEEN guess"}
"#,
    ),
    (
        "secret_fact",
        r#"
:: f:killer [Fact committed] {"observable_sign":"UNSEEN smell","text":"UNSEEN killer","visibility":"secret"}
f:killer -about-> o:lamp ^killer [committed] {"valid_from_page":1}
f:killer -about-> p:port ^killer_port [committed] {"valid_from_page":1}
reader_knows(f:killer, 40, reliable) ^r_killer [committed] {}
believes(c:ann, f:killer, suspects) ^guess [committed] {"acquisition":"assumed","valid_from_page":1}
delivery(c:ann, sensory_clue) ^told [committed] {"fact_id":"f:killer","summary":"UNSEEN","valid_from_page":1}
says(c:bob, f:killer, asserts) ^told_say [committed] {"to":["c:ann"],"private":true,"words":"UNSEEN","t_page":50}
"#,
    ),
    (
        "secret_thread",
        r#"
:: t:a_plot [Thread committed] {"parent_id":"t:who","payoff_event_id":"e:trip","setup_event_id":"e:meet","summary":"UNSEEN plot","visibility":"secret"}
t:a_plot -depends_on-> e:past ^plot [committed] {"valid_from_page":1}
"#,
    ),
    (
        "covert_and_private_ties",
        r#"
:: g:cult [Group committed] {"home_place_id":"p:hall","name":"UNSEEN Cult"}
c:bob -member_of-> g:watch ^spy [committed] {"props":{"covert":true},"valid_from_page":1}
c:bob -relates_to-> c:cat ^affair [committed] {"props":{"frame":"UNSEEN affair","public":false},"valid_from_page":1}
"#,
    ),
    (
        "concealed_object",
        r#"
:: o:knife [Object committed] {"concealed":true,"name":"UNSEEN knife"}
c:bob -holds-> o:knife ^knife [committed] {"valid_from_page":1}
o:knife -located_at-> p:port ^knife_at [committed] {"valid_from_page":1}
f:oil -about-> o:knife ^oil_knife [committed] {"valid_from_page":1}
"#,
    ),
    (
        "unseen_events",
        r#"
:: e:draft [Event committed] {"actors":["c:bob"],"location_id":"p:hall","summary":"UNSEEN draft"}
:: e:late [Event committed] {"actors":["c:bob"],"location_id":"p:port","summary":"UNSEEN future","t_page":50,"t_story":7}
e:late -payoff_for-> e:meet ^late [committed] {"valid_from_page":1}
reader_knows(f:oil, -, reliable) ^r_withheld [committed] {"exposure":"withheld"}
reader_knows(f:oil, 45, reliable) ^r_later [committed] {"exposure":"flagged"}
"#,
    ),
    (
        "unreferenced_place",
        r#"
:: p:lair [Place committed] {"name":"UNSEEN Lair","parent_place_id":"p:hall"}
"#,
    ),
    (
        "hidden_signals",
        r#"
:: c:ghost [Char committed] {"name":"UNSEEN Ghost"}
signal(tension, c:ann, 0.99) ^sig_secret [committed] {"note":"UNSEEN secret","secret":true,"t_page":2}
signal(dread, -, 0.9) ^sig_secret_global [committed] {"note":"UNSEEN dread","secret":true,"t_page":2}
signal(tension, c:ann, 0.95) ^sig_future [committed] {"note":"UNSEEN future","t_page":40}
signal(tension, -, 0.5) ^sig_undated [committed] {"note":"UNSEEN undated","t_story":6}
signal(fortune, c:ghost, -0.8) ^sig_ghost [committed] {"note":"UNSEEN ghost","t_page":2}
"#,
    ),
    (
        "local_records_of_others",
        r#"
:: f:a_local [Fact committed] {"observable_sign":"UNSEEN sign","text":"UNSEEN local fact"}
f:a_local -about-> c:ann ^local [committed] {"valid_from_page":1}
:: t:a_local [Thread committed] {"parent_id":"t:who","summary":"UNSEEN local thread","visible_sign":"UNSEEN sign"}
believes(c:ann, f:a_local, unaware) ^b_local [committed] {"acquisition":"assumed","valid_from_page":1}
believes(c:ann, t:a_local, misremembers) ^b_local_t [committed] {"acquisition":"assumed","valid_from_page":1}
"#,
    ),
    (
        "schemes",
        r#"
:: s:unseen [Scheme committed] {"name":"UNSEEN pattern","steps":[{"name":"ambush"}],"roles":["spy"],"supersedes":"e:meet"}
plays(c:ann, s:unseen, spy) ^secret_role [committed] {"in":"t:who","valid_from_page":1,"supersedes":"^road"}
plays(e:meet, s:unseen, ambush) ^secret_act [committed] {"reversed":true}
reader_knows(^secret_act, 2, reliable) ^r_act [committed] {}
believes(c:ann, s:unseen, knows_true) ^b_scheme [committed] {"acquisition":"assumed","valid_from_page":1}
believes(c:ann, ^secret_act, knows_true) ^b_act [committed] {"acquisition":"assumed","valid_from_page":1}
says(c:ann, s:unseen, asserts) ^s_plot [committed] {"event_id":"e:meet","words":"UNSEEN reading"}
says(c:ann, ^s_plot, asserts) ^s_about_plot [committed] {"event_id":"e:meet","words":"UNSEEN about reading"}
says(c:bob, ^secret_role, asserts) ^s_role [committed] {"event_id":"e:meet","words":"UNSEEN role talk"}
says(c:bob, o:lamp, likens) ^s_liken [committed] {"event_id":"e:meet","as":"s:unseen","words":"UNSEEN simile"}
believes(c:ann, o:lamp, knows_true) ^b_from_plot [committed] {"acquisition":"told_by","delivery_id":"^s_plot","valid_from_page":1}
:: c:s_lurker [Char committed] {"name":"UNSEEN scheme lurker"}
s:unseen -depends_on-> c:s_lurker ^s_edge [committed] {"valid_from_page":1}
reader_knows(^s_edge, 1, reliable) ^r_s_edge [committed] {}
says(c:ann, ^s_edge, asserts) ^s_about_edge [committed] {"event_id":"e:meet","words":"UNSEEN about scheme edge"}
:: v:s_nar [Voice committed] {"name":"UNSEEN voice","person":"third","tense":"past"}
says(v:s_nar, s:unseen, asserts) ^nar_scheme [committed] {"t_page":2,"words":"UNSEEN nar scheme"}
signal(tension, s:unseen, 0.9) ^sig_scheme [committed] {"note":"UNSEEN scheme sig","t_page":2}
signal(tension, ^secret_act, 0.9) ^sig_act [committed] {"note":"UNSEEN act sig","t_page":2}
"#,
    ),
    (
        "problems_and_rationalizes",
        r#"
:: prob:a_note [Problem committed] {"because_of":["f:oil"],"on":["e:meet"],"text":"UNSEEN problem","tried":["UNSEEN fix"],"supersedes":"e:meet","keep":true}
f:oil -rationalizes-> e:meet ^rat_note [committed] {"valid_from_page":1,"supersedes":"^road"}
^rat_note -rationalizes-> prob:a_note ^rat_chain [committed] {"valid_from_page":1}
reader_knows(^rat_chain, 1, reliable) ^r_chain [committed] {}
says(c:ann, prob:a_note, asserts) ^s_note [committed] {"event_id":"e:meet","words":"UNSEEN complaint"}
reader_knows(^rat_note, 2, reliable) ^r_note [committed] {}
:: f:a_kept [Fact committed] {"keep":true,"text":"UNSEEN kept secret","visibility":"secret"}
"#,
    ),
    (
        "outline",
        r#"
:: part:a_act [Part committed] {"after":"UNSEEN after","before":"UNSEEN before","from_page":1,"level":"UNSEEN level","pace":"summary","summary":"UNSEEN act","supersedes":"e:meet"}
:: part:a_scene [Part committed] {"change":"UNSEEN change","from_page":2,"parent_id":"part:a_act","summary":"UNSEEN scene"}
part:a_scene -located_at-> p:port ^part_at [committed] {"valid_from_page":1}
e:meet -depends_on-> part:a_scene ^part_of [committed] {"valid_from_page":1}
believes(c:ann, part:a_scene, knows_true) ^b_part [committed] {"acquisition":"assumed","valid_from_page":1}
reader_knows(part:a_scene, 2, reliable) ^r_part [committed] {}
signal(tension, part:a_scene, 0.9) ^sig_part [committed] {"note":"UNSEEN part","t_page":2}
:: c:a_lurker [Char committed] {"name":"UNSEEN lurker"}
part:a_scene -contains-> c:a_lurker ^part_has [committed] {"valid_from_page":1}
reader_knows(^part_has, 1, reliable) ^r_part_has [committed] {}
"#,
    ),
    (
        "voices_images_sayings",
        r#"
:: v:nar [Voice committed] {"name":"UNSEEN narrator","person":"third","tense":"past","traits":["UNSEEN trait"]}
:: i:fire [Image committed] {"name":"UNSEEN fire"}
o:lamp -evokes-> i:fire ^evokes_fire [committed] {"valid_from_page":1}
says(v:nar, f:oil, hides) ^nar_hides [committed] {"t_page":2}
says(v:nar, o:lamp, asserts) ^nar_future [committed] {"t_page":50,"words":"UNSEEN future","supersedes":"^r_oil"}
says(c:bob, o:lamp, asserts) ^bob_private [committed] {"event_id":"e:meet","to":["c:cat"],"private":true,"t_page":50,"words":"UNSEEN whisper","angle":"unknowing","colored_by":"v:nar"}
"#,
    ),
];
/// These leak only across the two audiences.
const HIDDEN_FROM_ANN: &str = r#"
c:bob -relates_to-> c:ann ^pity [committed] {"valid_from_page":2,"props":{"frame":"UNSEEN pity"},"supersedes":"^at_ann"}
c:bob -located_at-> p:port ^offstage [committed] {"valid_from_page":7}
c:cat -holds-> o:lamp ^later_hold [committed] {"valid_from_page":7}
e:trip -caused_by-> e:meet ^why [committed] {"valid_from_page":5}
f:oil -implies-> f:tide ^prove [committed] {"valid_from_page":5}
f:oil -refutes-> f:tide ^disprove [committed] {"valid_from_page":5}

:: f:irony [Fact committed] {"text":"UNSEEN irony","visibility":"secret"}
reader_knows(f:irony, 3, reliable) ^r_irony [committed] {}
reader_knows(f:oil, 5, reliable) ^r_oil2 [committed] {"exposure":"flagged"}
believes(c:bob, f:oil, misremembers) ^b_bob [committed] {"acquisition":"assumed"}
:: part:irony [Part committed] {"from_page":1,"summary":"UNSEEN part"}
:: e:irony [Event committed] {"actors":["c:bob"],"summary":"UNSEEN meeting","t_page":1,"t_story":1}
believes(c:ann, part:irony, knows_true) ^b_irony [committed] {"acquisition":"observed","source_event":"e:irony"}
:: s:irony [Scheme committed] {"name":"UNSEEN irony scheme","steps":[{"name":"turn"}]}
believes(c:ann, s:irony, knows_true) ^b_s_irony [committed] {"acquisition":"observed","source_event":"e:irony"}
:: v:omniscient [Voice committed] {"name":"UNSEEN voice","person":"third","tense":"past"}
says(v:omniscient, o:lamp, asserts) ^nar_note [committed] {"t_page":2,"words":"UNSEEN narrator line"}
:: other_yarn [Event committed] {"teller":"c:bob","observers":["c:cat"],"summary":"UNSEEN hearth tale","t_page":2,"t_story":5}
:: cast_ann [Event committed] {"frame_id":"other_yarn","summary":"UNSEEN play about Ann","actors":["c:ann"],"t_page":2,"t_story":1,"true_in_story":false}
:: voice_yarn [Event committed] {"teller":"v:omniscient","summary":"UNSEEN narrator parable","t_page":2,"t_story":5}
:: voice_beat [Event committed] {"frame_id":"voice_yarn","summary":"UNSEEN parable beat","actors":["c:ann"],"t_page":2,"t_story":1}
says(c:bob, o:lamp, asserts) ^bob_cat [committed] {"event_id":"e:meet","to":["c:cat"],"private":true,"words":"UNSEEN private line","supersedes":"^at_ann"}
"#;
const HIDDEN_FROM_READER: &str = r#"
e:trip -caused_by-> e:meet ^reason [committed] {"valid_from_page":11,"supersedes":"^road"}

believes(c:bob, f:oil, misremembers) ^b_bob [committed] {"acquisition":"assumed"}
believes(c:cat, f:tide, suspects) ^b_cat [committed] {"acquisition":"assumed"}
"#;
const HIDDEN_IDS: &[&str] = &[
    "^undated_reason",
    "par:sides",
    "par:return",
    "par:gap",
    "par:three",
    "^says_it",
    "^read_echo",
    "yarn",
    "invented",
    "lore",
    "taleq",
    "^taken",
    "^pair",
    "^joint_cause",
    "^view",
    "k:style",
    "^v_style",
    "^objection",
    "^rebut",
    "^b_pair",
    "f:killer",
    "t:a_plot",
    "g:cult",
    "o:knife",
    "e:draft",
    "e:late",
    "p:lair",
    "c:ghost",
    "f:a_local",
    "t:a_local",
    "prob:a_note",
    "s:unseen",
    "^secret_act",
    "^secret_role",
    "^rat_note",
    "v:nar",
    "i:fire",
];

/// Everything a caller could ask of one view, probes for hidden and missing IDs alike.
fn transcript(maps: &RawKbMaps, key: &ProjectionKey) -> Vec<String> {
    let mut log = Vec::new();
    let mut say = |what: String, answer: Result<String, ProjectionError>| {
        log.push(match answer {
            Ok(answer) => format!("{what}: {answer}"),
            Err(error) => format!("{what}: refused: {error}"),
        });
    };
    let details = [Detail::Full, Detail::Compact, Detail::NamesOnly];
    let snap = project_snapshot(maps, key).unwrap();
    say("snapshot".into(), Ok(json!(snap).to_string()));
    for detail in details {
        say("dsl".into(), Ok(render_dsl(snap.records.values(), detail)));
    }
    say(
        "markdown".into(),
        Ok(render_pov_markdown(key, snap.records.values(), &[], false)),
    );

    for text in [
        "lamp",
        "lamp p",
        "Ann Bob Cat Hall",
        "UNSEEN killer knife lair cult",
        "e:",
        "t:a_plot",
        "",
    ] {
        for (limit, offset) in [(1, 0), (3, 0), (15, 0), (2, 1), (2, 3), (2, 20)] {
            for kinds in [
                None,
                Some(vec!["Fact".to_string(), "Object".to_string()]),
                Some(vec!["Scheme".to_string()]),
            ] {
                let found = find_records(
                    maps,
                    key,
                    text,
                    kinds.as_ref().map(|k| &k[..]),
                    limit,
                    offset,
                );
                say(
                    format!("find {text} {limit} {offset}"),
                    found.map(|f| json!(f).to_string()),
                );
            }
        }
    }
    let probes = [
        "c:ann",
        "c:bob",
        "p:hall",
        "o:lamp",
        "e:meet",
        "t:who",
        "x:missing",
    ];
    let probes = || probes.iter().chain(HIDDEN_IDS);
    for &slice in Slice::ALL {
        let target = slice.target().map(|_| match slice {
            Slice::WhatKnows => "c:ann",
            Slice::Scheme => "s:unseen",
            Slice::Sightlines => "p:hall",
            _ => "o:lamp",
        });
        let options = SliceOptions {
            limit: Some(2),
            ..SliceOptions::for_key(key)
        };
        say(
            slice.name(),
            run_slice(maps, slice, target, &options).map(|r| json!(r).to_string()),
        );
    }
    for view in [
        MermaidView::Cluster,
        MermaidView::Causal,
        MermaidView::Dynamics,
    ] {
        for max_nodes in [2, 35] {
            let options = MermaidOptions {
                view,
                max_nodes,
                ..Default::default()
            };
            say(
                format!("{view:?} {max_nodes}"),
                to_mermaid(maps, key, &options),
            );
        }
        for center in probes() {
            let options = MermaidOptions {
                view,
                center_id: Some(center.to_string()),
                ..Default::default()
            };
            say(
                format!("{view:?} {center}"),
                to_mermaid(maps, key, &options),
            );
        }
    }
    if key.mode == ProjectionMode::Pov {
        for place in ["p:hall", "p:port", "x:missing"] {
            for limit in [1, 4, 15] {
                for known in [true, false] {
                    let chars = ["c:bob".to_string()];
                    let packet = build_world_packet(maps, key, place, &chars, known, limit);
                    let what = format!("scene {place} {limit} {known}");
                    say(what.clone(), packet.clone().map(|p| json!(p).to_string()));
                    for detail in details {
                        say(what.clone(), packet.clone().map(|p| p.render(detail)));
                    }
                }
            }
        }
        for hidden in probes() {
            // A caller who may not choose the scene learns nothing by naming one.
            let packet = build_world_packet(maps, key, hidden, &[], true, 15);
            say(
                format!("known scene {hidden}"),
                packet.map(|p| json!(p).to_string()),
            );
        }
        for limit in [1, 5, 6, 7, 15] {
            let options = SliceOptions {
                as_of_story: key.as_of_story,
                as_of_page: key.as_of_page,
                max_content_rating: key.max_content_rating,
                inside: key.inside.clone(),
                limit: Some(limit),
                ..Default::default()
            };
            let known = run_slice(maps, Slice::WhatKnows, key.pov_char_id.as_deref(), &options);
            say(
                format!("what_knows {limit}"),
                known.map(|k| json!(k).to_string()),
            );
        }
    }
    log
}

/// `hiding` must read exactly as `public`, a transcript, does.
fn assert_same(hiding: &str, public: &[String], key: &ProjectionKey, case: &str) {
    for (got, expected) in transcript(&kb(hiding), key).iter().zip(public) {
        assert_eq!(got, expected, "{case}, {:?}", key.mode);
        // A query can hold the word; no answer may.
        assert!(!got.split_once(": ").unwrap().1.contains("UNSEEN"));
    }
}

#[test]
fn a_hidden_record_changes_nothing_in_a_restricted_view() {
    let all: String = HIDDEN.iter().map(|(_, text)| *text).collect();
    let quoting = ProjectionKey {
        include_quotes: true,
        ..ProjectionKey::reader(10)
    };
    let keys = [
        (at_page(10, ProjectionKey::pov("c:ann")), HIDDEN_FROM_ANN),
        (ProjectionKey::reader(10), HIDDEN_FROM_READER),
        (quoting, HIDDEN_FROM_READER),
    ];
    for (key, other_audience) in keys {
        let log = transcript(&kb(BASE), &key);
        let more = [("all", all.as_str()), ("other audience", other_audience)];
        for (case, hidden) in HIDDEN.iter().copied().chain(more) {
            assert_same(&format!("{BASE}{hidden}"), &log, &key, case);
        }
        let answer = |what: &str| {
            let found = log.iter().find(|line| line.starts_with(what)).unwrap();
            found[what.len()..].to_string()
        };
        assert!(answer("Cluster 35").contains("c_ann"));
        assert!(answer("find lamp 15").contains("o:lamp"));
        for id in HIDDEN_IDS {
            assert_eq!(
                answer(&format!("Cluster {id}")),
                answer("Cluster x:missing")
            );
        }
    }
}

#[test]
fn every_hidden_class_would_show_up_if_it_leaked() {
    for (case, hidden) in HIDDEN {
        let author = |text: &str| transcript(&kb(text), &ProjectionKey::author());
        assert_ne!(author(&format!("{BASE}{hidden}")), author(BASE), "{case}");
    }
}

#[test]
fn rewording_what_only_the_author_sees_changes_nothing() {
    let story = |word: &str| {
        let private = r#"
:: c:zed [Char committed] {"name":"@@","public_name":"Zed","aliases":["@@"],"description":"@@","tags":["@@"],"wound":"@@","disposition_reason":"@@","meta":{"n":"@@"}}
c:zed -located_at-> p:hall ^at_zed [committed] {"valid_from_page":1,"props":{"custom":"@@"},"spans":[{"doc_id":"@@","quote":"@@"}]}
:: k:law [Constraint committed] {"name":"Law","statement":"No fire","forbids_tags":["@@"]}
:: t:open [Thread committed] {"summary":"Who is Zed?","visibility":"common","valid_from_page":1,"description":"@@","stakes":{"at_risk":["c:zed"]}}
says(c:bob, f:oil, likens) ^say_reword [committed] {"event_id":"e:meet","as":"o:lamp","form":"simile","ground":"@@","angle":"sense","colored_by":"c:ann","recognized_at":9,"words":"Like a lamp"}
reader_knows(c:zed, 1, reliable) ^r_zed [committed] {}
"#;
        format!("{BASE}{}", private.replace("@@", word))
    };
    for key in [
        at_page(10, ProjectionKey::pov("c:ann")),
        ProjectionKey::reader(10),
    ] {
        let log = transcript(&kb(&story("UNSEEN")), &key);
        assert_same(&story("UNSEEN and rather longer"), &log, &key, "reworded");
        assert!(ids(&view(&story("x"), &key)).contains(&"c:zed"));
    }
}

#[test]
fn a_reference_to_a_hidden_record_reads_as_none() {
    // Each `@{...}` is there only in the story that hides something.
    let story = r#"
:: k:law [Constraint committed] {"name":"Law","statement":"No fire","visibility":"common","valid_from_page":1@{,"enforced_by":"c:ghost"}}
:: t:open [Thread committed] {"summary":"Who?","visibility":"common","setup_event_id":"e:meet"@{,"parent_id":"t:a_plot","payoff_event_id":"e:late","closed_by":["e:late"],"status":"resolved"}}
:: t:shut [Thread committed] {"summary":"When?","visibility":"common","setup_event_id":"e:meet"@{,"closed_by":["e:late"],"status":"refuted"}}
:: p:yard [Place committed] {"name":"Yard"}
:: g:guild [Group committed] {"name":"Guild"@{,"leader_id":"c:ghost","home_place_id":"p:lair"}}
:: e:again [Event committed] {"summary":"Again","t_page":3,"location_id":"p:yard","actors":["c:ann"]@{,"mentions":["f:killer"]}}
c:ann -member_of-> g:guild ^guild [committed] {"valid_from_page":1}
e:again -violates-> k:law ^breach [committed] {"valid_from_page":1,"props":{"public":true,"detected":true@{,"waiver_ref":"f:killer","waiver_scope":"UNSEEN","cost_note":"UNSEEN"}}}
:: e:unseen_p2 [Event committed] {"summary":"Bob alone","t_page":2,"location_id":"p:yard","actors":["c:bob"]}
believes(c:ann, e:again, knows_true) ^b_again [committed] {"acquisition":"inferred","valid_from_page":1@{,"source_event":"e:unseen_p2"}}
says(c:bob, o:lamp, asserts) ^say_ref [committed] {"event_id":"e:meet","words":"Bright lamp"@{,"to":["c:ghost"],"colored_by":"c:ghost"}}
reader_knows(g:guild, 3, reliable) ^r_guild [committed] {}
"#;
    let (mut plain, mut naming) = (String::new(), String::new());
    for (i, part) in story.split("@{").enumerate() {
        // The braces of what follows balance, so its own closing one is the first left over.
        let mut depth = 0;
        let end = part.find(|c| {
            depth += i32::from(c == '{') - i32::from(c == '}');
            i > 0 && depth < 0
        });
        let (hidden, rest) = end.map_or(("", part), |end| (&part[..end], &part[end + 1..]));
        naming += &format!("{hidden}{rest}");
        plain += rest;
    }
    let hidden: String = HIDDEN.iter().map(|(_, text)| *text).collect();
    for key in [
        at_page(10, ProjectionKey::pov("c:ann")),
        ProjectionKey::reader(10),
    ] {
        let log = transcript(&kb(&format!("{BASE}{plain}")), &key);
        assert!(["t:open", "t:shut", "e:again", "g:guild", "^breach"]
            .iter()
            .all(|id| log[0].contains(id)));
        assert_same(&format!("{BASE}{hidden}{naming}"), &log, &key, "naming");
    }
}

#[test]
fn a_character_sees_only_what_there_is_a_reason_to_show() {
    let text = r#"
:: c:ann [Char committed] {"name":"Ann"}
:: c:bob [Char committed] {"name":"Bob"}
:: f:local [Fact committed] {"text":"x"}
:: f:common [Fact committed] {"text":"x","visibility":"common"}
:: f:hunch [Fact committed] {"text":"x"}
:: f:sure [Fact committed] {"text":"x","visibility":"secret"}
:: f:secret_hunch [Fact committed] {"text":"x","visibility":"secret"}
:: f:denied [Fact committed] {"text":"x"}
:: e:elsewhere [Event committed] {"summary":"x","actors":["c:ann"]}
:: e:here [Event committed] {"summary":"x","actors":["c:bob"]}
:: e:dreamt [Event committed] {"summary":"x","actors":["c:bob"],"frame_id":"e:elsewhere"}
:: t:local [Thread committed] {"summary":"x"}
:: t:elsewhere [Thread committed] {"summary":"x","setup_event_id":"e:elsewhere"}
:: t:witnessed [Thread committed] {"summary":"x","setup_event_id":"e:here"}
:: t:secret [Thread committed] {"summary":"x","setup_event_id":"e:here","visibility":"secret"}
:: t:common [Thread committed] {"summary":"x","visibility":"common"}
believes(c:bob, f:hunch, suspects) ^b1 [committed] {"acquisition":"inferred"}
believes(c:bob, f:sure, knows_true) ^b2 [committed] {"acquisition":"assumed"}
believes(c:bob, f:secret_hunch, uncertain) ^b3 [committed] {"acquisition":"assumed"}
believes(c:bob, f:denied, believes_false) ^b4 [committed] {"acquisition":"assumed"}
"#;
    let snap = view(text, &ProjectionKey::pov("c:bob"));
    assert_eq!(
        ids(&snap),
        ["^b1", "^b2", "c:bob", "e:here", "f:common", "f:hunch", "f:sure", "t:common",]
    );
    let brief = render_dsl(snap.records.values(), Detail::Compact);
    assert!(brief.contains("believes(c:bob, f:sure, certain)") && !brief.contains("knows_true"));
}

#[test]
fn proximity_requires_a_shared_place_or_a_meeting_at_the_time() {
    let story = r#"
:: a [Char committed] {"name":"Ada"}
:: b [Char committed] {"name":"Bert"}
:: c [Char committed] {"name":"Cal"}
:: p [Place committed] {"name":"Pier"}
:: q [Place committed] {"name":"Quay"}
:: hat [Object committed] {"name":"Hat"}
:: meeting [Event committed] {"summary":"Three meet","actors":["a","b","c"],"t_story":2}
a -located_at-> p ^a [committed] {"valid_from_story":1}
b -located_at-> p ^b [committed] {"valid_from_story":3}
c -located_at-> q ^c [committed] {"valid_from_story":3}
b -holds-> hat ^held [committed] {"valid_from_story":3}
c -holds-> hat ^then [committed] {"valid_from_story":2}
c -holds-> hat ^later [committed] {"valid_from_story":3}
c -relates_to-> a ^pity [committed] {"valid_from_story":2}
b -relates_to-> c ^friends [committed] {"props":{"public":true},"valid_from_story":2}
a -member_of-> guild ^own [committed] {"valid_from_story":2}
:: guild [Group committed] {"name":"Guild"}
believes(a, ^pity, knows_true) ^learned [committed] {"acquisition":"inferred","valid_from_story":5}
"#;
    let before = view(story, &at_story(4, ProjectionKey::pov("a")));
    let separate = story.replace(
        "\"valid_from_story\":1}",
        "\"valid_from_story\":1,\"valid_until_story\":3}",
    );
    let visits = view(&separate, &ProjectionKey::pov("a"));
    assert!(visits.get("^b").is_none() && visits.get("^held").is_none());
    for id in ["^a", "^b", "^held", "^then", "^friends", "^own", "guild"] {
        assert!(before.get(id).is_some(), "missed {id}");
    }
    for id in ["^c", "q", "^later", "^pity"] {
        assert!(before.get(id).is_none(), "leaked {id}");
    }
    let after = view(story, &at_story(5, ProjectionKey::pov("a")));
    assert!(after.get("^pity").is_some() && after.get("^learned").is_some());
}

#[test]
fn only_the_assertion_at_this_telling_discloses_its_secret() {
    let story = r#"
:: a [Char committed] {"name":"Ann"}
:: b [Char committed] {"name":"Bo"}
:: c [Char committed] {"name":"Cy"}
:: t [Event committed] {"summary":"Tale","t_page":1,"teller":"b","observers":["a","c"]}
:: u [Event committed] {"summary":"Second tale","t_page":2,"teller":"b","observers":["a","c"]}
:: secret [Fact committed] {"frame_id":"t","text":"UNSEEN","visibility":"secret"}
:: hidden [Fact committed] {"frame_id":"t","text":"UNSEEN"}
:: shadow [Char committed] {"frame_id":"t","name":"UNSEEN stranger"}

:: truth [Fact committed] {"frame_id":"t","text":"UNSEEN too","visibility":"secret"}
believes(a, truth, knows_true) ^inside [committed] {"frame_id":"t","valid_from_page":1,"acquisition":"initial"}
"#;
    let line = r#"says(b, secret, asserts) ^line [committed] {"event_id":"t","words":"I did it","t_page":4,"private":true,"to":["a"]}"#;
    let told = format!("{story}{line}");
    let listener = at_page(4, ProjectionKey::pov("a"));
    assert_same(
        &told,
        &transcript(&kb(story), &at_page(4, ProjectionKey::pov("c"))),
        &at_page(4, ProjectionKey::pov("c")),
        "whisper",
    );
    for key in [
        at_page(3, ProjectionKey::pov("a")),
        ProjectionKey::reader(4),
    ] {
        assert!(!json!(view(&told, &key)).to_string().contains("UNSEEN"));
    }
    let ann = view(&told, &listener);
    assert!(ann.get("secret").is_some());
    assert!(ann.get("hidden").is_none() && ann.get("truth").is_none());
    for other in [
        line.replace("asserts", "denies"),
        line.replace("\"t\"", "\"u\""),
        line.replace("I did it", " "),
    ] {
        let text = format!("{story}{other}\nbelieves(a, secret, knows_true) ^bad [committed] {{\"acquisition\":\"told_by\",\"delivery_id\":\"^line\"}}");
        assert!(view(&text, &listener).get("secret").is_none());
    }
}

#[test]
fn a_character_knows_more_of_themselves_than_others_do() {
    let text = r#"
:: p:hall [Place committed] {"name":"Hall"}
:: c:bob [Char committed] {"name":"Bob"}
:: c:amber [Char committed] {"name":"UNSEEN","aliases":["UNSEEN"],"public_name":"Amber","public_role":"Clerk","description":"UNSEEN","skills_and_limits":["Forges"],"boundaries":["No blood"]}
c:amber -located_at-> p:hall ^a [committed] {}
c:bob -located_at-> p:hall ^b [committed] {}
"#;
    let amber = |who: &str| match &view(text, &ProjectionKey::pov(who)).records["c:amber"].body {
        Body::Char(c) => c.clone(),
        _ => unreachable!(),
    };
    let seen = Char {
        name: "Amber".into(),
        public_role: "Clerk".into(),
        ..Default::default()
    };
    assert_eq!(amber("c:bob"), seen);
    let own = Char {
        skills_and_limits: vec!["Forges".into()],
        boundaries: vec!["No blood".into()],
        ..seen
    };
    assert_eq!(amber("c:amber"), own);
}

#[test]
fn a_reader_waits_for_the_reveal_and_reads_only_quotes_already_passed() {
    let text = r#"
:: e:setup [Event committed] {"summary":"Ann waits","t_page":1,"spans":[{"doc_id":"ch1","quote":"Ann waited"},{"doc_id":"ch9","quote":"LATER"}]}
:: t:question [Thread committed] {"summary":"Who will arrive?","visibility":"secret","setup_event_id":"e:setup","spans":[{"doc_id":"ch9","quote":"LATER"}]}
reader_knows(t:question, 2, reliable) ^r1 [committed] {}
"#;
    let reader = |page, include_quotes| {
        let key = ProjectionKey {
            include_quotes,
            ..ProjectionKey::reader(page)
        };
        view(text, &key)
    };
    assert_eq!(ids(&reader(1, false)), ["e:setup"]);
    let snap = reader(2, true);
    assert_eq!(ids(&snap), ["^r1", "e:setup", "t:question"]);
    assert_eq!(snap.records["e:setup"].spans.len(), 1);
    assert!(!json!(snap).to_string().contains("LATER"));
    assert!(!json!(reader(2, false)).to_string().contains("waited"));
}

#[test]
fn hidden_and_missing_records_fail_alike() {
    let maps = kb(BASE);
    let missing = Err(ProjectionError::NotFoundOrHidden);
    assert_eq!(
        project_snapshot(&maps, &ProjectionKey::pov("c:nobody")),
        missing
    );
    assert_eq!(
        project_snapshot(&maps, &ProjectionKey::pov("p:hall")),
        missing
    );
    assert_eq!(
        ProjectionError::NotFoundOrHidden.to_string(),
        "NOT_FOUND_OR_HIDDEN"
    );
}

#[test]
fn a_record_waits_for_the_latest_of_its_dates() {
    let text = r#"
:: c:bob [Char committed] {"name":"Bob"}
:: e:seen [Event committed] {"summary":"x","actors":["c:bob"],"t_page":5,"t_story":3}
:: e:early_note [Event committed] {"summary":"x","actors":["c:bob"],"valid_from_page":2,"t_page":6,"t_story":1}
:: f:rain [Fact committed] {"text":"x","valid_from_page":2,"valid_from_story":1}
:: t:why [Thread committed] {"summary":"x","visibility":"common","setup_event_id":"e:seen","valid_from_page":1,"valid_from_story":1}
delivery(c:bob, visual_action) ^d [committed] {"event_id":"e:seen","fact_id":"f:rain","summary":"x","valid_from_page":1}
believes(c:bob, f:rain, knows_true) ^b [committed] {"acquisition":"observed","delivery_id":"^d","valid_from_page":1}
"#;
    let bob = || ProjectionKey::pov("c:bob");
    assert_eq!(ids(&view(text, &at_page(4, bob()))), ["c:bob"]);
    let by_five = ["^b", "^d", "c:bob", "e:seen", "f:rain", "t:why"];
    assert_eq!(ids(&view(text, &at_page(5, bob()))), by_five);
    assert_eq!(
        ids(&view(text, &at_story(2, bob()))),
        ["c:bob", "e:early_note"]
    );
}

#[test]
fn a_flashback_hides_what_was_learned_later_in_the_story() {
    let text = r#"
:: c:bob [Char committed] {"name":"Bob"}
:: e:war [Event committed] {"summary":"x","actors":["c:bob"],"t_page":1,"t_story":100}
:: e:youth [Event committed] {"summary":"x","actors":["c:bob"],"t_page":9,"t_story":1}
:: f:betrayal [Fact committed] {"text":"x"}
believes(c:bob, f:betrayal, knows_true) ^b [committed] {"acquisition":"observed","source_event":"e:war"}
"#;
    let bob = || ProjectionKey::pov("c:bob");
    assert_eq!(ids(&view(text, &at_story(1, bob()))), ["c:bob", "e:youth"]);
    let early = ["^b", "c:bob", "e:war", "f:betrayal"];
    assert_eq!(ids(&view(text, &at_page(1, bob()))), early);
}

#[test]
fn records_that_cite_each_other_are_still_dated() {
    let text = r#"
:: c:bob [Char committed] {"name":"Bob"}
:: e:late [Event committed] {"summary":"x","actors":["c:bob"],"t_page":7}
believes(c:bob, ^b2, knows_true) ^b1 [committed] {"acquisition":"observed","valid_from_page":1}
believes(c:bob, ^b1, knows_true) ^b2 [committed] {"acquisition":"observed","source_event":"e:late"}
"#;
    let (snap, dates) = dated_snapshot(&kb(text), &QueryContext::default()).unwrap();
    assert_eq!(snap.records.len(), 4);
    assert_eq!((dates["^b1"].page, dates["^b2"].page), (Some(7), Some(7)));
    let at_six = QueryContext {
        as_of_page: Some(6),
        ..Default::default()
    };
    assert_eq!(ids(&snapshot(&kb(text), &at_six).unwrap()), ["c:bob"]);
}

#[test]
fn a_replacement_hides_the_old_record_only_while_it_stands() {
    let text = r#"
:: f:old [Fact committed] {"text":"x"}
:: f:new [Fact tentative] {"text":"x","supersedes":"f:old"}
:: f:cut [Fact shelved] {"text":"x","supersedes":"f:new"}
"#;
    let shown = |q: QueryContext| {
        let snap = snapshot(&kb(text), &q).unwrap();
        ids(&snap).join(" ")
    };
    let q = QueryContext::default;
    assert_eq!(shown(q()), "f:new");
    assert_eq!(
        shown(QueryContext {
            canon_only: true,
            ..q()
        }),
        "f:old"
    );
    let all = QueryContext {
        include_shelved: true,
        ..q()
    };
    assert_eq!(shown(all.clone()), "f:cut f:new");
    assert_eq!(
        shown(QueryContext {
            include_superseded: true,
            ..all
        }),
        "f:cut f:new f:old"
    );
}

#[test]
fn a_rating_ceiling_clears_prose_and_keeps_structure() {
    let text = r#"
:: c:ann [Char committed] {"name":"Ann","content_rating":"mature","wound":"GORE","description":"GORE","tags":["t"]}
:: e:fight [Event committed] {"summary":"GORE","content_rating":"mature","t_page":2,"actors":["c:ann"],"spans":[{"doc_id":"ch1","quote":"GORE"}],"meta":{"n":"GORE"}}
:: t:end [Thread committed] {"summary":"GORE","content_rating":"mature","visible_sign":"GORE","description":"GORE","stakes":{"at_risk":["c:ann"]}}
c:ann -relates_to-> c:ann ^e [committed] {"content_rating":"mature","props":{"trust":1,"status_label":"GORE","custom":"GORE"}}
delivery(c:ann, visual_action) ^d [committed] {"summary":"GORE","content_rating":"mature"}
says(c:ann, e:fight, likens) ^s [committed] {"as":"e:fight","form":"simile","ground":"GORE","words":"GORE","content_rating":"mature"}
says(c:ann, e:fight, asserts) ^s_blank [committed] {"words":" ","content_rating":"mature"}
believes(c:ann, e:fight, suspects) ^b [committed] {"acquisition":"assumed","value":"GORE","content_rating":"mature"}
"#;
    let rated = |ceiling| {
        let q = QueryContext {
            max_content_rating: Some(ceiling),
            ..Default::default()
        };
        snapshot(&kb(text), &q).unwrap()
    };
    assert_eq!(
        rated(ContentRating::Mature),
        snapshot(&kb(text), &QueryContext::default()).unwrap()
    );
    let snap = rated(ContentRating::Teen);
    assert!(!json!(snap).to_string().contains("GORE"));
    let event = snap.event("e:fight").unwrap();
    assert_eq!((event.summary.as_str(), event.t_page), (REDACTED, Some(2)));
    assert_eq!(event.actors, ["c:ann"]);
    assert_eq!(
        snap.edge("^e").unwrap().props,
        [("trust".to_string(), json!(1))].into()
    );
    let Body::Delivery(d) = &snap.records["^d"].body else {
        unreachable!()
    };
    assert_eq!(d.summary.as_str(), REDACTED);
    let Body::Saying(s) = &snap.records["^s"].body else {
        unreachable!()
    };
    assert_eq!(s.words.as_str(), REDACTED);
    let Body::Saying(sb) = &snap.records["^s_blank"].body else {
        unreachable!()
    };
    assert_eq!(sb.words.as_str(), "");
    let ceiling = |key: ProjectionKey| ProjectionKey {
        max_content_rating: Some(ContentRating::General),
        ..key
    };
    for key in [
        ProjectionKey::author(),
        ProjectionKey::pov("c:ann"),
        ProjectionKey::reader(9),
    ] {
        let log = transcript(&kb(text), &ceiling(key));
        assert_eq!(log.iter().find(|line| line.contains("GORE")), None);
    }
}

#[test]
fn a_redacted_record_breaks_the_same_rules() {
    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        pack: Pack,
        maps: RawKbMaps,
    }
    #[derive(serde::Deserialize)]
    struct Fixtures {
        cases: Vec<Case>,
    }
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/v06_validator_parity_fixtures.json"
    );
    let fixtures: Fixtures = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let every_status = QueryContext {
        include_hypothetical: true,
        include_superseded: true,
        include_rejected: true,
        include_shelved: true,
        ..Default::default()
    };
    let rules = |records: &[Record], pack| {
        let mut maps = RawKbMaps::default();
        for r in records {
            maps.map_mut(r.map())
                .insert(r.id.clone(), json!(r).to_string());
        }
        validate_raw_maps(&maps, pack, None, None, None).diagnostics
    };
    let mut checked = 0;
    for case in fixtures.cases {
        // A case with a record that cannot be read has no snapshot.
        let Ok(snap) = snapshot(&case.maps, &every_status) else {
            continue;
        };
        let rated = snap.records.into_values().map(|r| Record {
            content_rating: ContentRating::Explicit,
            // Spans are cleared, and so is what is wrong with them.
            spans: vec![],
            ..r
        });
        let rated: Vec<_> = rated.collect();
        let redacted: Vec<_> = rated
            .iter()
            .map(|r| redact_for_rating(r, ContentRating::General))
            .collect();
        assert_eq!(
            rules(&redacted, case.pack),
            rules(&rated, case.pack),
            "{}",
            case.name
        );
        checked += 1;
    }
    assert!(checked > 20);
}

#[test]
fn line_dsl_loses_nothing() {
    let maps = kb(BASE);
    let every = snapshot(&maps, &QueryContext::default()).unwrap();
    let text = render_dsl(every.records.values(), Detail::Full);
    assert_eq!(
        snapshot(&kb(&text), &QueryContext::default()).unwrap(),
        every
    );
}

#[test]
fn slices_answer_their_question() {
    let maps = kb(r#"
:: c:ann [Char committed] {"name":"Ann"}
:: e:one [Event committed] {"summary":"x","t_page":1,"t_story":1}
:: e:two [Event committed] {"summary":"x","t_page":8,"t_story":2,"actors":["c:ann"]}
:: f:key [Fact committed] {"text":"x","visibility":"secret"}
:: t:owed [Thread committed] {"summary":"x","setup_event_id":"e:one","commitment":"promised","target_payoff_page":4}
:: t:loose [Thread committed] {"summary":"x"}
:: t:unplanted [Thread committed] {"summary":"x","needs_plant_before_page":6}
e:two -caused_by-> e:one ^cause [committed] {}
e:two -depends_on-> f:key ^needs [committed] {}
"#);
    let run = |slice, target, options: SliceOptions| {
        let result = slice_records(&maps, slice, target, &options).unwrap();
        let ids = ids(&result.snapshot).join(" ");
        (ids, json!(result.notes), result.truncated)
    };
    let page = |page| SliceOptions {
        as_of_page: Some(page),
        ..Default::default()
    };
    let overdue = json!({"t:owed": {"last_touched_page": 1, "stale_pages": 5, "overdue": true}});
    assert_eq!(
        run(Slice::OpenSetups, None, page(6)),
        ("t:owed".into(), overdue, false)
    );
    let unplanted = json!({"t:unplanted": {"plant_before_page": 6, "setup": "none"}});
    assert_eq!(
        run(Slice::NeedsPlant, None, Default::default()),
        ("t:unplanted".into(), unplanted, false)
    );
    let untold = json!({"e:two": {"never_told": {"f:key": ["c:ann"]}}});
    assert_eq!(
        run(Slice::Readiness, None, page(6)),
        ("e:two f:key".into(), untold, false)
    );
    let (found, _, truncated) = run(Slice::TraceBack, Some("e:two"), Default::default());
    assert_eq!(
        (found.as_str(), truncated),
        ("^cause ^needs e:one e:two f:key", false)
    );
    let one = SliceOptions {
        limit: Some(1),
        ..Default::default()
    };
    assert_eq!(
        run(Slice::TraceBack, Some("e:two"), one),
        ("e:two".into(), json!({}), true)
    );

    for (slice, target, options) in [
        (Slice::Relations, None, SliceOptions::default()),
        (
            Slice::OpenSetups,
            None,
            SliceOptions {
                max_hops: Some(1),
                ..Default::default()
            },
        ),
        (
            Slice::TraceBack,
            Some("e:two"),
            SliceOptions {
                max_hops: Some(5),
                ..Default::default()
            },
        ),
        (
            Slice::OpenSetups,
            None,
            SliceOptions {
                limit: Some(0),
                ..Default::default()
            },
        ),
        (Slice::NeedsPlant, None, page(3)),
    ] {
        let refused = run_slice(&maps, slice, target, &options);
        assert!(
            matches!(refused, Err(ProjectionError::Invalid(_))),
            "{slice:?}"
        );
    }
}

/// Two chapters: the first has two scenes and plants what the second needs.
const OUTLINE: &str = r#"
:: plot [Scheme committed] {"name":"Action","steps":[{"name":"chase"}]}
plays(part:a, plot, chase) ^pa [committed] {}
plays(part:b, plot, chase) ^pb [committed] {}
plays(part:three, plot, chase) ^pc [committed] {}
:: part:one [Part committed] {"summary":"One","from_page":1}
:: part:a [Part committed] {"summary":"A","parent_id":"part:one","from_page":1}
:: part:b [Part committed] {"summary":"B","parent_id":"part:one","from_page":3}
:: part:two [Part committed] {"summary":"Two","from_page":5}
:: part:later [Part committed] {"summary":"Unplaced"}
:: part:three [Part committed] {"summary":"Three","from_page":9}
:: e:plant [Event committed] {"summary":"x","t_page":1,"t_story":5}
:: e:back [Event committed] {"summary":"x","t_page":2,"t_story":2,"role":"texture"}
:: e:idle [Event committed] {"summary":"x","t_page":4,"t_story":6}
:: e:use [Event committed] {"summary":"x","t_page":5,"t_story":7}
:: e:planned [Event committed] {"summary":"x"}
:: f:key [Fact committed] {"text":"x"}
:: f:hid [Fact committed] {"text":"x"}
:: t:closed [Thread committed] {"summary":"x","setup_event_id":"e:plant","payoff_event_id":"e:use"}
:: t:within [Thread committed] {"summary":"x","setup_event_id":"e:plant","payoff_event_id":"e:back"}
e:use -depends_on-> f:key ^needs [committed] {}
e:planned -caused_by-> e:plant ^cause [committed] {}
t:closed -depends_on-> e:idle ^move [committed] {}
reader_knows(f:key, 2, reliable) ^r_key [committed] {}
reader_knows(f:key, 4, reliable) ^r_again [committed] {}
reader_knows(f:hid, 2, reliable) ^r_hid [committed] {"exposure":"withheld"}
"#;

#[test]
fn a_part_holds_what_its_pages_hold() {
    let maps = kb(OUTLINE);
    let run = |slice, target| {
        let options = SliceOptions::default();
        run_slice(&maps, slice, target, &options).unwrap()
    };
    let top = run(Slice::Shape, None).notes;
    assert_eq!(
        top.keys().collect::<Vec<_>>(),
        ["part:later", "part:one", "part:three", "part:two"],
    );
    assert_eq!(json!(top["part:later"]), json!({"unplaced": true}));
    assert_eq!(
        json!(top["part:three"]),
        json!({"nothing_recorded": true, "steps":[{"scheme":"plot","name":"chase","before":2}],
            "join":{"from":"part:two","links":[{"kind":"then"}],"shared":{}}})
    );
    let notes = json!(run(Slice::Shape, Some("part:one")).notes);
    assert_eq!(
        notes["part:one"],
        json!({
            "parts": 2, "turns": 2, "texture": 1, "news": 1, "opens": 2, "moves": 1, "closes": 1,
            "open_at_end": 1, "told_late": 1, "story_time": 4, "used_elsewhere": 3,
        })
    );
    assert_eq!(notes["part:b"]["steps"][0]["before"], 1);
    assert_eq!(notes["part:b"]["news"], 0, "only the first reveal is news");

    let without_a = run(Slice::Without, Some("part:a"));
    assert_eq!(
        json!(without_a.notes),
        json!({
            "e:planned": {"status": "falls", "lost": {"cause":["e:plant"]}},
            "t:closed": {"status": "left_hanging", "lost":{"setup":["e:plant"]}},
            "t:within": {"status": "falls", "lost":{"setup":["e:plant"],"closing":["e:back"]}},
        })
    );
    assert_eq!(
        json!(run(Slice::Without, Some("part:b")).notes),
        json!({
            "t:closed": {"status": "falls", "lost":{"depends_on":["e:idle"]}},
        })
    );
    let closed = json!(run(Slice::Without, Some("part:two")).notes);
    assert_eq!(closed["t:closed"]["lost"]["closing"], json!(["e:use"]));
    assert_eq!(closed["t:closed"]["status"], "left_hanging");

    for (slice, target, options) in [
        (Slice::Without, None, SliceOptions::default()),
        (Slice::Shape, Some("e:use"), SliceOptions::default()),
        (Slice::Problems, Some("e:use"), SliceOptions::default()),
        (
            Slice::Shape,
            None,
            SliceOptions {
                as_of_page: Some(3),
                ..Default::default()
            },
        ),
        (
            Slice::Shape,
            None,
            SliceOptions {
                mode: ProjectionMode::Reader,
                as_of_page: Some(3),
                ..Default::default()
            },
        ),
        (
            Slice::Without,
            Some("part:a"),
            SliceOptions {
                mode: ProjectionMode::Reader,
                as_of_page: Some(3),
                ..Default::default()
            },
        ),
        (
            Slice::Problems,
            None,
            SliceOptions {
                mode: ProjectionMode::Reader,
                as_of_page: Some(3),
                ..Default::default()
            },
        ),
    ] {
        let refused = run_slice(&maps, slice, target, &options);
        assert!(
            matches!(refused, Err(ProjectionError::Invalid(_))),
            "{slice:?}"
        );
    }
}

/// Only what the outline settles is counted: two Parts that claim one page get no count, never a shared one.
#[test]
fn parts_that_disagree_about_a_page_are_not_counted() {
    let text = r#"
:: part:a [Part committed] {"summary":"A","from_page":1}
:: part:b [Part committed] {"summary":"B","from_page":3}
:: part:b1 [Part committed] {"summary":"B1","parent_id":"part:b","from_page":3}
:: part:outside [Part committed] {"summary":"Of A, on a page of B","parent_id":"part:a","from_page":5}
:: part:x [Part committed] {"summary":"X","from_page":7}
:: part:y [Part committed] {"summary":"Y","from_page":7}
:: part:in_y [Part committed] {"summary":"In Y","parent_id":"part:y","from_page":8}
:: part:z [Part committed] {"summary":"Z","from_page":9}
:: e:1 [Event committed] {"summary":"x","t_page":1,"t_story":-9223372036854775808}
:: e:2 [Event committed] {"summary":"x","t_page":2,"t_story":9223372036854775807}
:: e:3 [Event committed] {"summary":"x","t_page":3}
:: e:5 [Event committed] {"summary":"x","t_page":5}
:: e:7 [Event committed] {"summary":"x","t_page":7}
:: e:8 [Event committed] {"summary":"x","t_page":8}
:: e:9 [Event committed] {"summary":"x","t_page":9}
"#;
    let maps = kb(text);
    let turns = |target| {
        let notes = run_slice(&maps, Slice::Shape, target, &SliceOptions::default())
            .unwrap()
            .notes;
        let turns = |n: &Map<String, Value>| n.get("turns").and_then(Value::as_u64);
        let turns = notes.iter().map(|(id, n)| (id.clone(), turns(n)));
        turns.collect::<BTreeMap<_, _>>()
    };
    let top = [
        ("a", Some(2)),
        ("b", Some(2)),
        ("x", None),
        ("y", None),
        ("z", Some(1)),
    ];
    assert_eq!(
        turns(None),
        top.map(|(id, n)| (format!("part:{id}"), n)).into()
    );
    assert_eq!(turns(Some("part:a"))["part:outside"], None);
    assert_eq!(turns(Some("part:b"))["part:b1"], Some(2));
    assert_eq!(turns(Some("part:y"))["part:in_y"], None);
    let without_x = run_slice(
        &maps,
        Slice::Without,
        Some("part:x"),
        &SliceOptions::default(),
    )
    .unwrap();
    assert_eq!(
        json!(without_x.notes),
        json!({"part:x": {"unplaced": true}})
    );
    assert_eq!(without_x.totals["falls"], 0);

    let report = validate_raw_maps(&maps, Pack::Fiction, None, None, None);
    let clashes: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| d.code == "part-pages-clash")
        .map(|d| d.subject_id.as_str())
        .collect();
    assert_eq!(clashes, ["part:outside", "part:y"]);
}

/// Everything that can rest on a Part without naming one of its Events.
#[test]
fn lifting_a_part_out_follows_every_link() {
    let maps = kb(r#"
:: part:a [Part committed] {"summary":"A","from_page":1}
:: part:b [Part committed] {"summary":"B","from_page":5}
:: part:sequel [Part committed] {"summary":"Sequel"}
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: f:told [Fact committed] {"text":"x"}
:: f:known [Fact committed] {"text":"x"}
:: f:answer [Fact committed] {"text":"x"}
:: e:1 [Event committed] {"summary":"x","t_page":1}
:: e:2 [Event committed] {"summary":"x","t_page":2}
:: e:by_part [Event committed] {"summary":"x","t_page":5}
:: e:by_thread [Event committed] {"summary":"x","t_page":6}
:: e:by_told [Event committed] {"summary":"x","t_page":7}
:: e:by_known [Event committed] {"summary":"x","t_page":8}
:: e:second_hand [Event committed] {"summary":"x","t_page":9}
:: e:unplaced [Event committed] {"summary":"x"}
:: t:within [Thread committed] {"summary":"x","setup_event_id":"e:1","payoff_event_id":"e:2"}
:: t:answered [Thread committed] {"summary":"x","status":"resolved","setup_event_id":"e:1","closed_by":["f:answer"]}
:: t:dropped [Thread committed] {"summary":"x","commitment":"dropped","setup_event_id":"e:1"}
:: t:undated [Thread committed] {"summary":"x","setup_event_id":"e:1","payoff_event_id":"e:unplaced"}
e:by_part -depends_on-> part:a ^x1 [committed] {}
part:sequel -depends_on-> part:a ^x2 [committed] {}
e:by_thread -depends_on-> t:within ^x3 [committed] {}
e:by_told -depends_on-> f:told ^x4 [committed] {}
e:by_known -depends_on-> f:known ^x5 [committed] {}
e:second_hand -depends_on-> e:by_told ^x6 [committed] {}
says(c:bo, f:told, asserts) ^x7 [committed] {"event_id":"e:1","to":["c:ann"],"words":"x"}
delivery(c:bo, sensory_clue) ^x8 [committed] {"fact_id":"f:known","summary":"x"}
says(c:ann, f:known, asserts) ^x9 [committed] {"event_id":"e:1","to":["c:bo"],"words":"x"}
reader_knows(f:answer, 2, reliable) ^x10 [committed] {}
reader_knows(part:a, 1, reliable) ^x11 [committed] {}
"#);
    let options = SliceOptions::default();
    let without = run_slice(&maps, Slice::Without, Some("part:a"), &options).unwrap();
    let notes = json!(without.notes);
    for id in ["e:by_part", "e:by_thread", "part:sequel", "t:within"] {
        assert_eq!(notes[id]["status"], "falls", "{id}");
    }
    for id in ["t:dropped", "t:undated", "t:answered"] {
        assert_eq!(notes[id]["status"], "left_hanging", "{id}");
        assert_eq!(notes[id]["lost"]["setup"], json!(["e:1"]));
    }
    assert_eq!(notes["f:answer"]["lost"]["reveal"], json!(["^x10"]));
    // Losing a line of dialogue doesn't erase the fact it conveys.
    for id in ["e:by_told", "e:by_known", "e:second_hand"] {
        assert!(notes.get(id).is_none(), "{id}");
    }
    let shape = run_slice(&maps, Slice::Shape, None, &options).unwrap();
    let a = json!(shape.notes["part:a"]);
    for (name, n) in [
        ("closes", 2),
        ("open_at_end", 0),
        ("closing_unplaced", 1),
        ("news", 1),
    ] {
        assert_eq!(a[name], n, "{name}");
    }
}

/// The outline may not say the reader learns something on a page where their own view does not show it.
#[test]
fn an_outline_places_a_reveal_where_the_reader_sees_it() {
    let maps = kb(r#"
:: part:a [Part committed] {"summary":"A","from_page":1}
:: part:b [Part committed] {"summary":"B","from_page":3}
:: part:c [Part committed] {"summary":"C","from_page":5}
:: c:ann [Char committed] {"name":"Ann"}
:: e:1 [Event committed] {"summary":"x","t_page":1}
:: e:3 [Event committed] {"summary":"x","t_page":3}
:: f:late [Fact committed] {"text":"x"}
:: f:later [Fact committed] {"text":"x","valid_from_page":3}
:: t:q [Thread committed] {"summary":"x","status":"resolved","setup_event_id":"e:1","closed_by":["f:late"]}
:: t:both [Thread committed] {"summary":"x","setup_event_id":"e:1","payoff_event_id":"e:3"}
e:3 -depends_on-> t:both ^both [committed] {}
e:3 -depends_on-> f:late ^needs [committed] {}
e:3 -depends_on-> part:c ^plans [committed] {"props":{"anachrony":true}}
part:a -contains-> c:ann ^has [committed] {}
reader_knows(^has, 1, reliable) ^r_has [committed] {}
reader_knows(f:late, 1, reliable) ^r_late [committed] {"valid_from_page":3}
reader_knows(f:later, 1, reliable) ^r_later [committed] {}
"#);
    let options = SliceOptions::default();
    let notes = json!(
        run_slice(&maps, Slice::Shape, None, &options)
            .unwrap()
            .notes
    );
    let count = |part: &str, name: &str| notes[part][name].as_u64();
    assert_eq!(
        (count("part:a", "news"), count("part:b", "news")),
        (Some(0), Some(2))
    );
    assert_eq!(
        (count("part:a", "closes"), count("part:b", "closes")),
        (Some(0), Some(2))
    );
    assert_eq!(
        notes["part:c"],
        json!({"nothing_recorded": true, "used_elsewhere": 1,
            "join":{"from":"part:b","links":[{"kind":"then"}],"shared":{}}})
    );
    let without = run_slice(&maps, Slice::Without, Some("part:a"), &options).unwrap();
    for id in ["t:both", "t:q"] {
        assert_eq!(without.notes[id]["lost"]["setup"], json!(["e:1"]));
    }
    assert!(
        !without.notes.contains_key("e:3"),
        "an open question still exists"
    );
    assert!(!without.notes.contains_key("f:late"));
    assert!(!without.notes.contains_key("f:later"));
}

#[test]
fn a_project_page_links_and_quotes_every_source() {
    let chapter =
        "The bell had not rung.\n\nBo waited by the door, listening.\n\n“You're late,” she said.\n";
    let maps = kb(r#"
:: c:bo [Char committed] {"name":"Bo","spans":[{"doc_id":"story/ch03.md","quote":"waited by the door"}]}
:: p:hall [Place committed] {"name":"Hall"}
:: e:meet [Event committed] {"summary":"They meet","t_story":2,"location_id":"p:hall","actors":["c:bo"],"spans":[{"doc_id":"story/ch03.md","quote":"The bell"}]}
:: e:before [Event tentative] {"summary":"Years before","t_story":1,"spans":[{"doc_id":"story/ch 04.md","quote":"Not in hand"}]}
:: f:late [Fact committed] {"text":"She is late","visibility":"secret","spans":[{"doc_id":"story/ch03.md","quote":"since rewritten"}]}
:: t:who [Thread committed] {"summary":"Who is she?","setup_event_id":"e:meet"}
:: k:iron [Constraint committed] {"name":"Iron","statement":"Iron burns"}
c:bo -located_at-> p:hall ^at [committed] {"spans":[{"doc_id":"story/ch03.md","quote":"“You're late,”"}]}
believes(c:bo, f:late, suspects) ^b [committed] {"acquisition":"inferred"}
:: f:cut [Fact rejected] {"text":"Set aside"}
"#);
    let texts = [("story/ch03.md".to_string(), chapter.into())].into();
    let page = render_project_markdown(&maps, &texts, "").unwrap();
    let headings: Vec<_> = page.lines().filter(|l| l.starts_with("## ")).collect();
    assert_eq!(
        headings,
        [
            "## Characters",
            "## Places & Objects",
            "## Groups & Rules",
            "## Timeline",
            "## Facts & Secrets",
            "## Who Knows What",
            "## Open Threads"
        ]
    );
    for passage in [
        // The line it is on, and the nearest one on each side.
        "\n> The bell had not rung.\n>\n> Bo **waited by the door**, listening.\n>\n> “You're late,” she said.\n>\n> — [story/ch03.md](story/ch03.md)\n",
        // By offsets.
        "\n> **The bell** had not rung.\n>\n> Bo waited",
        // On an edge, inside its bullet.
        "- located at Hall\n\n  > Bo waited by the door, listening.\n  >\n  > **“You're late,”** she said.\n",
        // The document is not in hand, or no longer says it.
        "\n> Not in hand\n>\n> — [story/ch 04.md](<story/ch 04.md>)\n",
        "\n> since rewritten\n>\n> *(not in the document as it stands)*\n",
        "- **Location:** Hall\n",
        "- suspects: She is late (acquisition: inferred)\n",
        "`f:late` · secret\n",
    ] {
        assert!(page.contains(passage), "{passage}\n---\n{page}");
    }
    assert!(page.find("Years before") < page.find("They meet"));
    assert!(!page.contains("Set aside"));
}

#[test]
fn a_check_reads_as_markdown() {
    let row = |severity: &str, rule: &str, advice: Option<&str>| CheckRow {
        file: Some("a.ikb".into()),
        line: Some(3),
        severity: severity.into(),
        rule_id: rule.into(),
        code: "some-code".into(),
        subject_id: Some("f:a".into()),
        field: None,
        witness_ids: vec![],
        message: "It broke".into(),
        advice: advice.map(str::to_string),
    };
    let report = CheckReport {
        diagnostics: vec![
            row("error", "R1", Some("Mend it")),
            row("warning", "R7_STALE_DEPENDENCY", None),
        ],
        ..Default::default()
    };
    assert_eq!(
        render_check_markdown(&report),
        "# Continuity check: 1 error, 1 warning\n\nno base revision: ripple and trust-delta checks skipped\n\n\
         ## Errors\n\n- `a.ikb:3` **some-code** It broke. *To do:* Mend it\n\n\
         ## Ripple: reread these\n\n- `a.ikb:3` **some-code** It broke"
    );
}

#[test]
fn sayings_respect_pov_and_reader_boundaries() {
    let text = r#"
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: c:cat [Char committed] {"name":"Cat"}
:: v:nar [Voice committed] {"name":"Narrator","person":"third","tense":"past"}
:: v:bo [Voice committed] {"name":"Bo's voice","char_id":"c:bo","traits":["terse"]}
:: i:wolf [Image committed] {"name":"Wolf"}
:: o:ring [Object committed] {"name":"Silver ring"}
:: f:secret [Fact committed] {"text":"Bo stole the ring","visibility":"secret"}
:: e:talk [Event committed] {"summary":"They talk","t_page":2,"t_story":2,"actors":["c:ann","c:bo"]}
c:bo -holds-> o:ring ^bo_ring [committed] {"valid_from_page":2}
o:ring -evokes-> i:wolf ^ev_wolf [committed] {"valid_from_page":2}
says(c:bo, o:ring, likens) ^bo_public [committed] {"event_id":"e:talk","as":"i:wolf","form":"simile","ground":"predatory","angle":"sense","colored_by":"v:nar","recognized_at":8,"words":"Like a wolf's tooth."}
says(c:bo, f:secret, denies) ^bo_lie_secret [committed] {"event_id":"e:talk","words":"I never touched any ring."}
says(v:bo, o:ring, asserts) ^bo_narration [committed] {"event_id":"e:talk","words":"Bo kept his hand over the pocket."}
says(c:bo, f:secret, asserts) ^bo_secret_whisper [committed] {"event_id":"e:talk","to":["c:cat"],"private":true,"words":"I stole it."}
says(v:nar, o:ring, asserts) ^nar_tells [committed] {"t_page":3,"angle":"unknowing","colored_by":"c:ann","words":"A silver hoop lay in the dust."}
says(v:nar, o:ring, hides) ^nar_hides [committed] {"t_page":3}
says(v:nar, f:secret, asserts) ^nar_secret [committed] {"t_page":3,"words":"He took it."}
reader_knows(o:ring, 2, reliable) ^r_ring [committed] {}
"#;
    // Ann's POV at page 5:
    // - sees ^bo_public (c:bo speech, target o:ring visible, author-only fields + hidden Image `as`/`form` stripped)
    // - sees ^bo_lie_secret (c:bo speech heard by Ann: speaker + words shown, target & how omitted!)
    // - NEVER sees ^bo_narration (v:bo is a Voice = narration, even with no person/tense!)
    // - NEVER sees narrator sayings, private whisper to Cat, Voice, Image, evokes, or f:secret.
    let ann = view(text, &at_page(5, ProjectionKey::pov("c:ann")));
    assert!(ann.records.contains_key("^bo_public"));
    assert!(ann.records.contains_key("^bo_lie_secret"));
    for absent in [
        "v:nar",
        "v:bo",
        "i:wolf",
        "^ev_wolf",
        "^bo_narration",
        "^bo_secret_whisper",
        "^nar_tells",
        "^nar_hides",
        "^nar_secret",
        "f:secret",
    ] {
        assert!(!ann.records.contains_key(absent), "POV leaked {absent}");
    }
    let Body::Saying(s) = &ann.records["^bo_public"].body else {
        unreachable!()
    };
    assert_eq!(s.speaker, "c:bo");
    assert_eq!(s.target.as_deref(), Some("o:ring"));
    assert_eq!(s.how, Some(SayingHow::Likens));
    assert_eq!(s.words, "Like a wolf's tooth.");
    assert_eq!(s.ground, "");
    assert_eq!(s.angle, None);
    assert_eq!(s.colored_by, None);
    assert_eq!(s.recognized_at, None);
    assert_eq!(s.liken_as, None);
    assert_eq!(s.form, None);

    // ^bo_lie_secret has a hidden target (f:secret): speaker and words remain, target and how are omitted.
    let Body::Saying(heard_lie) = &ann.records["^bo_lie_secret"].body else {
        unreachable!()
    };
    assert_eq!(heard_lie.speaker, "c:bo");
    assert_eq!(heard_lie.words, "I never touched any ring.");
    assert_eq!(heard_lie.target, None);
    assert_eq!(heard_lie.how, None);

    // Reader at page 2: sees ^bo_public and ^bo_lie_secret (words only, no target/how), not ^nar_tells (page 3).
    let r2 = view(text, &ProjectionKey::reader(2));
    assert!(r2.records.contains_key("^bo_public"));
    assert!(r2.records.contains_key("^bo_lie_secret"));
    assert!(!r2.records.contains_key("^nar_tells"));

    // Reader at page 3: sees ^nar_tells (visible target o:ring) and ^nar_secret (words only, no target/how!),
    // with Voice speaker anonymized to "narrator" and author fields stripped;
    // does NOT see ^nar_hides, Voice/Image/evokes, or f:secret (a Saying alone never adds f:secret!).
    let r3 = view(text, &ProjectionKey::reader(3));
    assert!(r3.records.contains_key("^nar_tells"));
    assert!(r3.records.contains_key("^nar_secret"));
    for absent in [
        "v:nar",
        "v:bo",
        "i:wolf",
        "^ev_wolf",
        "^nar_hides",
        "f:secret",
    ] {
        assert!(!r3.records.contains_key(absent), "Reader leaked {absent}");
    }
    let Body::Saying(ns) = &r3.records["^nar_tells"].body else {
        unreachable!()
    };
    assert_eq!(ns.speaker, "narrator");
    assert_eq!(ns.target.as_deref(), Some("o:ring"));
    assert_eq!(ns.how, Some(SayingHow::Asserts));
    assert_eq!(ns.words, "A silver hoop lay in the dust.");
    assert_eq!(ns.angle, None);
    assert_eq!(ns.colored_by, None);

    let Body::Saying(ns_sec) = &r3.records["^nar_secret"].body else {
        unreachable!()
    };
    assert_eq!(ns_sec.speaker, "narrator");
    assert_eq!(ns_sec.words, "He took it.");
    assert_eq!(ns_sec.target, None);
    assert_eq!(ns_sec.how, None);
}

#[test]
fn author_slices_voice_image_told_and_restricted_refusal() {
    let text = r#"
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo","aliases":["Robert"]}
:: v:nar [Voice committed] {"name":"Ann's chronicle","char_id":"c:ann","person":"first","tense":"past"}
:: i:fire [Image committed] {"name":"Fire"}
:: i:ember [Image committed] {"name":"Ember","parent_id":"i:fire"}
:: i:frost [Image committed] {"name":"Frost"}
:: o:lamp [Object committed] {"name":"Brass lamp"}
:: o:hearth [Object committed] {"name":"Kitchen hearth"}
:: f:real [Fact committed] {"text":"Bo broke the lock"}
:: f:alibi [Fact committed] {"text":"Bo stayed in bed","role":"alibi"}
f:real -refutes-> f:alibi ^ref [committed] {}
believes(c:ann, f:real, knows_true) ^b_real [committed] {"acquisition":"initial","valid_from_story":1}
believes(c:ann, f:alibi, believes_false) ^b_alibi [committed] {"acquisition":"inferred","valid_from_story":1}
believes(c:bo, f:alibi, knows_true) ^bo_wrong [committed] {"acquisition":"assumed","valid_from_story":1}
believes(c:bo, f:alibi, believes_false) ^bo_learns_later [committed] {"acquisition":"inferred","valid_from_story":10}
:: e:blaze [Event committed] {"summary":"The barn burns","t_page":8,"actors":["c:ann"]}
e:blaze -evokes-> i:fire ^ev_blaze [committed] {"props":{"real":true}}
c:ann -evokes-> i:frost ^ev_frost_mood [committed] {}
says(v:nar, f:alibi, asserts) ^lie1 [committed] {"t_page":1,"t_story":2,"words":"Bo never left his bed."}
says(v:nar, f:real, hides) ^hide1 [committed] {"t_page":2,"t_story":2,"words":"Skipped the lock."}
says(c:ann, f:real, asserts) ^ann_speech [committed] {"t_page":3,"t_story":3,"words":"Bo broke the lock."}
says(v:nar, c:bo, names) ^name1 [committed] {"t_page":1,"words":"Mr. Vance"}
says(v:nar, c:bo, names) ^name2 [committed] {"t_page":5,"words":"Bo"}
says(v:nar, o:lamp, likens) ^lik1 [committed] {"t_page":2,"as":"i:ember","form":"simile","ground":"warmth","words":"Like a banked ember."}
says(v:nar, o:hearth, likens) ^lik2 [committed] {"t_page":6,"as":"i:fire","form":"metaphor","ground":"ruin","words":"A mouth of fire."}
says(v:nar, o:lamp, asserts) ^unlab [committed] {"t_page":1,"angle":"unknowing","recognized_at":4,"words":"A dented tin cylinder with a wick."}
says(c:bo, f:alibi, asserts) ^mistake1 [committed] {"t_page":3,"t_story":3,"words":"I stayed in bed."}
says(c:bo, f:real, asserts) ^nobelief [committed] {"t_page":4,"t_story":4,"words":"Someone broke it."}
"#;
    let maps = kb(text);
    let opt = SliceOptions::default();

    // Voice slice on v:nar: narration only (1 lie, 1 hidden_though_known, 2 names in page order, 2 likens).
    let v = run_slice(&maps, Slice::Voice, Some("v:nar"), &opt).unwrap();
    assert_eq!(v.totals["narration"], 7);
    assert_eq!(v.totals["speech"], 0);
    assert_eq!(v.totals["lies"], 1);
    assert_eq!(v.totals["hidden_though_known"], 1);
    assert_eq!(v.totals["names"], 2);
    assert_eq!(v.totals["likens"], 2);
    assert_eq!(v.notes["^lie1"]["kind"], "narration");
    assert_eq!(v.notes["^lie1"]["verdict"], "lie");
    assert_eq!(v.notes["^hide1"]["verdict"], "hidden_though_known");
    assert_eq!(
        v.notes["v:nar"]["name_order"]["c:bo"],
        json!(["^name1", "^name2"])
    );

    // Voice slice on c:ann: covers BOTH her speech (^ann_speech) AND her Voice v:nar's narration, each marked.
    let va = run_slice(&maps, Slice::Voice, Some("c:ann"), &opt).unwrap();
    assert_eq!(va.totals["speech"], 1);
    assert_eq!(va.totals["narration"], 7);
    assert_eq!(va.notes["c:ann"]["voices"], json!(["v:nar"]));
    assert_eq!(va.notes["^ann_speech"]["kind"], "speech");
    assert_eq!(va.notes["^lie1"]["kind"], "narration");

    // Voice slice on c:bo: uses belief in force at t_story=3 (mistake) and notes belief_changes_later (^bo_learns_later);
    // ^nobelief is unknown with belief="not_recorded" (never "honest").
    let vb = run_slice(&maps, Slice::Voice, Some("c:bo"), &opt).unwrap();
    assert_eq!(vb.totals["mistakes"], 1);
    assert_eq!(vb.totals["unknown_belief"], 1);
    assert_eq!(vb.notes["^mistake1"]["verdict"], "mistake");
    assert_eq!(
        vb.notes["^mistake1"]["belief_changes_later"],
        "^bo_learns_later"
    );
    assert_eq!(vb.notes["^nobelief"]["verdict"], "unknown");
    assert_eq!(vb.notes["^nobelief"]["belief"], "not_recorded");

    // Image slice on i:fire: includes nested i:ember, 3 appearances in page order, is_real_thing via props.real=true,
    // and unlinked_pairs [o:hearth, o:lamp].
    let img = run_slice(&maps, Slice::Image, Some("i:fire"), &opt).unwrap();
    assert_eq!(img.totals["appearances"], 3);
    assert_eq!(img.notes["i:fire"]["is_real_thing"], true);
    assert_eq!(
        img.notes["i:fire"]["order"],
        json!(["^lik1", "^lik2", "^ev_blaze"])
    );
    assert_eq!(img.notes["^ev_blaze"]["real"], true);
    assert_eq!(img.totals["unlinked_pairs"], 1);
    let pairs = img.notes["i:fire"]["unlinked_pairs"].as_array().unwrap();
    assert_eq!(pairs[0]["targets"], json!(["o:hearth", "o:lamp"]));

    // Mood evokes (no props.real: true) does NOT make an image a real thing.
    let frost = run_slice(&maps, Slice::Image, Some("i:frost"), &opt).unwrap();
    assert_eq!(frost.totals["appearances"], 1);
    assert_eq!(frost.notes["i:frost"]["is_real_thing"], false);
    assert_eq!(frost.totals["real_things"], 0);

    // Told slice on c:bo: first_seen page 1, first_named page 5 ("Bo"), pages_until_named = 4, 1 unlabelled ("Mr. Vance").
    let told_bo = run_slice(&maps, Slice::Told, Some("c:bo"), &opt).unwrap();
    assert_eq!(told_bo.notes["c:bo"]["first_seen"]["page"], 1);
    assert_eq!(told_bo.notes["c:bo"]["first_named"]["page"], 5);
    assert_eq!(told_bo.notes["c:bo"]["pages_until_named"], 4);
    assert_eq!(told_bo.totals["unlabelled"], 1);

    // Told slice on o:lamp: unlabelled at page 1, pages_until_recognized = 3.
    let told_lamp = run_slice(&maps, Slice::Told, Some("o:lamp"), &opt).unwrap();
    assert_eq!(told_lamp.notes["^unlab"]["unlabelled"], true);
    assert_eq!(told_lamp.notes["^unlab"]["pages_until_recognized"], 3);

    // All three new slices are author-only and refused in POV and Reader modes.
    for slice in [Slice::Voice, Slice::Image, Slice::Told] {
        for mode in [
            SliceOptions {
                mode: ProjectionMode::Pov,
                pov_char_id: Some("c:ann".into()),
                ..Default::default()
            },
            SliceOptions {
                mode: ProjectionMode::Reader,
                as_of_page: Some(10),
                ..Default::default()
            },
        ] {
            let err = run_slice(&maps, slice, Some("c:bo"), &mode).unwrap_err();
            assert!(matches!(err, ProjectionError::Invalid(_)), "{slice:?}");
        }
    }
}

#[test]
fn a_bad_citation_cannot_make_speech_or_its_secret_reachable() {
    let base = r#"
:: c:a [Char committed] {"name":"Ann"}
:: c:b [Char committed] {"name":"Bo"}
:: v:b [Voice committed] {"name":"Bo's account","char_id":"c:b"}
:: g:g [Group committed] {"name":"Guard"}
:: f:s [Fact committed] {"text":"Secret","visibility":"secret"}
:: e:sleep [Event committed] {"summary":"Sleep","actors":["c:b"],"t_page":1}
:: e:d [Event committed] {"summary":"Dream","frame_id":"e:sleep","t_page":1}
says(c:b, g:g, names) ^blank [committed] {"to":["c:a"],"t_page":1}
"#;
    for citation in [
        r#"{"acquisition":"told_by"}"#,
        r#"{"acquisition":"lied_to","delivery_id":"^missing"}"#,
    ] {
        let story = format!("{base}believes(c:a, f:s, knows_true) ^b [committed] {citation}");
        assert_eq!(ids(&view(&story, &ProjectionKey::pov("c:a"))), ["c:a"]);
    }
    for line in [
        r#"says(c:b, f:s, asserts) ^s [committed] {"to":["c:a"],"words":"Dream","event_id":"e:d"}"#,
        r#"says(v:b, f:s, asserts) ^s [committed] {"to":["c:a"],"words":"Narration","t_page":1}"#,
        r#"says(c:b, f:s, hides) ^s [committed] {"to":["c:a"],"t_page":1}"#,
        r#"says(c:b, f:s, asserts) ^s [committed] {"to":["c:a"],"words":" ","t_page":1}"#,
    ] {
        let story = format!(
            "{base}{line}\n{}",
            r#"believes(c:a, f:s, knows_true) ^b [committed] {"acquisition":"told_by","delivery_id":"^s"}"#
        );
        for key in [
            ProjectionKey::pov("c:a"),
            at_page(1, ProjectionKey::pov("c:a")),
        ] {
            assert_eq!(ids(&view(&story, &key)), ["c:a"], "{line}");
        }
    }
}

#[test]
fn an_evasion_is_heard_as_its_words_alone() {
    let line = |target: &str, how: &str, words: &str| {
        format!(
            r#"
:: c:ann [Char committed] {{"name":"Ann"}}
:: c:bo [Char committed] {{"name":"Bo"}}
:: o:ring [Object committed] {{"name":"Ring"}}
:: f:secret [Fact committed] {{"text":"Bo stole it","visibility":"secret"}}
:: e:talk [Event committed] {{"summary":"They talk","t_page":2,"t_story":2,"actors":["c:ann","c:bo"]}}
c:ann -holds-> o:ring ^held [committed] {{"valid_from_page":1}}
reader_knows(o:ring, 1, reliable) ^r [committed] {{}}
says(c:bo, {target}, {how}) ^say [committed] {{"event_id":"e:talk"{words}}}
"#
        )
    };
    let words = r#","words":"Ask me tomorrow.""#;
    for key in [
        ProjectionKey::pov("c:ann"),
        at_page(2, ProjectionKey::pov("c:ann")),
        ProjectionKey::reader(2),
    ] {
        let of = |text: &str| serde_json::to_string(&view(text, &key)).unwrap();
        let evasion = of(&line("o:ring", "hides", words));
        assert!(evasion.contains("Ask me tomorrow.") && evasion.contains("o:ring"));
        assert!(!evasion.contains("hides"));
        // Nothing tells an evasion from a line about something they cannot see.
        assert_eq!(evasion, of(&line("f:secret", "hides", words)));
        assert_eq!(evasion, of(&line("f:secret", "asserts", words)));
        // A silence leaves no trace.
        assert!(!of(&line("o:ring", "hides", "")).contains("^say"));
    }
}

#[test]
fn judge_the_line_at_its_own_time_and_only_on_settled_evidence() {
    let maps = kb(r#"
:: c:a [Char committed] {"name":"Ann"}
:: f:a [Fact committed] {"text":"A"}
:: f:b [Fact committed] {"text":"B","role":"claim"}
:: f:c [Fact committed] {"text":"C"}
:: e:d [Event committed] {"summary":"Dream","frame_id":"inner"}
believes(c:a, f:a, knows_true) ^old [committed] {"acquisition":"initial","valid_from_story":1,"valid_until_story":3}
believes(c:a, f:a, knows_true) ^repeat [committed] {"acquisition":"initial","valid_from_story":2,"valid_until_story":3}
:: inner [Event committed] {"summary":"Another world","teller":"c:a"}
believes(c:a, f:a, believes_false) ^other [committed] {"acquisition":"inferred","valid_from_story":2,"frame_id":"inner"}
believes(c:a, f:a, believes_false) ^draft [tentative] {"acquisition":"inferred","valid_from_story":2}
believes(c:a, f:a, believes_false) ^later [committed] {"acquisition":"inferred","valid_from_story":4}
believes(c:a, f:a, believes_false) ^same [committed] {"acquisition":"inferred","valid_from_story":5}
believes(c:a, f:a, knows_true) ^tie [committed] {"acquisition":"inferred","valid_from_story":5}
says(c:a, f:a, denies) ^early [committed] {"t_story":1}
says(c:a, f:a, asserts) ^now [committed] {"t_story":2}
says(c:a, f:a, denies) ^gap [committed] {"t_story":3}
says(c:a, f:a, asserts) ^ambiguous [committed] {"t_story":5}
says(c:a, f:a, asserts) ^undated [committed] {}
believes(c:a, f:b, knows_true) ^claim [committed] {"acquisition":"assumed"}
e:d -refutes-> f:b ^dream [committed] {}
f:a -refutes-> f:b ^one [committed] {"valid_from_story":2}
f:c -refutes-> f:b ^two [committed] {"valid_from_story":2}
says(c:a, f:b, asserts) ^before [committed] {"t_story":1}
says(c:a, f:b, asserts) ^after [committed] {"t_story":3}
"#);
    let options = SliceOptions {
        as_of_story: Some(5),
        ..Default::default()
    };
    let report = run_slice(&maps, Slice::Voice, Some("c:a"), &options).unwrap();
    assert_eq!(report.totals["lies"], 1);
    assert_eq!(report.notes["^early"]["verdict"], "lie");
    assert_eq!(report.notes["^early"]["belief_changes_later"], "^later");
    assert_eq!(report.notes["^now"]["verdict"], "matches_belief");
    for id in ["^gap", "^ambiguous", "^undated"] {
        assert_eq!(report.notes[id]["verdict"], "unknown");
    }
    assert_eq!(report.notes["^before"]["verdict"], "matches_belief");
    assert_eq!(report.notes["^after"]["verdict"], "mistake");
    assert_eq!(
        report.notes["^after"]["rests_on"],
        json!(["^claim", "f:b", "^one", "f:a", "^two", "f:c"])
    );
}

#[test]
fn a_disclosure_places_an_image_and_pays_off_the_hint() {
    let maps = kb(r#"
:: image [Image committed] {"name":"Crow"}
:: clue [Fact committed] {"text":"A black feather"}
:: secret [Fact committed] {"text":"She keeps a crow","visibility":"secret"}
:: end [Event committed] {"summary":"The bird flies free","t_page":8}
clue -evokes-> image ^early [committed] {}
end -evokes-> image ^late [committed] {}
clue -foreshadows-> secret ^hint [committed] {}
clue -foreshadows-> end ^flight [committed] {}
reader_knows(clue, 3, reliable) ^first [committed] {}
reader_knows(secret, 4, misreport) ^guess [committed] {}
reader_knows(secret, 6, reliable) ^reveal [committed] {}
"#);
    let image = run_slice(&maps, Slice::Image, Some("image"), &Default::default()).unwrap();
    assert_eq!(image.notes["image"]["order"], json!(["^early", "^late"]));
    assert_eq!(image.notes["^early"]["page"], 3);
    let open = |p| {
        run_slice(
            &maps,
            Slice::OpenSetups,
            None,
            &SliceOptions {
                as_of_page: Some(p),
                ..Default::default()
            },
        )
        .unwrap()
        .order
    };
    assert!(open(5).contains(&"^hint".into()));
    assert_eq!(open(6), ["^flight", "clue"]);
    assert!(open(8).is_empty());
}

#[test]
fn appearances_follow_the_source_page_and_names_match_entire_words() {
    let maps = kb(r#"
:: c:a [Char committed] {"name":"Ann"}
:: c:b [Char committed] {"name":"Bo"}
:: i:a [Image committed] {"name":"Flood"}
:: e:f [Event committed] {"summary":"Flood","t_page":8}
e:f -evokes-> i:a ^f [committed] {}
says(c:b, c:a, names) ^a [committed] {"words":"the annual winner","t_page":1}
says(c:b, c:b, likens) ^b [committed] {"words":"like Ann","as":"c:a","t_page":3}
says(c:b, i:a, names) ^c [committed] {"words":"the Flood","t_page":4}
"#);
    let options = SliceOptions {
        as_of_page: Some(5),
        ..Default::default()
    };
    let image = run_slice(&maps, Slice::Image, Some("i:a"), &options).unwrap();
    assert_eq!(image.notes["i:a"]["order"], json!(["^c"]));
    let told = run_slice(&maps, Slice::Told, Some("c:a"), &options).unwrap();
    assert_eq!(told.notes["c:a"]["pages_until_named"], 2);
    assert_eq!(told.totals["likens"], 1);
}

#[test]
fn keep_flag_is_stripped_from_every_restricted_view() {
    let bare = kb(r#"
:: c:ann [Char committed] {"name":"Ann"}
:: f:sky [Fact committed] {"text":"The sky is gray","visibility":"common"}
reader_knows(f:sky, 1, reliable) ^r [committed] {}
"#);
    let kept = kb(r#"
:: c:ann [Char committed] {"name":"Ann","keep":true}
:: f:sky [Fact committed] {"text":"The sky is gray","visibility":"common","keep":true}
reader_knows(f:sky, 1, reliable) ^r [committed] {"keep":true}
"#);
    for key in [ProjectionKey::pov("c:ann"), ProjectionKey::reader(2)] {
        let a = project_snapshot(&bare, &key).unwrap();
        let b = project_snapshot(&kept, &key).unwrap();
        assert_eq!(a, b, "keep leaked into {key:?}");
        assert!(!serde_json::to_string(&b).unwrap().contains("\"keep\""));
    }
}

#[test]
fn a_joint_reason_waits_for_its_last_clue_and_keeps_objections_separate() {
    let maps = kb(concat!(
        r#":: key [Fact committed] {"text":"The key"}"#,
        "\n",
        r#":: café [Fact committed] {"text":"An empty hour","valid_from_page":7}"#,
        "\n",
        r#":: left [Fact committed] {"text":"He got out"}"#,
        "\n",
        r#":: doubt [Fact committed] {"text":"It was dark"}"#,
        "\n",
        r#":: reader [Voice committed] {"name":"R"}"#,
        "\n",
        "left -depends_on-> key + cafe\u{0301} ^pair [committed] {}\n",
        r#"doubt -counts_against-> left ^dark [committed] {"props":{"ground":"Only the witness saw him."}}"#,
        "\n",
        r#"says(reader,^pair,denies) ^no [committed] {"t_page":1}"#,
    ));
    let page = |page| SliceOptions {
        as_of_page: Some(page),
        ..Default::default()
    };
    let early = run_slice(&maps, Slice::TraceBack, Some("left"), &page(6)).unwrap();
    assert!(!early.dsl.contains("^pair"));
    assert!(!early.dsl.contains("^no"));
    let late = run_slice(&maps, Slice::TraceBack, Some("left"), &page(7)).unwrap();
    assert!(late.order.contains(&"café".into()));
    assert!(late.order.contains(&"^no".into()));
    assert!(late.order.contains(&"^dark".into()));
    let cut = |id| run_slice(&maps, Slice::Without, Some(id), &Default::default()).unwrap();
    for id in ["key", "café", "^pair"] {
        let report = cut(id);
        assert_eq!(report.notes["left"]["status"], "falls");
        assert_eq!(report.notes["left"]["lost"]["depends_on"], json!([id]));
        assert_eq!(
            report.totals["assertions"],
            if id == "^pair" { 2 } else { 3 }
        );
    }
    for id in ["^dark", "doubt", "^no", "reader"] {
        let report = cut(id);
        assert_eq!(report.totals["falls"] + report.totals["shaken"], 0);
    }
}

#[test]
fn nested_objections_non_depends_steps_and_tentative_premises() {
    let maps = kb(r#"
:: c:mara [Char committed] {"name":"Mara"}
:: c:oren [Char committed] {"name":"Oren"}
:: f:will [Fact committed] {"text":"The will is genuine."}
:: f:wax [Fact committed] {"text":"The wax matches."}
:: f:oath [Fact committed] {"text":"The clerk swore to it."}
:: f:debt [Fact committed] {"text":"The clerk owed money."}
:: f:forgiven [Fact committed] {"text":"The debt was cancelled."}
:: prob:will [Problem committed] {"text":"Why does Oren yield?","on":["f:will"]}
f:will -depends_on-> f:wax + f:oath ^proc [committed] {"props":{"ground":"Procedure only."}}
f:debt -counts_against-> ^proc ^debt_doubt [committed] {}
f:forgiven -counts_against-> ^debt_doubt ^rebut [committed] {}
says(c:mara, ^proc, asserts) ^mara_yes [committed] {}
says(c:oren, ^debt_doubt, asserts) ^oren_yes [committed] {}
:: e:setup [Event committed] {"summary":"Plant","t_page":1,"t_story":1}
:: e:payoff [Event committed] {"summary":"Payoff","t_page":4,"t_story":4}
:: f:fog [Fact committed] {"text":"Fog on terrace"}
:: f:specs [Fact committed] {"text":"Broken spectacles"}
:: f:voice [Fact committed] {"text":"Distinct voice"}
:: e:blunder [Event committed] {"summary":"Wrong confession","t_page":5,"t_story":5}
e:blunder -caused_by-> f:fog + f:specs ^cause [committed] {"props":{"ground":"Until she speaks."}}
f:voice -counts_against-> ^cause ^voice_doubt [committed] {}
e:payoff -payoff_for-> e:setup ^pf [committed] {}
f:voice -counts_against-> ^pf ^pf_doubt [committed] {}
:: f:late [Fact committed] {"text":"Late clue","valid_from_page":9}
:: f:claim [Fact committed] {"text":"Plain claim"}
f:claim -depends_on-> f:late ^plain [committed] {}
f:voice -counts_against-> ^plain ^plain_doubt [committed] {}
says(c:oren, ^plain, denies) ^plain_no [committed] {"t_page":1}
:: f:draft [Fact tentative] {"text":"Draft premise"}
:: f:tent [Fact committed] {"text":"Needs draft"}
f:tent -depends_on-> f:wax + f:draft ^tent_pair [committed] {}
f:debt -counts_against-> ^tent_pair ^tent_doubt [committed] {}
"#);
    // Joint reason + objection + objection-to-objection + saying on objection.
    for (slice, target) in [
        (Slice::TraceBack, Some("f:will")),
        (Slice::Without, Some("f:wax")),
        (Slice::Problems, None),
    ] {
        let out = run_slice(&maps, slice, target, &Default::default()).unwrap();
        for id in [
            "^proc",
            "^debt_doubt",
            "f:debt",
            "^rebut",
            "f:forgiven",
            "^mara_yes",
            "^oren_yes",
        ] {
            assert!(
                out.order.contains(&id.into()),
                "{slice:?} missing {id}: {:?}",
                out.order
            );
        }
    }
    // Joint caused_by and payoff_for objections work on trace, without, and cutting the objection.
    let cause_cut = run_slice(&maps, Slice::Without, Some("f:fog"), &Default::default()).unwrap();
    assert_eq!(cause_cut.notes["e:blunder"]["status"], "falls");
    assert!(cause_cut.order.contains(&"^cause".into()));
    assert!(cause_cut.order.contains(&"^voice_doubt".into()));
    assert!(cause_cut.order.contains(&"f:voice".into()));
    let obj_cut = run_slice(&maps, Slice::Without, Some("f:voice"), &Default::default()).unwrap();
    assert!(obj_cut.order.contains(&"^cause".into()));
    assert!(obj_cut.order.contains(&"^pf".into()));
    let pf_trace = run_slice(
        &maps,
        Slice::TraceBack,
        Some("e:payoff"),
        &Default::default(),
    )
    .unwrap();
    assert!(pf_trace.order.contains(&"^pf_doubt".into()));

    // Plain edge whose premise is after the page cutoff does not leak commentary early.
    let early = run_slice(
        &maps,
        Slice::TraceBack,
        Some("f:claim"),
        &SliceOptions {
            as_of_page: Some(5),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(early.order, vec!["f:claim"]);
    let late = run_slice(
        &maps,
        Slice::TraceBack,
        Some("f:claim"),
        &SliceOptions {
            as_of_page: Some(9),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(late.order.contains(&"^plain_doubt".into()));
    assert!(late.order.contains(&"^plain_no".into()));

    // Joint edge with a tentative premise is inactive in committed view and active in the plan.
    let committed = run_slice(
        &maps,
        Slice::TraceBack,
        Some("f:tent"),
        &SliceOptions {
            canon_only: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(committed.order, vec!["f:tent"]);
    let with_tent = run_slice(
        &maps,
        Slice::Without,
        Some("f:wax"),
        &SliceOptions {
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(with_tent.notes["f:tent"]["status"], "falls");
    assert!(with_tent.order.contains(&"^tent_doubt".into()));
}

#[test]
fn joint_edges_render_across_formats_and_redact_without_losing_structure() {
    let text = r#"
<!-- ikb
:: key [Fact committed] {"text":"The brass key"}
:: hour [Fact committed] {"text":"The empty hour"}
:: escape [Fact committed] {"text":"He escaped"}
:: clock [Fact committed] {"text":"The faulty clock"}
:: jo [Char committed] {"name":"Jo"}
:: v:nar [Voice committed] {"name":"Narrator"}
:: k:style [Constraint committed] {"name":"Quiet","statement":"GORE style rule","layer":"style","content_rating":"mature"}
escape -depends_on-> key + hour ^way [committed] {"props":{"ground":"GORE yard only"},"content_rating":"mature"}
clock -counts_against-> ^way ^doubt [committed] {"props":{"ground":"GORE clock"},"content_rating":"mature"}
says(jo, ^way, denies) ^no [committed] {"words":"GORE denial","content_rating":"mature"}
v:nar -bound_by-> k:style ^rule [committed] {"props":{"ground":"GORE reason"},"content_rating":"mature"}
:: t:open [Thread committed] {"summary":"Who left?","commitment":"promised"}
:: e:clue [Event committed] {"summary":"Found key","t_page":8}
t:open -depends_on-> key + e:clue ^t_dep [committed] {}
-->
He slipped out through the yard.
"#;
    let parsed = parse_dsl_files(&[("ch1.md".into(), text.into())]);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    let maps = &parsed.maps;

    // Compact, NamesOnly, Full DSL and Markdown all keep both joint destinations.
    let snap = project_snapshot(maps, &ProjectionKey::author()).unwrap();
    let way = snap.get("^way").unwrap();
    for detail in [Detail::Full, Detail::Compact, Detail::NamesOnly] {
        let rendered = render_record(way, detail);
        assert!(rendered.contains("key + hour"), "{detail:?}: {rendered}");
    }
    let md =
        render_project_markdown_with_passages(maps, &parsed.passages, &parsed.documents, "", false)
            .unwrap();
    assert!(md.contains("The brass key and The empty hour"), "{md}");
    let brief = render_pov_markdown(&ProjectionKey::author(), snap.records.values(), &[], true);
    assert!(
        brief.contains("The brass key and The empty hour"),
        "{brief}"
    );

    // Passage shows one clean edge label and no duplicate props.and.
    let pass = query_passage(
        &parsed,
        "ch1.md",
        Some(17),
        Detail::Compact,
        Some(15),
        false,
    )
    .unwrap();
    assert!(pass
        .records
        .iter()
        .any(|r| r.id == "^way" && r.rendered.contains("key + hour")));

    // Mermaid causal and cluster include both destinations.
    let mm = to_mermaid(maps, &ProjectionKey::author(), &MermaidOptions::default()).unwrap();
    assert!(mm.contains(" & "), "{mm}");

    // Thread last_touched_page sees an Event in a joint depends_on.
    let open = run_slice(maps, Slice::OpenSetups, None, &Default::default()).unwrap();
    assert_eq!(open.notes["t:open"]["last_touched_page"], json!(8));

    // Redaction clears GORE prose while keeping grounded edge visible to author slices and hidden from POV/reader.
    let general_author = SliceOptions {
        max_content_rating: Some(ContentRating::General),
        ..Default::default()
    };
    let traced = run_slice(maps, Slice::TraceBack, Some("escape"), &general_author).unwrap();
    assert!(!traced.dsl.contains("GORE"), "{}", traced.dsl);
    assert!(traced.order.contains(&"^way".into()));
    assert!(traced.order.contains(&"^doubt".into()));
    let cut = run_slice(maps, Slice::Without, Some("key"), &general_author).unwrap();
    assert!(!cut.dsl.contains("GORE"), "{}", cut.dsl);
    assert!(cut.order.contains(&"^way".into()));

    let general_pov = ProjectionKey {
        max_content_rating: Some(ContentRating::General),
        ..ProjectionKey::pov("jo")
    };
    let pov_snap = project_snapshot(maps, &general_pov).unwrap();
    for hidden in ["^way", "^doubt", "^no", "k:style", "^rule"] {
        assert!(!pov_snap.records.contains_key(hidden), "leaked {hidden}");
    }

    // Cyclic edge src in Markdown never recurses infinitely.
    let cyclic = kb(r#"
:: a [Fact committed] {"text":"A"}
^e2 -counts_against-> a ^e1 [committed] {}
^e1 -counts_against-> a ^e2 [committed] {}
"#);
    let _ = render_project_markdown(&cyclic, &Default::default(), "").unwrap();
}

#[test]
fn without_slice_separates_falls_shaken_hanging_and_keeps_under_limit() {
    let maps = kb(r#"
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: part:act [Part committed] {"summary":"Act 1","from_page":1}
:: f:premise [Fact committed] {"text":"The bridge collapsed"}
:: f:other [Fact committed] {"text":"Bo owes Ann a debt"}
part:act -depends_on-> f:premise ^act_on [committed] {}
:: e:kept_scene [Event committed] {"summary":"Ann crosses the gorge","t_page":2,"actors":["c:ann"],"keep":true}
e:kept_scene -depends_on-> f:premise ^kept_on [committed] {}
:: e:shaken [Event committed] {"summary":"Bo meets Ann","t_page":4,"actors":["c:ann","c:bo"]}
e:shaken -depends_on-> f:premise ^shaken_1 [committed] {}
e:shaken -depends_on-> f:other ^shaken_2 [committed] {}
:: e:plant [Event committed] {"summary":"Loose rope","t_page":3}
e:plant -foreshadows-> e:kept_scene ^fs [committed] {}
:: t:q [Thread committed] {"summary":"Will the rope hold?","setup_event_id":"e:kept_scene"}
delivery(c:ann, visual_action) ^d [committed] {"event_id":"e:kept_scene","summary":"Saw the drop"}
believes(c:ann, f:premise, knows_true) ^b [committed] {"acquisition":"observed","delivery_id":"^d"}
reader_knows(f:premise, 1, reliable) ^r [committed] {}
c:ann -relates_to-> c:bo ^bond [committed] {"keep":true}
"#);

    let full = run_slice(
        &maps,
        Slice::Without,
        Some("f:premise"),
        &SliceOptions::default(),
    )
    .unwrap();
    assert_eq!(full.totals["falls"], 1);
    assert_eq!(full.totals["shaken"], 1);
    assert_eq!(full.totals["left_hanging"], 3);
    assert_eq!(full.totals["assertions"], 7); // four edges, delivery, belief, reveal
    assert_eq!(full.totals["keeps"], 1);
    assert_eq!(full.notes["e:kept_scene"]["status"], "falls");
    assert_eq!(full.notes["e:kept_scene"]["keep"], true);
    // The payoff edge falls because the scene did. The plant survives.
    assert_eq!(
        full.notes["e:kept_scene"]["lost"],
        json!({"depends_on":["f:premise"]})
    );
    assert_eq!(full.notes["e:shaken"]["status"], "shaken");
    assert_eq!(full.notes["e:shaken"]["remaining"], json!(["f:other"]));
    assert_eq!(
        full.notes["e:plant"]["lost"]["payoff"],
        json!(["e:kept_scene"])
    );
    assert_eq!(full.notes["t:q"]["lost"]["setup"], json!(["e:kept_scene"]));
    assert_eq!(
        full.notes["part:act"]["lost"]["premise"],
        json!(["f:premise"])
    );
    assert_eq!(
        full.order.iter().filter(|id| id.starts_with('^')).count(),
        full.totals["assertions"]
    );

    // Keeps are prioritized so a tight limit still includes them while preserving truthful totals.
    let tight = run_slice(
        &maps,
        Slice::Without,
        Some("f:premise"),
        &SliceOptions {
            limit: Some(2),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(tight.truncated);
    assert_eq!(tight.totals, full.totals);
    assert_eq!(tight.order, ["f:premise", "e:kept_scene"]);
    assert_eq!(tight.totals["keeps"], 1);
    assert!(tight.notes.contains_key("e:kept_scene"));

    // Removing a Part also reports keeps inside the removed Part itself.
    let part_out = run_slice(
        &maps,
        Slice::Without,
        Some("part:act"),
        &SliceOptions::default(),
    )
    .unwrap();
    assert_eq!(part_out.totals["keeps"], 1);
    assert_eq!(part_out.notes["e:kept_scene"]["status"], "removed");

    // Kept assertions follow the same rule as the rest and are shown individually.
    let char_out = run_slice(
        &maps,
        Slice::Without,
        Some("c:ann"),
        &SliceOptions::default(),
    )
    .unwrap();
    assert_eq!(char_out.totals["keeps"], 2);
    assert_eq!(char_out.notes["e:kept_scene"]["status"], "left_hanging");
    assert_eq!(char_out.notes["^bond"]["status"], "falls");
    assert_eq!(char_out.notes["^bond"]["lost"]["source"], json!(["c:ann"]));
}

#[test]
fn problems_slice_dedups_nearer_preserves_parallel_and_sorts_most_then_lowest() {
    let maps = kb(r#"
:: part:book [Part committed] {"summary":"Book","from_page":1}
:: part:arc [Part committed] {"summary":"Arc","parent_id":"part:book","from_page":10}
:: part:ch1 [Part committed] {"summary":"Ch 1","parent_id":"part:arc","from_page":10}
:: part:ch2 [Part committed] {"summary":"Ch 2","parent_id":"part:arc","from_page":20}
:: f:book_p [Fact committed] {"text":"Book premise"}
:: f:arc_p [Fact committed] {"text":"Arc premise"}
:: f:above_arc [Fact committed] {"text":"Even older premise"}
:: f:branch_a [Fact committed] {"text":"Branch A"}
:: f:branch_b [Fact committed] {"text":"Branch B"}
part:book -depends_on-> f:book_p ^bp [committed] {}
part:arc -depends_on-> f:arc_p ^ap [committed] {}
f:arc_p -depends_on-> f:above_arc ^up [committed] {}
:: e:1 [Event committed] {"summary":"Scene 1","t_page":11}
:: e:2 [Event committed] {"summary":"Scene 2","t_page":21}
:: e:3 [Event committed] {"summary":"Scene 3","t_page":12}
:: e:4 [Event committed] {"summary":"Scene 4","t_page":13}
e:1 -depends_on-> f:arc_p ^d1 [committed] {}
e:2 -depends_on-> f:arc_p ^d2 [committed] {}
e:3 -depends_on-> f:branch_a ^d3a [committed] {}
e:3 -depends_on-> f:branch_b ^d3b [committed] {}
e:4 -depends_on-> f:branch_a ^d4a [committed] {}
e:4 -depends_on-> f:branch_b ^d4b [committed] {}
:: prob:1 [Problem committed] {"text":"P1","on":["e:1"]}
:: prob:2 [Problem committed] {"text":"P2","on":["e:2"]}
:: prob:3 [Problem committed] {"text":"P3","on":["e:3"],"tried":["a","b"]}
:: prob:4 [Problem committed] {"text":"P4","on":["e:4"]}
:: prob:done [Problem committed] {"text":"Fixed","on":["e:1"],"status":"fixed"}
:: prob:ok [Problem committed] {"text":"Accepted","on":["e:2"],"status":"accepted"}
"#);

    let report = run_slice(
        &maps,
        Slice::Problems,
        Some("part:arc"),
        &SliceOptions::default(),
    )
    .unwrap();
    assert_eq!(report.totals["open_problems"], 4);
    assert_eq!(report.totals["repeated_fixes"], 1);
    assert_eq!(report.totals["untouched_premises"], 1);

    // f:above_arc explains the same pair [prob:1, prob:2] as nearer f:arc_p, so f:above_arc is deduplicated.
    assert!(report.notes.contains_key("f:arc_p"));
    assert!(!report.notes.contains_key("f:above_arc"));

    // Parallel branches f:branch_a and f:branch_b explain [prob:3, prob:4] in part:ch1 (depth 3, lower than part:arc depth 2).
    assert!(report.notes.contains_key("f:branch_a"));
    assert!(report.notes.contains_key("f:branch_b"));
    assert_eq!(report.notes["f:branch_a"]["lowest_part"], "part:ch1");
    assert_eq!(report.notes["f:arc_p"]["lowest_part"], "part:arc");

    // Enclosing book premise is listed as untouched.
    assert_eq!(report.notes["f:book_p"]["no_problem_leads_to"], true);
    assert_eq!(report.notes["f:book_p"]["premise_of"], json!(["part:book"]));

    // Fixed and accepted problems are excluded.
    assert!(!report.notes.contains_key("prob:done"));
    assert!(!report.notes.contains_key("prob:ok"));

    // Tight limit keeps the lowest shared causes first (part:ch1 beats part:arc when both explain 2).
    let top2 = run_slice(
        &maps,
        Slice::Problems,
        Some("part:arc"),
        &SliceOptions {
            limit: Some(3),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(top2.truncated);
    assert_eq!(top2.order, ["part:arc", "f:branch_a", "f:branch_b"]);
    assert!(top2.notes.contains_key("f:branch_a"));
    assert!(top2.notes.contains_key("f:branch_b"));
}

#[test]
fn a_belief_needs_its_target_and_at_least_one_source() {
    let maps = kb(r#"
:: c:a [Char committed] {"name":"Ann"}
:: f:p [Fact committed] {"text":"An accident"}
:: e:saw [Event committed] {"summary":"Saw"}
:: e:heard [Event committed] {"summary":"Heard"}
delivery(c:a, visual_action) ^d [committed] {"event_id":"e:heard","fact_id":"f:p","summary":"Seen"}
believes(c:a, f:p, knows_true) ^b [committed] {"keep":true,"source_event":"e:saw","acquisition":"observed","delivery_id":"^d"}
:: e:act [Event committed] {"summary":"Act"}
e:act -depends_on-> ^b ^act [committed] {}
"#);
    let run = |id| run_slice(&maps, Slice::Without, Some(id), &SliceOptions::default()).unwrap();
    let shaken = run("e:heard");
    assert_eq!(shaken.notes["^b"]["status"], "shaken");
    assert_eq!(shaken.notes["^b"]["remaining"], json!(["e:saw"]));
    assert_eq!(shaken.totals["falls"], 0);
    let lost = run("f:p");
    assert_eq!(lost.notes["^b"]["status"], "falls");
    assert_eq!(lost.notes["e:act"]["status"], "falls");
    assert_eq!(lost.totals["assertions"], 2);
}

#[test]
fn cycles_keep_a_nearest_cause_and_stop_after_each_record_falls_once() {
    let maps = kb(r#"
:: e:a [Event committed] {"summary":"A"}
:: e:b [Event committed] {"summary":"B"}
:: e:c [Event committed] {"summary":"C"}
e:a -depends_on-> e:b ^ab [committed] {}
e:b -depends_on-> e:a ^ba [committed] {}
e:c -depends_on-> e:a ^ca [committed] {}
:: prob:a [Problem committed] {"on":["e:c"],"because_of":["e:a"],"text":"First"}
:: prob:b [Problem committed] {"on":["e:b"],"text":"Second"}
"#);
    let options = SliceOptions::default();
    let causes = run_slice(&maps, Slice::Problems, None, &options).unwrap();
    assert_eq!(causes.totals["shared_causes"], 1);
    assert_eq!(causes.notes["e:a"]["explains"], json!(["prob:a", "prob:b"]));
    assert!(!causes.notes["e:a"].contains_key("lowest_part"));
    let out = run_slice(&maps, Slice::Without, Some("e:a"), &options).unwrap();
    assert_eq!(out.totals["falls"], 2);
    assert_eq!(out.totals["assertions"], 3);
}

#[test]
fn an_unplaced_part_still_has_children_and_explicit_links() {
    let maps = kb(r#"
:: part:a [Part committed] {"summary":"Arc"}
:: part:b [Part committed] {"summary":"Scene","parent_id":"part:a","keep":true}
:: e:a [Event committed] {"summary":"A"}
:: e:b [Event committed] {"summary":"B","t_page":1}
e:a -depends_on-> part:b ^ab [committed] {}
:: prob:a [Problem committed] {"on":["part:b"],"text":"First"}
"#);
    let options = SliceOptions::default();
    let out = run_slice(&maps, Slice::Without, Some("part:a"), &options).unwrap();
    assert_eq!(out.notes["part:a"]["unplaced"], true);
    assert_eq!(out.notes["part:b"]["status"], "removed");
    assert_eq!(out.notes["e:a"]["status"], "falls");
    assert!(!out.order.contains(&"e:b".into()));
    let causes = run_slice(&maps, Slice::Problems, Some("part:a"), &options).unwrap();
    assert_eq!(causes.notes["part:b"]["lowest_part"], "part:b");
}

#[test]
fn a_lost_edge_can_leave_both_endpoints_in_place() {
    let maps = kb(r#"
:: f:a [Fact committed] {"text":"A"}
:: f:b [Fact committed] {"text":"B"}
:: f:c [Fact committed] {"text":"C"}
:: e:act [Event committed] {"summary":"Act"}
e:act -depends_on-> f:a ^first [committed] {}
e:act -depends_on-> f:b ^second [committed] {}
^first -depends_on-> f:c ^evidence [committed] {}
"#);
    let out = run_slice(&maps, Slice::Without, Some("f:c"), &Default::default()).unwrap();
    assert_eq!(out.notes["e:act"]["lost"]["depends_on"], json!(["^first"]));
    assert_eq!(out.notes["e:act"]["remaining"], json!(["f:b"]));
    let mut only = maps;
    only.edges.remove("^second");
    let out = run_slice(&only, Slice::Without, Some("f:c"), &Default::default()).unwrap();
    assert_eq!(out.notes["e:act"]["status"], "falls");
    assert_eq!(out.notes["e:act"]["lost"], json!({"depends_on":["^first"]}));
}

#[test]
fn parallels_render_redact_and_stay_out_of_restricted_search() {
    let text = r#"
<!-- ikb
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: e:a [Event committed] {"summary":"First act","t_page":1}
:: e:b [Event committed] {"summary":"Second act","t_page":4}
:: par:foils [Parallel committed] {"sides":["c:ann","c:bo"],"ground":"GORE foil note","description":"GORE detail","content_rating":"mature"}
:: par:acts [Parallel committed] {"in":"par:foils","sides":{"c:ann":"e:a","c:bo":"e:b"},"match":"opposite","ground":"GORE contrast","unspoken":true,"content_rating":"mature"}
:: par:gap [Parallel committed] {"in":"par:foils","sides":{"c:ann":"e:a"}}
-->
Ann opened the gate.

<!-- ikb
:: e:other [Event committed] {"summary":"Later","t_page":5}
-->
Bo locked it behind her.
"#;
    let parsed = parse_dsl_files(&[("ch1.md".into(), text.into())]);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    let maps = &parsed.maps;

    let snap = project_snapshot(maps, &ProjectionKey::author()).unwrap();
    let acts = snap.get("par:acts").unwrap();
    for detail in [Detail::Full, Detail::Compact, Detail::NamesOnly] {
        let line = render_record(acts, detail);
        assert!(
            line.contains("c:ann") && line.contains("e:a"),
            "{detail:?}: {line}"
        );
    }
    let md =
        render_project_markdown_with_passages(maps, &parsed.passages, &parsed.documents, "", false)
            .unwrap();
    assert!(md.contains("## Parallels"), "{md}");
    assert!(md.contains("Ann: First act"), "{md}");
    assert!(!md.contains("`-`"), "{md}");

    let general = SliceOptions {
        max_content_rating: Some(ContentRating::General),
        ..Default::default()
    };
    let slice = run_slice(maps, Slice::Parallels, Some("c:ann"), &general).unwrap();
    assert!(!slice.dsl.contains("GORE"), "{}", slice.dsl);
    assert!(slice.dsl.contains(REDACTED), "{}", slice.dsl);
    assert_eq!(slice.notes["par:gap"]["missing_on"], json!(["c:bo"]));
    assert_eq!(slice.notes["par:acts"]["said_anyway"], json!(false));

    // Restricted find refuses kind=Parallel without naming Parallel in the allowed list.
    let err = find_records(
        maps,
        &ProjectionKey::pov("c:ann"),
        "foil",
        Some(&["Parallel".into()]),
        15,
        0,
    )
    .unwrap_err();
    assert!(!err.to_string().contains("Parallel,"));
    assert!(
        find_records(maps, &ProjectionKey::pov("c:ann"), "GORE", None, 15, 0)
            .unwrap()
            .records
            .is_empty()
    );
}

#[test]
fn a_telling_is_remembered_by_its_listeners_without_leaking_truth_or_outside_edges() {
    let story = |truth: &str| {
        format!(
            r#"
:: c:teller [Char committed] {{"name":"Maren"}}
:: c:ann [Char committed] {{"name":"Ann"}}
:: c:ben [Char committed] {{"name":"Ben"}}
:: c:stranger [Char committed] {{"name":"Voss"}}
:: c:outsider [Char committed] {{"name":"Outsider"}}
:: c:duke [Char committed] {{"name":"Duke"}}
:: v:chron [Voice committed] {{"name":"Chronicler","person":"third","tense":"past"}}
:: p:hall [Place committed] {{"name":"Hall"}}
:: p:lair [Place committed] {{"name":"Secret Lair"}}
:: p:tower [Place committed] {{"name":"Tower"}}
:: e:arrive [Event committed] {{"summary":"Ann enters the hall","actors":["c:ann"],"location_id":"p:hall","t_page":1,"t_story":1}}
c:duke -located_at-> p:lair ^duke_real [committed] {{"valid_from_page":1,"valid_from_story":1}}
:: e:fire [Event committed] {{"summary":"Maren tells a story round the fire","teller":"c:teller","participants":["c:ann","c:ben","c:stranger"],"t_page":2,"t_story":5}}
:: e:inside [Event committed] {{"summary":"The Duke confronts Outsider in the tower","frame_id":"e:fire","actors":["c:duke","c:outsider"],"location_id":"p:tower","t_page":2,"t_story":99{truth}}}
:: e:later_beat [Event committed] {{"summary":"The tower falls","frame_id":"e:fire","t_page":8,"t_story":100}}
:: f:lore [Fact committed] {{"text":"Iron binds the tower","frame_id":"e:fire","valid_from_page":2{truth}}}
:: f:tale_secret [Fact committed] {{"text":"Secret inside tale","frame_id":"e:fire","visibility":"secret"}}
c:duke -located_at-> p:tower ^duke_tale [committed] {{"frame_id":"e:fire","valid_from_page":2{truth}}}
:: e:letter [Event committed] {{"summary":"Ann reads the chronicle","teller":"v:chron","observers":["c:ann"],"t_page":3,"t_story":6}}
:: e:letter_beat [Event committed] {{"summary":"The road flooded","frame_id":"e:letter","t_page":3,"t_story":1{truth}}}
"#
        )
    };
    let none = story("");
    let truth_true = story(r#","true_in_story":true"#);
    let truth_false = story(r#","true_in_story":false"#);

    // Flipping true_in_story on framed Events, Facts, and Edges changes nothing in restricted views.
    for key in [
        at_page(10, ProjectionKey::pov("c:ann")),
        at_story(5, ProjectionKey::pov("c:ann")),
        ProjectionKey::reader(10),
    ] {
        let base_log = transcript(&kb(&none), &key);
        assert_same(&truth_true, &base_log, &key, "true_in_story=true");
        assert_same(&truth_false, &base_log, &key, "true_in_story=false");
        assert!(base_log.iter().all(|line| !line.contains("true_in_story")));
        assert!(base_log.iter().all(|line| !line.contains("v:chron")));
        assert!(base_log.iter().all(|line| !line.contains("f:tale_secret")));
    }

    // Listener remembers the fire, the stranger met only there, and what was said (in Inside tales),
    // without leaking c:duke's real-world edge to p:hall.
    let ann_key = at_page(5, ProjectionKey::pov("c:ann"));
    let ann = view(&truth_false, &ann_key);
    for expected in [
        "e:fire",
        "c:teller",
        "c:stranger",
        "e:inside",
        "f:lore",
        "^duke_tale",
        "c:duke",
        "e:letter",
        "e:letter_beat",
    ] {
        assert!(ann.records.contains_key(expected), "missing {expected}");
    }
    assert!(!ann.records.contains_key("^duke_real"));
    assert!(!ann.records.contains_key("p:lair"));
    assert!(!ann.records.contains_key("e:later_beat"));
    assert!(!ann.records.contains_key("f:tale_secret"));
    assert_eq!(
        ann.event("e:fire").unwrap().teller.as_deref(),
        Some("c:teller")
    );
    assert_eq!(ann.event("e:letter").unwrap().teller, None);
    assert_eq!(ann.records["e:inside"].frame_id.as_deref(), Some("e:fire"));

    let md = render_pov_markdown(&ann_key, ann.records.values(), &[], false);
    let (main, tales) = md.split_once("## Inside tales").unwrap();
    assert!(main.contains("e:fire") && !main.contains("e:inside") && !main.contains("^duke_tale"));
    assert!(tales.contains("e:inside") && tales.contains("f:lore") && tales.contains("^duke_tale"));

    // Inner story clock (t_story: 99) is not cut by outer as_of_story (5).
    let ann_s5 = view(&truth_false, &at_story(5, ProjectionKey::pov("c:ann")));
    assert!(ann_s5.records.contains_key("e:fire"));
    assert!(ann_s5.records.contains_key("e:inside"));
    assert!(!ann_s5.records.contains_key("e:letter"));

    // A non-listener cast inside the tale still sees zero trace of the fire or tale.
    let out = view(&truth_false, &at_page(10, ProjectionKey::pov("c:outsider")));
    assert_eq!(ids(&out), ["c:outsider"]);

    // Reader sees Voice teller rewritten to "narrator", never the Voice ID.
    let reader = view(&truth_false, &ProjectionKey::reader(10));
    assert_eq!(
        reader.event("e:letter").unwrap().teller.as_deref(),
        Some("narrator")
    );
    assert!(reader.records.contains_key("e:letter_beat"));
}

#[test]
fn inside_a_tale_is_isolated_and_unseen_inside_fails_like_missing() {
    let base = r#"
:: c:old [Char committed] {"name":"Old Man"}
:: c:guest [Char committed] {"name":"Guest"}
:: c:cutts [Char committed] {"name":"Cutts","public_role":"keeper"}
:: c:bob [Char committed] {"name":"Bob"}
:: c:smith [Char committed] {"name":"Smith"}
:: p:inn [Place committed] {"name":"Inn"}
:: p:pond [Place committed] {"name":"Pond"}
:: v:old [Voice committed] {"char_id":"c:old","name":"Old Man's voice","person":"first","tense":"past"}
:: v:chron [Voice committed] {"name":"Chronicle","person":"third","tense":"past"}
:: i:roses [Image committed] {"name":"Roses"}
:: e:tale [Event committed] {"summary":"Old Man speaks","teller":"c:old","observers":["c:guest"],"location_id":"p:inn","t_page":1,"t_story":200}
:: e:chase [Event committed] {"frame_id":"e:tale","summary":"Chase to pond","actors":["c:bob","c:smith","c:cutts"],"location_id":"p:pond","t_page":10,"t_story":10}
:: e:spill [Event committed] {"frame_id":"e:tale","summary":"Sack spills","actors":["c:bob"],"observers":["c:cutts"],"location_id":"p:pond","t_page":20,"t_story":20}
:: f:cabbages [Fact committed] {"frame_id":"e:tale","text":"Twenty cabbages","visibility":"secret","valid_from_story":18}
f:cabbages -about-> e:spill ^tipped [committed] {"frame_id":"e:tale"}
believes(c:cutts, f:cabbages, knows_true) ^cutts_sees [committed] {"frame_id":"e:tale","acquisition":"observed","source_event":"e:spill"}
reader_knows(f:cabbages, 20, reliable) ^r_cab [committed] {"frame_id":"e:tale"}
says(v:old, f:cabbages, asserts) ^old_line [committed] {"frame_id":"e:tale","t_page":20,"t_story":20,"words":"Out rolled cabbages."}
e:spill -evokes-> i:roses ^ev_roses [committed] {"frame_id":"e:tale"}
:: e:nested [Event committed] {"frame_id":"e:tale","summary":"Bob tells a yarn","teller":"c:bob","observers":["c:cutts"],"t_page":15,"t_story":15}
:: e:yarn_beat [Event committed] {"frame_id":"e:nested","summary":"Poachers in the dark","actors":["c:bob"],"t_page":15,"t_story":1}
:: e:chron_tale [Event committed] {"summary":"Chronicle entry","teller":"v:chron","observers":["c:guest"],"t_page":2,"t_story":201}
:: e:chron_beat [Event committed] {"frame_id":"e:chron_tale","summary":"Bridge falls","actors":["c:cutts"],"t_page":2,"t_story":3}
"#;
    let outer_noise = r#"
:: c:unseen [Char committed] {"name":"UNSEEN outer spy"}
:: p:lair [Place committed] {"name":"UNSEEN outer lair"}
:: k:outer_rule [Constraint committed] {"name":"UNSEEN rule","statement":"Outer only"}
:: f:outer_common [Fact committed] {"text":"UNSEEN inn fact","visibility":"common"}
:: e:outer_ev [Event committed] {"summary":"UNSEEN inn brawl","actors":["c:cutts","c:unseen"],"location_id":"p:lair","t_page":1,"t_story":199}
c:cutts -located_at-> p:lair ^outer_loc [committed] {"valid_from_page":1,"valid_from_story":199}
says(c:old, f:outer_common, asserts) ^outer_sup [committed] {"event_id":"e:outer_ev","words":"UNSEEN override","supersedes":"^cutts_sees"}
:: e:future_tale [Event committed] {"summary":"UNSEEN future tale","teller":"c:old","observers":["c:guest"],"t_page":99,"t_story":250}
:: e:draft_tale [Event tentative] {"summary":"UNSEEN draft tale","teller":"c:old","observers":["c:guest"],"t_page":1,"t_story":200}
:: e:not_a_tale [Event committed] {"summary":"UNSEEN regular event","actors":["c:old"],"t_page":1,"t_story":200}
"#;
    let pov_only_noise = r#"
says(c:bob, f:cabbages, asserts) ^private_inner [committed] {"frame_id":"e:tale","event_id":"e:chase","to":["c:smith"],"private":true,"words":"UNSEEN whisper","supersedes":"^cutts_sees"}
"#;
    let full = format!(
        "{}{}",
        base.replace("\"t_story\":20}", "\"t_story\":20,\"true_in_story\":false}"),
        outer_noise
    );
    let pov_full = format!("{full}{pov_only_noise}");
    let bare_maps = kb(base);
    let full_maps = kb(&full);
    let pov_full_maps = kb(&pov_full);

    // Inside `e:tale`, restricted views are byte-for-byte identical regardless of outer story
    // and `true_in_story`, and POV views are also identical despite unheard private inner sayings.
    let inside_key = |mut key: ProjectionKey, tale: &str| {
        key.inside = Some(tale.into());
        key
    };
    for key in [
        inside_key(at_page(25, ProjectionKey::pov("c:cutts")), "e:tale"),
        inside_key(at_story(15, ProjectionKey::pov("c:cutts")), "e:tale"),
        inside_key(at_story(25, ProjectionKey::pov("c:cutts")), "e:tale"),
        inside_key(ProjectionKey::reader(25), "e:tale"),
        inside_key(at_page(5, ProjectionKey::pov("c:cutts")), "e:chron_tale"),
        inside_key(ProjectionKey::reader(5), "e:chron_tale"),
    ] {
        let base_log = transcript(&bare_maps, &key);
        let full_log = transcript(&full_maps, &key);
        assert_eq!(base_log, full_log, "{key:?}");
        if key.mode == ProjectionMode::Pov {
            assert_eq!(base_log, transcript(&pov_full_maps, &key), "pov {key:?}");
        }
        for line in &full_log {
            let answer = line.split_once(": ").unwrap().1;
            assert!(!answer.contains("UNSEEN"), "{line}");
            assert!(!answer.contains("true_in_story"), "{line}");
            assert!(!answer.contains("v:old"), "{line}");
            assert!(!answer.contains("v:chron"), "{line}");
        }
    }

    // Check contents of Cutts's POV inside e:tale at page 25 and story 15.
    let cutts_25 = project_snapshot(
        &full_maps,
        &inside_key(at_page(25, ProjectionKey::pov("c:cutts")), "e:tale"),
    )
    .unwrap();
    assert!(cutts_25.records.contains_key("e:spill"));
    assert!(cutts_25.records.contains_key("f:cabbages"));
    assert_eq!(cutts_25.records["e:spill"].frame_id, None);
    // Nested tale stays a tale inside e:tale.
    assert_eq!(
        cutts_25.records["e:yarn_beat"].frame_id.as_deref(),
        Some("e:nested")
    );
    // Outer events, facts, rules, and edges never enter.
    for absent in [
        "e:tale",
        "e:outer_ev",
        "f:outer_common",
        "k:outer_rule",
        "^outer_loc",
    ] {
        assert!(!cutts_25.records.contains_key(absent), "leaked {absent}");
    }

    // Inner story clock: at story 15, e:chase (10) and e:nested (15) are visible, e:spill (20) is not.
    let cutts_s15 = project_snapshot(
        &full_maps,
        &inside_key(at_story(15, ProjectionKey::pov("c:cutts")), "e:tale"),
    )
    .unwrap();
    assert!(cutts_s15.records.contains_key("e:chase"));
    assert!(cutts_s15.records.contains_key("e:nested"));
    assert!(!cutts_s15.records.contains_key("e:spill"));

    // Reader inside e:tale sees narrator Voice rewritten to "narrator".
    let reader_25 =
        project_snapshot(&full_maps, &inside_key(ProjectionKey::reader(25), "e:tale")).unwrap();
    match &reader_25.records["^old_line"].body {
        Body::Saying(s) => assert_eq!(s.speaker, NARRATOR_SPEAKER),
        _ => panic!("expected saying"),
    }

    // Author slices work inside a tale (including Voice, Image, and Tales for nested tales).
    let voice_opts = SliceOptions {
        inside: Some("e:tale".into()),
        ..Default::default()
    };
    let v = run_slice(&full_maps, Slice::Voice, Some("v:old"), &voice_opts).unwrap();
    assert!(v.order.contains(&"^old_line".to_string()));
    let img = run_slice(&full_maps, Slice::Image, Some("i:roses"), &voice_opts).unwrap();
    assert!(img.order.contains(&"^ev_roses".to_string()));
    let nested_tales = run_slice(&full_maps, Slice::Tales, None, &voice_opts).unwrap();
    assert_eq!(nested_tales.order, vec!["e:nested"]);

    // Any `inside` the viewer cannot know about fails identically to a missing ID (`NotFoundOrHidden`).
    for key_base in [
        at_page(25, ProjectionKey::pov("c:cutts")),
        ProjectionKey::reader(25),
    ] {
        let missing = project_snapshot(&full_maps, &inside_key(key_base.clone(), "e:missing"));
        assert_eq!(missing, Err(ProjectionError::NotFoundOrHidden));
        let mut canon = inside_key(key_base.clone(), "e:draft_tale");
        canon.canon_only = true;
        assert_eq!(project_snapshot(&full_maps, &canon), missing);
        for forbidden in ["e:future_tale", "e:not_a_tale", "f:outer_common"] {
            let got = project_snapshot(&full_maps, &inside_key(key_base.clone(), forbidden));
            assert_eq!(got, missing, "oracle leak for {forbidden} on {key_base:?}");
        }
    }
}

#[test]
fn recognized_at_masks_disguised_people_in_reader_views_until_recognition_page() {
    let story = r#"
:: c:bob [Char committed] {"name":"Bob"}
:: c:smith [Char committed] {"name":"Smith"}
:: c:cutts [Char committed] {"name":"Cutts"}
:: c:lewis [Char committed] {"name":"Lewis"}
:: c:old [Char committed] {"name":"Old Man"}
:: v:old [Voice committed] {"char_id":"c:old","name":"Old Man","person":"first","tense":"past"}
:: e:tale [Event committed] {"summary":"Old Man speaks","teller":"c:old","t_page":1,"t_story":200}
:: e:boast [Event committed] {"frame_id":"e:tale","summary":"Cutts boasts","actors":["c:cutts"],"t_page":30,"t_story":30}
:: e:run [Event committed] {"frame_id":"e:tale","summary":"Three men chase Bob","actors":["c:bob","c:smith","c:cutts","c:lewis"],"t_page":65,"t_story":65}
says(v:old, c:cutts, names) ^mask_cutts [committed] {"frame_id":"e:tale","event_id":"e:run","t_page":65,"words":"three men","recognized_at":68}
says(v:old, c:lewis, names) ^mask_second [committed] {"frame_id":"e:tale","event_id":"e:run","t_page":65,"words":"three men","recognized_at":70}
"#;
    let bare_story = r#"
:: c:bob [Char committed] {"name":"Bob"}
:: c:smith [Char committed] {"name":"Smith"}
:: c:cutts [Char committed] {"name":"Cutts"}
:: c:old [Char committed] {"name":"Old Man"}
:: v:old [Voice committed] {"char_id":"c:old","name":"Old Man","person":"first","tense":"past"}
:: e:tale [Event committed] {"summary":"Old Man speaks","teller":"c:old","t_page":1,"t_story":200}
:: e:boast [Event committed] {"frame_id":"e:tale","summary":"Cutts boasts","actors":["c:cutts"],"t_page":30,"t_story":30}
:: e:run [Event committed] {"frame_id":"e:tale","summary":"Three men chase Bob","actors":["c:bob","c:smith"],"t_page":65,"t_story":65}
:: f:unseen [Fact committed] {"frame_id":"e:tale","text":"UNSEEN","visibility":"secret"}
says(v:old, f:unseen, asserts) ^mask_cutts [committed] {"frame_id":"e:tale","event_id":"e:run","t_page":65,"words":"three men"}
says(v:old, f:unseen, asserts) ^mask_second [committed] {"frame_id":"e:tale","event_id":"e:run","t_page":65,"words":"three men"}
"#;
    let bare_maps = kb(bare_story);
    let maps = kb(story);

    // Works both outside the tale and inside it!
    for inside in [None, Some("e:tale".to_string())] {
        let at = |page| ProjectionKey {
            inside: inside.clone(),
            ..ProjectionKey::reader(page)
        };
        // Page 65: byte-for-byte identical to a graph where Cutts and Lewis aren't in `e:run`
        // and the `names` sayings carry no target/how/recognized_at.
        let bare_65 = transcript(&bare_maps, &at(65));
        let full_65 = transcript(&maps, &at(65));
        assert_eq!(bare_65, full_65, "inside={inside:?}");
        for line in &full_65 {
            let answer = line.split_once(": ").unwrap().1;
            assert!(!answer.contains("c:lewis"), "{line}");
            assert!(!answer.contains("Lewis"), "{line}");
            assert!(!answer.contains("\"recognized_at\":68"), "{line}");
            assert!(!answer.contains("\"recognized_at\":70"), "{line}");
        }
        // Page 65: neither Cutts (even though known from page 30!) nor Lewis appears in e:run,
        // Lewis (never seen before) is completely absent from reader view and find,
        // and the `names` sayings keep their words without giving away their target.
        let r65 = project_snapshot(&maps, &at(65)).unwrap();
        assert_eq!(r65.event("e:run").unwrap().actors, ["c:bob", "c:smith"]);
        assert!(r65.nodes().all(|n| n.id != "c:lewis"));
        assert!(find_records(&maps, &at(65), "Lewis", None, 15, 0)
            .unwrap()
            .records
            .is_empty());
        match &r65.records["^mask_cutts"].body {
            Body::Saying(s) => {
                assert_eq!(s.words, "three men");
                assert_eq!(s.target, None);
                assert_eq!(s.how, None);
            }
            _ => panic!("expected saying"),
        }

        // Page 68: Cutts is recognized, Lewis is still masked.
        let r68 = project_snapshot(&maps, &at(68)).unwrap();
        assert_eq!(
            r68.event("e:run").unwrap().actors,
            ["c:bob", "c:smith", "c:cutts"]
        );
        match &r68.records["^mask_cutts"].body {
            Body::Saying(s) => {
                assert_eq!(s.target.as_deref(), Some("c:cutts"));
                assert_eq!(s.how, Some(SayingHow::Names));
            }
            _ => panic!("expected saying"),
        }
        assert!(r68.nodes().all(|n| n.id != "c:lewis"));

        // Page 70: both Cutts and Lewis are recognized.
        let r70 = project_snapshot(&maps, &at(70)).unwrap();
        assert_eq!(
            r70.event("e:run").unwrap().actors,
            ["c:bob", "c:smith", "c:cutts", "c:lewis"]
        );
    }
}

#[test]
fn part_pace_is_author_only_and_survives_redaction() {
    let base = r#"
:: c:ann [Char committed] {"name":"Ann"}
:: e:a [Event committed] {"summary":"Beat","actors":["c:ann"],"t_page":1,"t_story":1}
"#;
    let with_parts = format!(
        "{base}\n\
:: p1 [Part committed] {{\"summary\":\"Played out\",\"from_page\":1,\"pace\":\"scene\",\"content_rating\":\"mature\"}}\n\
:: p2 [Part committed] {{\"summary\":\"Summed up\",\"from_page\":5,\"pace\":\"summary\"}}\n\
:: p3 [Part committed] {{\"summary\":\"Paused\",\"from_page\":9,\"pace\":\"pause\"}}\n\
:: p4 [Part committed] {{\"summary\":\"Skipped\",\"from_page\":12,\"pace\":\"ellipsis\"}}\n"
    );
    let base_maps = kb(base);
    let full_maps = kb(&with_parts);
    // Restricted views never change because of Part.pace.
    for key in [
        at_page(15, ProjectionKey::pov("c:ann")),
        ProjectionKey::reader(15),
    ] {
        assert_eq!(
            transcript(&base_maps, &key),
            transcript(&full_maps, &key),
            "{key:?}"
        );
    }
    // Redacted author snapshot keeps Part.pace while redacting Part.summary.
    let redacted = snapshot(
        &full_maps,
        &QueryContext {
            max_content_rating: Some(ContentRating::General),
            ..Default::default()
        },
    )
    .unwrap();
    match &redacted.records["p1"].body {
        Body::Part(p) => {
            assert_eq!(p.pace, Some(Pace::Scene));
            assert_eq!(p.summary, REDACTED);
        }
        _ => panic!("expected Part"),
    }
}

#[test]
fn closing_a_thread_does_not_make_it_a_scene_neighbor() {
    let maps = kb(r#"
:: c [Char committed] {"name":"C"}
:: a [Fact committed] {"text":"Rain","visibility":"common"}
:: z [Thread committed] {"summary":"Where?","visibility":"common","status":"resolved","closed_by":["c"]}
"#);
    let options = SliceOptions {
        limit: Some(2),
        ..Default::default()
    };
    let result = run_slice(&maps, Slice::WhatKnows, Some("c"), &options).unwrap();
    assert_eq!(result.order, ["c", "a"]);
    let diagram = MermaidOptions {
        center_id: Some("c".into()),
        hops: 1,
        ..Default::default()
    };
    assert!(to_mermaid(&maps, &ProjectionKey::author(), &diagram)
        .unwrap()
        .contains("Where?"));
}

#[test]
fn same_time_deliveries_use_sequence_before_id() {
    let maps = kb(r#"
:: c [Char committed] {"name":"C"}
:: f [Fact committed] {"text":"Rain","visibility":"common"}
delivery(c, sensory_clue) ^a [committed] {"summary":"last","fact_id":"f","seq":2}
delivery(c, sensory_clue) ^b [committed] {"summary":"first","fact_id":"f","seq":1}
"#);
    let options = SliceOptions {
        limit: Some(2),
        ..Default::default()
    };
    let result = run_slice(&maps, Slice::WhatKnows, Some("c"), &options).unwrap();
    assert_eq!(result.order, ["c", "^a"]);
}

#[test]
fn private_edges_and_locationless_meetings_do_not_leak_in_pov() {
    let base = r#"
:: a [Char committed] {"name":"Ann"}
:: b [Char committed] {"name":"Bo"}
:: hall [Place committed] {"name":"Hall"}
:: e:call [Event committed] {"summary":"Ann and Bo speak","actors":["a","b"],"t_page":1,"t_story":1}
a -located_at-> hall ^a_at [committed] {"valid_from_page":1,"valid_from_story":1}
"#;
    let hidden = format!(
        "{base}\n\
:: vault [Place committed] {{\"name\":\"Secret Vault\"}}\n\
:: hideout [Place committed] {{\"name\":\"Bo's Hideout\"}}\n\
:: dagger [Object committed] {{\"name\":\"Dagger\"}}\n\
hall -connected_to-> vault ^secret_door [committed] {{\"valid_from_page\":1,\"valid_from_story\":1,\"props\":{{\"public\":false}}}}\n\
b -located_at-> hall ^hides_here [committed] {{\"valid_from_page\":1,\"valid_from_story\":1,\"props\":{{\"public\":false}}}}\n\
b -located_at-> hideout ^hides_away [committed] {{\"valid_from_page\":1,\"valid_from_story\":1}}\n\
b -holds-> dagger ^secret_hold [committed] {{\"valid_from_page\":1,\"valid_from_story\":1,\"props\":{{\"public\":false}}}}\n"
    );
    let key = at_story(1, at_page(1, ProjectionKey::pov("a")));
    assert_same(&hidden, &transcript(&kb(base), &key), &key, "private edges");

    // A covert located_at must not vouch for another character's non-private holds edge.
    let base_room = r#"
:: a [Char committed] {"name":"Ann"}
:: hall [Place committed] {"name":"Hall"}
a -located_at-> hall ^a_at [committed] {"valid_from_page":1,"valid_from_story":1}
"#;
    let covert_in_room = format!(
        "{base_room}\n\
:: b [Char committed] {{\"name\":\"Bo\"}}\n\
:: knife [Object committed] {{\"name\":\"Knife\"}}\n\
b -located_at-> hall ^rafters [committed] {{\"valid_from_page\":1,\"valid_from_story\":1,\"props\":{{\"public\":false}}}}\n\
b -holds-> knife ^carries [committed] {{\"valid_from_page\":1,\"valid_from_story\":1}}\n"
    );
    assert_same(
        &covert_in_room,
        &transcript(&kb(base_room), &key),
        &key,
        "covert located_at -> holds",
    );
}

#[test]
fn hidden_replacement_after_own_move_does_not_erase_visible_record() {
    let base = r#"
:: a [Char committed] {"name":"Ann"}
:: b [Char committed] {"name":"Bo"}
:: hall [Place committed] {"name":"Hall"}
:: den [Place committed] {"name":"Den"}
:: pier [Place committed] {"name":"Pier"}
a -located_at-> hall ^a1 [committed] {"valid_from_story":1,"valid_from_page":1}
a -located_at-> den ^a2 [committed] {"valid_from_story":2,"valid_from_page":2,"supersedes":"^a1"}
b -located_at-> pier ^b0 [committed] {"valid_from_story":1,"valid_from_page":1,"props":{"public":true}}
"#;
    let with_hidden = format!(
        "{base}\nb -located_at-> hall ^b1 [committed] {{\"valid_from_story\":2,\"valid_from_page\":2,\"supersedes\":\"^b0\"}}\n"
    );
    let key = at_story(2, at_page(2, ProjectionKey::pov("a")));
    assert_same(
        &with_hidden,
        &transcript(&kb(base), &key),
        &key,
        "chained supersedes",
    );
    assert!(view(&with_hidden, &key).get("^b0").is_some());
}

#[test]
fn superseded_telling_cannot_be_entered_via_inside() {
    let maps = kb(r#"
:: bo [Char committed] {"name":"Bo"}
:: hero [Char committed] {"name":"Hero","frame_id":"e:old"}
:: e:old [Event committed] {"summary":"Old tale","teller":"bo","t_page":1,"t_story":1}
:: e:new [Event committed] {"summary":"New tale","teller":"bo","t_page":5,"t_story":5,"supersedes":"e:old"}
:: e:beat [Event committed] {"summary":"Hero wins","frame_id":"e:old","actors":["hero"],"t_page":1,"t_story":1}
"#);
    let at = |page| ProjectionKey {
        inside: Some("e:old".into()),
        ..at_page(page, ProjectionKey::pov("hero"))
    };
    // Before e:new appears on page 5, e:old is still enterable.
    assert!(project_snapshot(&maps, &at(2)).is_ok());
    // Once e:new replaces e:old on page 5, e:old fails identically to a missing tale.
    assert_eq!(
        project_snapshot(&maps, &at(5)),
        Err(ProjectionError::NotFoundOrHidden)
    );
}

#[test]
fn flashback_overlap_uses_story_time() {
    let story = r#"
:: ann [Char committed] {"name":"Ann"}
:: bo [Char committed] {"name":"Bo"}
:: hall [Place committed] {"name":"Hall"}
ann -located_at-> hall ^a [committed] {"valid_from_story":1,"valid_from_page":1,"valid_until_page":2}
bo -located_at-> hall ^b [committed] {"valid_from_story":1,"valid_from_page":5}
"#;
    // Without a page cutoff, both were in the hall at story time 1 even though told on separate pages.
    let ann = view(story, &ProjectionKey::pov("ann"));
    assert!(ann.get("^b").is_some());
}

#[test]
fn a_listener_learns_what_anyone_in_the_tale_would_have_seen() {
    let story = |extra: &str| {
        format!(
            r#"
:: ann [Char committed] {{"name":"Ann"}}
:: bo [Char committed] {{"name":"Bo"}}
:: cy [Char committed] {{"name":"Cy"}}
:: port [Place committed] {{"name":"Port"}}
:: ring [Object committed] {{"name":"Ring"}}
:: letter [Event committed] {{"summary":"Ann reads Bo's letter","teller":"bo","observers":["ann"],"t_page":3,"t_story":6}}
:: quarrel [Event committed] {{"summary":"Cy quarrels with Bo","frame_id":"letter","actors":["cy","bo"],"t_page":3,"t_story":1}}
:: fled [Event committed] {{"summary":"Cy boards the ship","frame_id":"letter","actors":["cy"],"location_id":"port","t_page":3,"t_story":2}}
cy -located_at-> port ^at_port [committed] {{"frame_id":"letter","valid_from_page":3}}
cy -holds-> ring ^has_ring [committed] {{"frame_id":"letter","valid_from_page":3}}
{extra}"#
        )
    };
    let inner = |public: &str| {
        story(&format!(
            r#"cy -relates_to-> bo ^envies [committed] {{"frame_id":"letter","valid_from_page":3,"props":{{"frame":"envies him","public":{public}}}}}
cy -located_at-> port ^lurks [committed] {{"frame_id":"letter","valid_from_page":3,"props":{{"public":{public}}}}}
fled -caused_by-> quarrel ^why [committed] {{"frame_id":"letter","valid_from_page":3,"props":{{"public":{public}}}}}"#
        ))
    };
    let key = at_story(6, at_page(3, ProjectionKey::pov("ann")));
    let plain = transcript(&kb(&story("")), &key);
    assert_same(&inner("false"), &plain, &key, "what a teller keeps back");

    let unmarked = inner("true")
        .replace(r#","public":true"#, "")
        .replace(r#"{"public":true}"#, "{}");
    let unmarked = project_snapshot(&kb(&unmarked), &key).unwrap();
    for id in ["^envies", "^why"] {
        assert!(!unmarked.records.contains_key(id), "guessed {id}");
    }
    let heard = project_snapshot(&kb(&inner("true")), &key).unwrap();
    for id in ["^at_port", "^has_ring", "^lurks", "^envies", "^why"] {
        assert!(heard.records.contains_key(id), "missing {id}");
    }
}

#[test]
fn a_slice_returns_a_whole_book_unless_limited() {
    let outline: String = (1..=40)
        .map(|n| {
            format!(
                ":: part:p{n} [Part committed] {{\"summary\":\"Chapter {n}\",\"from_page\":{n}}}\n"
            )
        })
        .collect();
    let maps = kb(&outline);
    let all = run_slice(&maps, Slice::Shape, None, &SliceOptions::default()).unwrap();
    assert_eq!((all.order.len(), all.truncated), (40, false));
    let few = SliceOptions {
        limit: Some(30),
        ..Default::default()
    };
    let few = run_slice(&maps, Slice::Shape, None, &few).unwrap();
    assert_eq!((few.order.len(), few.truncated), (30, true));
}

#[test]
fn a_character_has_always_had_a_tie_with_no_date() {
    let maps = kb(r#"
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: c:cy [Char committed] {"name":"Cy"}
:: g:guild [Group committed] {"name":"Guild"}
c:ann -relates_to-> c:bo ^sister [committed] {}
c:ann -member_of-> g:guild ^joined [committed] {"valid_from_story":10}
c:ann -relates_to-> c:cy ^later [committed] {"valid_from_page":9}
c:bo -relates_to-> c:cy ^private [committed] {}
"#);
    let ties = |key: &ProjectionKey| -> Vec<String> {
        let view = project_snapshot(&maps, key).unwrap();
        view.edges().map(|(r, _)| r.id.clone()).collect()
    };
    let ann = ProjectionKey {
        pov_char_id: Some("c:ann".into()),
        as_of_page: Some(5),
        ..ProjectionKey::new(ProjectionMode::Pov)
    };
    let at = |story| ProjectionKey {
        as_of_story: Some(story),
        ..ann.clone()
    };
    assert_eq!(ties(&ann), ["^sister"]);
    assert_eq!(ties(&at(9)), ["^sister"]);
    assert_eq!(ties(&at(10)), ["^joined", "^sister"]);

    // A reader learns of a tie only from the page.
    let reader = ProjectionKey {
        as_of_page: Some(5),
        ..ProjectionKey::new(ProjectionMode::Reader)
    };
    assert!(ties(&reader).is_empty());
}

#[test]
fn a_loose_date_shows_no_one_what_they_did_not_see() {
    // Whether Bo's unseen departure has a story date must not change what Ann is told.
    let story = |date: &str| {
        kb(&format!(
            r#"
:: c:ann [Char committed] {{"name":"Ann"}}
:: c:bo [Char committed] {{"name":"Bo"}}
:: p:pool [Place committed] {{"name":"Pool"}}
:: p:quay [Place committed] {{"name":"Quay"}}
c:bo -located_at-> p:pool ^there [committed] {{}}
p:pool -connected_to-> p:quay ^gate [committed] {{"valid_from_story":50}}
:: e:leave [Event committed] {{"summary":"Bo leaves","actors":["c:bo"],"location_id":"p:quay","t_page":2{date}}}
:: e:swim [Event committed] {{"summary":"Ann swims","actors":["c:ann"],"location_id":"p:pool","t_page":3}}
"#
        ))
    };
    let ann = ProjectionKey {
        pov_char_id: Some("c:ann".into()),
        as_of_page: Some(3),
        ..ProjectionKey::new(ProjectionMode::Pov)
    };
    let seen = |date| {
        let view = project_snapshot(&story(date), &ann).unwrap();
        view.records.keys().cloned().collect::<Vec<_>>()
    };
    assert_eq!(seen(""), ["c:ann", "e:swim", "p:pool"]);
    assert_eq!(seen(r#","t_story":2"#), seen(""));
}
