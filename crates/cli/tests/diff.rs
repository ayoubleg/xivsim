//! The diff tool must be trustworthy before anything else (05 §4): zero difference on identical journals, and each
//! hand-made mutation detected at the right line and in the right category.

use serde_json::{json, Value};
use xivsim_cli::diff::{diff_texts, DiffOptions, IgnoreRule, Report};

/// A small journal in the oracle format: 3 entities (2 players, 1 NPC), 40 frames, events at known frames.
fn synthetic() -> Vec<String> {
    let mut l: Vec<String> = Vec::new();
    l.push(json!({"type":"header","schema":2,"game_phase":1,"mode":"mechanic","mechanic":{"index":3,"name":"Protean 1","end":76.0},
        "start":{"index":3,"name":"Protean 1","t":63.0},"seed":1,"choices":[{"key":"p1_tornado1","value":5,"option":"SW","forced":true}],
        "strat":"LPDU"}).to_string());
    for f in 0..40i64 {
        let t = 63.0 + f as f64 / 60.0;
        let t = (t * 10000.0).round() / 10000.0;
        match f {
            0 => {
                l.push(json!({"type":"event","f":0,"t":63.0,"pt":63.0,"ev":"npc_spawned","id":"2C49#0","oid":11337,"name":"Liquid Rage","name_id":0,"hitbox":4.0,"visible":true,"targetable":true,"x":110.6,"z":110.6,"y":0.0,"face":315.0}).to_string());
            }
            5 => {
                l.push(json!({"type":"event","f":5,"t":t,"pt":t,"ev":"cast_started","src":"2C49#0","aid":18466,"cast":2.5,"tgt":null}).to_string());
                l.push(json!({"type":"event","f":5,"t":t,"pt":t,"ev":"status_added","tgt":"t1","sid":1234,"dur":10.0,"src":"2C49#0"}).to_string());
            }
            10 => {
                l.push(json!({"type":"event","f":10,"t":t,"pt":t,"ev":"action_effect","src":"2C49#0","aid":18467,"targets":["t1","h1"],"pos":[100.0,100.0]}).to_string());
            }
            20 => {
                l.push(json!({"type":"event","f":20,"t":t,"pt":t,"ev":"fail","text":"Hit by Protean"}).to_string());
            }
            30 => {
                l.push(json!({"type":"event","f":30,"t":t,"pt":t,"ev":"npc_removed","id":"2C49#0"}).to_string());
            }
            _ => {}
        }
        let x1 = 100.0 + f as f64 * 0.05;
        let st = if f >= 5 { json!([{"sid":1234,"name":"Fire","stacks":1,"rem":10,"tick_left":0.5}]) } else { json!([]) };
        l.push(json!({"type":"tick","f":f,"t":t,"pt":t,"phase":1,"ents":[
            {"id":"t1","x":(x1*10000.0f64).round()/10000.0,"z":97.0,"y":0.0,"face":180.0,"alive":true,"speed":6.2174,"st":st},
            {"id":"h1","x":98.0,"z":103.0,"y":0.0,"face":90.0,"alive":true,"speed":6.2174,"st":[]},
            {"id":"2C49#0","x":110.6,"z":110.6,"y":0.0,"face":315.0,"alive":true,"visible":true,"targetable":true,"st":[{"sid":99,"dur":5.0,"since":0.0,"param":2}]}
        ]}).to_string());
    }
    l.push(json!({"type":"verdict","f":40,"t":63.6667,"pt":63.6667,"ended":true,"reason":"end","clean":false,"fail_count":1,"fails_listed":1,"dead":[],"dt_min":0.0167,"dt_max":0.0167}).to_string());
    l
}

fn join(l: &[String]) -> String {
    l.join("\n") + "\n"
}

fn run(a: &[String], b: &[String]) -> Report {
    diff_texts(&join(a), &join(b), &DiffOptions::default()).unwrap()
}

#[test]
fn native_diffs_detect_script_errors_and_missing_choices_in_either_direction() {
    let mut before = synthetic();
    let mut after = before.clone();
    edit(&mut before, 0, |h| h["godot"] = json!("xivsim"));
    edit(&mut after, 0, |h| h["engine"] = json!("xivsim"));
    assert!(run(&before, &after).divergences.is_empty());
    after.insert(1, json!({"type":"event","f":0,"t":63.0,"pt":63.0,"ev":"script_error","text":"failed"}).to_string());
    for r in [run(&before, &after), run(&after, &before)] {
        assert!(r.divergences.iter().any(|d| d.ev.as_deref() == Some("script_error")));
    }
    edit(&mut after, 0, |h| h["choices"] = json!([]));
    for r in [run(&before, &after), run(&after, &before)] {
        assert_eq!(r.status, "config_mismatch");
    }
}

/// Index of the first line matching `pred`.
fn find(l: &[String], pred: impl Fn(&Value) -> bool) -> usize {
    l.iter().position(|s| pred(&serde_json::from_str::<Value>(s).unwrap())).expect("line")
}

fn edit(l: &mut [String], i: usize, f: impl FnOnce(&mut Value)) {
    let mut v: Value = serde_json::from_str(&l[i]).unwrap();
    f(&mut v);
    l[i] = v.to_string();
}

fn tick_line(l: &[String], f: i64) -> usize {
    find(l, |v| v["type"] == "tick" && v["f"] == f)
}

#[test]
fn identical_synthetic_journals_have_zero_difference() {
    let a = synthetic();
    let r = run(&a, &a.clone());
    assert_eq!(r.status, "identical", "{:#?}", r.divergences);
    assert_eq!(r.total(), 0);
    assert_eq!(r.frames_compared, 40);
    assert_eq!(r.ticks_compared, 40);
}

#[test]
fn position_beyond_tolerance_is_detected_at_the_right_line() {
    let a = synthetic();
    let mut b = a.clone();
    let i = tick_line(&b, 17);
    edit(&mut b, i, |v| v["ents"][1]["x"] = json!(98.01));
    let r = run(&a, &b);
    assert_eq!(r.status, "DIFF");
    assert_eq!(r.counts["position"], 1);
    let d = r.first("position").unwrap();
    assert_eq!((d.f, d.line_b, d.line_a), (17, Some(i + 1), Some(i + 1)));
    assert_eq!(d.id.as_deref(), Some("h1"));
    assert_eq!(d.diffs[0].field, "x");
    assert!((d.diffs[0].delta.unwrap() - 0.01).abs() < 1e-9);
    let e = &r.entities["h1"];
    assert_eq!(e.max_pos_f, 17);
    assert_eq!(e.frames_out, 1);
}

#[test]
fn position_inside_tolerance_is_within_tol_not_identical() {
    let a = synthetic();
    let mut b = a.clone();
    let i = tick_line(&b, 3);
    edit(&mut b, i, |v| v["ents"][1]["x"] = json!(98.0015));
    let r = run(&a, &b);
    assert_eq!(r.status, "within_tol", "{:#?}", r.divergences);
    assert_eq!(r.total(), 0);
    assert!(r.max_pos_diff > 0.001);
    // the same gap with a tighter tolerance is a divergence
    let opt = DiffOptions { pos_tol: 0.001, ..Default::default() };
    assert_eq!(diff_texts(&join(&a), &join(&b), &opt).unwrap().status, "DIFF");
}

#[test]
fn height_has_its_own_tolerance_and_can_be_switched_off() {
    let a = synthetic();
    let mut b = a.clone();
    let i = tick_line(&b, 8);
    edit(&mut b, i, |v| v["ents"][0]["y"] = json!(0.2));
    let r = run(&a, &b);
    assert_eq!(r.counts["height"], 1);
    assert_eq!(r.first("height").unwrap().f, 8);
    let opt = DiffOptions { y_tol: None, ..Default::default() };
    assert_eq!(diff_texts(&join(&a), &join(&b), &opt).unwrap().status, "identical");
    edit(&mut b, i, |v| v["ents"][0]["y"] = json!(0.04));
    assert_eq!(run(&a, &b).status, "within_tol");
}

#[test]
fn facing_uses_the_angular_distance() {
    let a = synthetic();
    let mut b = a.clone();
    let i = tick_line(&b, 9);
    // 180 vs 179.7: inside 0.5 deg; 359.9 vs 0.2 would also be inside (wrap-around)
    edit(&mut b, i, |v| v["ents"][0]["face"] = json!(179.7));
    assert_eq!(run(&a, &b).status, "within_tol");
    edit(&mut b, i, |v| v["ents"][0]["face"] = json!(181.0));
    let r = run(&a, &b);
    assert_eq!(r.counts["facing"], 1);
    assert!((r.first("facing").unwrap().diffs[0].delta.unwrap() - 1.0).abs() < 1e-9);
    // wrap-around
    let mut a2 = a.clone();
    let mut b2 = a.clone();
    edit(&mut a2, i, |v| v["ents"][0]["face"] = json!(359.9));
    edit(&mut b2, i, |v| v["ents"][0]["face"] = json!(0.2));
    assert_eq!(run(&a2, &b2).status, "within_tol");
}

#[test]
fn changed_event_field_is_reported_on_its_line() {
    let a = synthetic();
    let mut b = a.clone();
    let i = find(&b, |v| v["ev"] == "cast_started");
    edit(&mut b, i, |v| v["aid"] = json!(18999));
    let r = run(&a, &b);
    assert_eq!(r.counts["event"], 1);
    let d = r.first("event").unwrap();
    assert_eq!((d.kind, d.f, d.line_a, d.line_b), ("changed", 5, Some(i + 1), Some(i + 1)));
    assert_eq!(d.diffs.len(), 1);
    assert_eq!(d.diffs[0].field, "aid");
    // a cast time off by 0.001 is a real divergence (tolerance 1e-4)
    let mut c = a.clone();
    edit(&mut c, i, |v| v["cast"] = json!(2.501));
    assert_eq!(run(&a, &c).counts["event"], 1);
    edit(&mut c, i, |v| v["cast"] = json!(2.50005));
    assert_eq!(run(&a, &c).status, "within_tol");
}

#[test]
fn missing_and_extra_events() {
    let a = synthetic();
    let mut b = a.clone();
    let i = find(&b, |v| v["ev"] == "fail");
    let removed = b.remove(i);
    let r = run(&a, &b);
    assert_eq!(r.counts["event"], 1);
    let d = r.first("event").unwrap();
    assert_eq!((d.kind, d.f, d.ev.as_deref()), ("only_a", 20, Some("fail")));
    assert_eq!(d.line_a, Some(i + 1));
    assert!(d.line_b.is_none());
    // the other way round
    let r = run(&b, &a);
    assert_eq!(r.first("event").unwrap().kind, "only_b");
    let _ = removed;
}

#[test]
fn event_moved_to_another_frame_is_a_timing_divergence_with_the_shift() {
    let a = synthetic();
    let mut b = a.clone();
    let i = find(&b, |v| v["ev"] == "action_effect");
    // the event is emitted 2 frames later in B (line moved after the sample of frame 11, f field changed)
    let line = b.remove(i);
    let mut v: Value = serde_json::from_str(&line).unwrap();
    v["f"] = json!(12);
    let j = tick_line(&b, 11) + 1;
    b.insert(j, v.to_string());
    let r = run(&a, &b);
    assert_eq!(r.counts.get("event"), None, "{:#?}", r.divergences);
    assert_eq!(r.counts["timing"], 1);
    let d = r.first("timing").unwrap();
    assert_eq!((d.kind, d.shift_frames), ("shifted", Some(2)));
}

#[test]
fn reordered_events_in_one_frame() {
    let a = synthetic();
    let mut b = a.clone();
    let i = find(&b, |v| v["ev"] == "cast_started");
    b.swap(i, i + 1);
    let r = run(&a, &b);
    assert_eq!(r.status, "DIFF");
    let d = r.first("timing").unwrap();
    assert_eq!((d.kind, d.shift_frames), ("reordered", Some(0)));
}

#[test]
fn status_fields_are_compared_exactly_except_tick_left() {
    let a = synthetic();
    let mut b = a.clone();
    let i = tick_line(&b, 12);
    edit(&mut b, i, |v| v["ents"][0]["st"][0]["rem"] = json!(9));
    let r = run(&a, &b);
    assert_eq!(r.counts["status"], 1);
    assert_eq!(r.first("status").unwrap().diffs[0].field, "st[0].rem");
    let mut c = a.clone();
    edit(&mut c, i, |v| v["ents"][0]["st"][0]["tick_left"] = json!(0.51));
    assert_eq!(run(&a, &c).status, "within_tol");
    edit(&mut c, i, |v| v["ents"][0]["st"][0]["tick_left"] = json!(0.6));
    assert_eq!(run(&a, &c).counts["status"], 1);
    // a missing status entry
    let mut d = a.clone();
    edit(&mut d, i, |v| v["ents"][0]["st"] = json!([]));
    let r = run(&a, &d);
    assert_eq!(r.first("status").unwrap().diffs[0].field, "st.len");
}

#[test]
fn npc_status_dur_and_param() {
    let a = synthetic();
    let mut b = a.clone();
    let i = tick_line(&b, 2);
    edit(&mut b, i, |v| v["ents"][2]["st"][0]["param"] = json!(3));
    assert_eq!(run(&a, &b).first("status").unwrap().diffs[0].field, "st[0].param");
    let mut c = a.clone();
    edit(&mut c, i, |v| v["ents"][2]["st"][0]["dur"] = json!(5.0001));
    assert_eq!(run(&a, &c).status, "within_tol");
    edit(&mut c, i, |v| v["ents"][2]["st"][0]["dur"] = json!(5.01));
    assert_eq!(run(&a, &c).counts["status"], 1);
}

#[test]
fn flags_alive_visible_targetable_speed() {
    let a = synthetic();
    for (idx, key, val) in [(0usize, "alive", json!(false)), (2, "visible", json!(false)), (2, "targetable", json!(false)), (0, "speed", json!(7.0))] {
        let mut b = a.clone();
        let i = tick_line(&b, 6);
        edit(&mut b, i, |v| v["ents"][idx][key] = val.clone());
        let r = run(&a, &b);
        assert_eq!(r.counts["flags"], 1, "{key}");
        assert_eq!(r.first("flags").unwrap().diffs[0].field, key);
    }
    let mut b = a.clone();
    let i = tick_line(&b, 6);
    edit(&mut b, i, |v| v["ents"][0]["speed"] = json!(6.2179));
    assert_eq!(run(&a, &b).status, "within_tol");
}

#[test]
fn null_against_a_number_is_a_divergence() {
    let a = synthetic();
    let mut b = a.clone();
    let i = tick_line(&b, 6);
    edit(&mut b, i, |v| v["ents"][0]["face"] = Value::Null);
    assert_eq!(run(&a, &b).counts["facing"], 1);
}

#[test]
fn entity_appearing_or_disappearing() {
    let a = synthetic();
    let mut b = a.clone();
    let i = tick_line(&b, 31);
    edit(&mut b, i, |v| {
        v["ents"].as_array_mut().unwrap().pop();
    });
    let r = run(&a, &b);
    let d = r.first("entity").unwrap();
    assert_eq!((d.kind, d.f, d.id.as_deref()), ("only_a", 31, Some("2C49#0")));
}

#[test]
fn missing_sample_line() {
    let a = synthetic();
    let mut b = a.clone();
    let i = tick_line(&b, 22);
    b.remove(i);
    let r = run(&a, &b);
    let d = r.first("entity").unwrap();
    assert_eq!((d.kind, d.f), ("only_a", 22));
}

#[test]
fn verdict_fields() {
    let a = synthetic();
    let n = a.len() - 1;
    for (k, v) in [("fail_count", json!(2)), ("clean", json!(true)), ("ended", json!(false)), ("reason", json!("timeout")), ("fails_listed", json!(0)), ("dead", json!(["t1"]))] {
        let mut b = a.clone();
        edit(&mut b, n, |x| x[k] = v.clone());
        let r = run(&a, &b);
        assert_eq!(r.counts["verdict"], 1, "{k}");
        assert_eq!(r.first("verdict").unwrap().diffs[0].field, k);
        assert_eq!(r.first("verdict").unwrap().line_a, Some(n + 1));
    }
    // dt_min / dt_max are ignored
    let mut b = a.clone();
    edit(&mut b, n, |x| x["dt_max"] = json!(0.5));
    assert_eq!(run(&a, &b).status, "identical");
    // a truncated journal has no verdict
    let mut c = a.clone();
    c.pop();
    assert_eq!(run(&a, &c).first("verdict").unwrap().kind, "only_a");
}

#[test]
fn header_mismatch_stops_the_comparison() {
    let a = synthetic();
    for (k, v) in [("mode", json!("phase")), ("game_phase", json!(2))] {
        let mut b = a.clone();
        edit(&mut b, 0, |x| x[k] = v.clone());
        let r = run(&a, &b);
        assert_eq!(r.status, "config_mismatch", "{k}");
        assert_eq!(r.frames_compared, 0);
    }
    let mut b = a.clone();
    edit(&mut b, 0, |x| x["mechanic"]["index"] = json!(4));
    assert_eq!(run(&a, &b).first("header").unwrap().diffs[0].field, "mechanic.index");
    let mut b = a.clone();
    edit(&mut b, 0, |x| x["start"]["index"] = json!(0));
    assert_eq!(run(&a, &b).first("header").unwrap().diffs[0].field, "start.index");
    let mut b = a.clone();
    edit(&mut b, 0, |x| x["choices"][0]["value"] = json!(1));
    assert_eq!(run(&a, &b).first("header").unwrap().diffs[0].field, "choices.p1_tornado1");
    // fields outside the comparison are free: seed, git commit, option labels
    let mut b = a.clone();
    edit(&mut b, 0, |x| {
        x["seed"] = json!(99);
        x["choices"][0]["option"] = json!("other");
    });
    assert_eq!(run(&a, &b).status, "identical");
    // and the check can be disabled
    let mut b = a.clone();
    edit(&mut b, 0, |x| x["game_phase"] = json!(2));
    let opt = DiffOptions { check_header: false, ..Default::default() };
    assert_eq!(diff_texts(&join(&a), &join(&b), &opt).unwrap().status, "identical");
}

#[test]
fn ignored_events_and_declared_divergences() {
    let a = synthetic();
    let mut b = a.clone();
    // always-ignored events exist on one side only
    let i = find(&b, |v| v["ev"] == "fail");
    b.insert(i, json!({"type":"event","f":20,"t":63.3333,"pt":63.3333,"ev":"status_expired","tgt":"t1","sid":1234}).to_string());
    b.insert(i, json!({"type":"event","f":20,"t":63.3333,"pt":63.3333,"ev":"silent_fail","text":"x"}).to_string());
    let r = run(&a, &b);
    assert_eq!(r.status, "identical");
    assert_eq!(r.ignored["status_expired"], 1);
    // an event removed on one side and listed with --ignore
    let mut c = a.clone();
    let k = find(&c, |v| v["ev"] == "npc_removed");
    c.remove(k);
    assert_eq!(run(&a, &c).status, "DIFF");
    let mut opt = DiffOptions::default();
    opt.ignore.push(IgnoreRule::parse_cli("npc_removed@1").unwrap());
    let r = diff_texts(&join(&a), &join(&c), &opt).unwrap();
    assert_eq!(r.status, "identical");
    // the phase filter: game phase 2 does not match the journal (phase 1)
    let mut opt = DiffOptions::default();
    opt.ignore.push(IgnoreRule::parse_cli("npc_removed@2").unwrap());
    assert_eq!(diff_texts(&join(&a), &join(&c), &opt).unwrap().status, "DIFF");
    // declared divergence without approval is applied and flagged
    let rules = xivsim_cli::diff::parse_divergences(
        "[[ignore]]\nevent = \"npc_removed\"\ngame_phase = 1\nreason = \"test\"\napproved_by = \"\"\n",
    )
    .unwrap();
    let opt = DiffOptions { ignore: rules, ..Default::default() };
    let r = diff_texts(&join(&a), &join(&c), &opt).unwrap();
    assert_eq!(r.status, "identical");
    assert_eq!(r.unapproved.len(), 1);
    let rules = xivsim_cli::diff::parse_divergences(
        "[[ignore]]\nevent = \"npc_removed\"\ngame_phase = 1\nreason = \"test\"\napproved_by = \"me\"\n",
    )
    .unwrap();
    let opt = DiffOptions { ignore: rules, ..Default::default() };
    assert!(diff_texts(&join(&a), &join(&c), &opt).unwrap().unapproved.is_empty());
}

#[test]
fn approved_exception_covers_only_its_scope() {
    // [[exception]] (user rulings 2026-12-02): a DIFF becomes approved_divergence only when every divergence is inside
    // the scope; anything outside (another field, entity, frame, a larger gap, no approval) keeps it DIFF.
    let a = synthetic();
    let mut b = a.clone();
    for f in 10..15 {
        let i = tick_line(&b, f);
        edit(&mut b, i, |v| v["ents"][1]["face"] = json!(120.0));
    }
    let exc = |extra: &str, approved: &str| {
        let text = format!(
            "[[exception]]\nid = \"T\"\njournals = [\"B\"]\ncategories = [\"facing\"]\nentities = [\"h1\"]\nfields = [\"face\"]\n{extra}\nreason = \"test\"\napproved_by = \"{approved}\"\n"
        );
        DiffOptions { exceptions: xivsim_cli::diff::parse_exceptions(&text).unwrap(), ..Default::default() }
    };
    let r = diff_texts(&join(&a), &join(&b), &exc("frames = [10, 14]\nmax_delta = 40.0", "me")).unwrap();
    assert_eq!(r.status, "approved_divergence", "{:#?}", r.divergences);
    assert!(r.is_identical());
    assert_eq!((r.approved.clone(), r.uncovered), (vec!["T".to_string()], 0));
    // not approved: not applied
    assert_eq!(diff_texts(&join(&a), &join(&b), &exc("frames = [10, 14]", "")).unwrap().status, "DIFF");
    // one frame outside the window, a gap above the bound, another entity
    assert_eq!(diff_texts(&join(&a), &join(&b), &exc("frames = [10, 13]", "me")).unwrap().status, "DIFF");
    assert_eq!(diff_texts(&join(&a), &join(&b), &exc("max_delta = 20.0", "me")).unwrap().status, "DIFF");
    let other = DiffOptions {
        exceptions: xivsim_cli::diff::parse_exceptions(
            "[[exception]]\nid = \"T\"\njournals = [\"B\"]\ncategories = [\"facing\"]\nentities = [\"t1\"]\napproved_by = \"me\"\n",
        )
        .unwrap(),
        ..Default::default()
    };
    assert_eq!(diff_texts(&join(&a), &join(&b), &other).unwrap().status, "DIFF");
    // a new divergence of another kind in the same journal keeps it DIFF
    let mut c = b.clone();
    let i = tick_line(&c, 12);
    edit(&mut c, i, |v| v["ents"][1]["x"] = json!(98.5));
    let r = diff_texts(&join(&a), &join(&c), &exc("frames = [10, 14]", "me")).unwrap();
    assert_eq!((r.status.as_str(), r.uncovered), ("DIFF", 1));
    // another journal: not applied
    let mut o = exc("", "me");
    o.exceptions[0].journals = vec!["oracle/p1/x".into()];
    assert_eq!(diff_texts(&join(&a), &join(&b), &o).unwrap().status, "DIFF");
}

#[test]
fn approved_additions_are_stripped_and_nothing_else() {
    // R7: the statuses / action lines of the player actions (strip_sids, strip_aids) are approved additions; another
    // status or another action stays a divergence.
    let a = synthetic();
    let mut ours = a.clone();
    let i = tick_line(&ours, 12);
    ours.insert(i, json!({"type":"event","f":12,"t":63.2,"pt":63.2,"ev":"action_effect","src":"t1","aid":7548,"targets":["t1"],"pos":[100.0,97.0]}).to_string());
    ours.insert(i + 1, json!({"type":"event","f":12,"t":63.2,"pt":63.2,"ev":"status_added","tgt":"t1","sid":1209,"dur":6.0,"src":null}).to_string());
    for f in 12..20 {
        let k = tick_line(&ours, f);
        edit(&mut ours, k, |v| v["ents"][1]["st"] = json!([{"sid":1209,"name":"arms_length","stacks":0,"rem":6,"tick_left":0.5}]));
    }
    let text = "[[exception]]\nid = \"R7\"\njournals = [\"B\"]\ncategories = []\nstrip_sids = [1209]\nstrip_aids = [7548]\napproved_by = \"me\"\n";
    let opt = DiffOptions { exceptions: xivsim_cli::diff::parse_exceptions(text).unwrap(), ..Default::default() };
    let r = diff_texts(&join(&ours), &join(&a), &opt).unwrap();
    assert_eq!(r.status, "approved_divergence", "{:#?}", r.divergences);
    assert_eq!(r.ignored["approved:status_added"], 1);
    // another sid in the samples: DIFF
    let mut other = ours.clone();
    let k = tick_line(&other, 25);
    edit(&mut other, k, |v| v["ents"][1]["st"] = json!([{"sid":50,"name":"sprint","stacks":0,"rem":6,"tick_left":0.5}]));
    assert_eq!(diff_texts(&join(&other), &join(&a), &opt).unwrap().status, "DIFF");
    // without the exception: DIFF
    assert_eq!(diff_texts(&join(&ours), &join(&a), &DiffOptions::default()).unwrap().status, "DIFF");
}

#[test]
fn npc_names_are_ignored_unless_asked() {
    let a = synthetic();
    let mut b = a.clone();
    let i = find(&b, |v| v["ev"] == "npc_spawned");
    edit(&mut b, i, |v| {
        v["name"] = json!("Hand-written name");
        v["name_id"] = json!(1234);
    });
    assert_eq!(run(&a, &b).status, "identical");
    let opt = DiffOptions { compare_names: true, ..Default::default() };
    assert_eq!(diff_texts(&join(&a), &join(&b), &opt).unwrap().counts["event"], 1);
}

#[test]
fn draw_events_are_compared_by_content_not_by_index() {
    let mut a = synthetic();
    let mut b = synthetic();
    let draw = |i: i64, key: &str, res: i64| json!({"type":"event","f":0,"t":63.0,"pt":63.0,"ev":"rng_draw","i":i,"kind":"choice","key":key,"n":8,"result":res,"source":"forced","via":["choice"],"site":"x"}).to_string();
    a.insert(1, draw(0, "p1_tornado1", 5));
    b.insert(1, draw(1, "p1_tornado1", 5)); // index offset by one: ignored
    assert_eq!(run(&a, &b).status, "identical");
    let mut c = b.clone();
    c[1] = draw(1, "p1_tornado1", 6);
    let r = run(&a, &c);
    assert_eq!(r.counts["draw"], 1);
    assert_eq!(r.first("draw").unwrap().diffs[0].field, "result");
    // config_read reads that do not decide logic are not compared
    let cfg = |logic: bool| json!({"type":"event","f":0,"t":63.0,"pt":63.0,"ev":"config_read","i":0,"kind":"config_read","key":"cam_mode","default":0,"stored":null,"forced":false,"logic":logic}).to_string();
    let mut d = b.clone();
    d.insert(1, cfg(false));
    assert_eq!(run(&a, &d).status, "identical");
    d[1] = cfg(true);
    assert_eq!(run(&a, &d).counts["draw"], 1);
    // a schema 1 journal on one side: draws are not compared at all
    let mut e = b.clone();
    edit(&mut e, 0, |x| x["schema"] = json!(1));
    let r = run(&a, &e);
    assert!(!r.draws_compared);
    assert_eq!(r.status, "identical");
}

#[test]
fn action_effect_target_hint_brackets_the_shape_edge() {
    let a = synthetic();
    let mut b = a.clone();
    let i = find(&b, |v| v["ev"] == "action_effect");
    edit(&mut b, i, |v| v["targets"] = json!(["t1"]));
    let r = run(&a, &b);
    let d = r.first("event").unwrap();
    let h = d.hint.as_ref().expect("hint");
    assert_eq!(h["only_in_a"][0]["id"], "h1");
    assert!(h["only_in_a"][0]["dist_this_frame"].as_f64().unwrap() > 3.0);
    assert!(h["max_dist_of_players_hit_by_both"].is_number());
}

#[test]
fn one_sided_fail_hint_names_the_nearest_players() {
    let a = synthetic();
    let mut b = a.clone();
    let i = find(&b, |v| v["ev"] == "fail");
    b.remove(i);
    let r = run(&a, &b);
    let h = r.first("event").unwrap().hint.as_ref().expect("hint");
    assert_eq!(h["last_effect"]["aid"], 18467);
    assert_eq!(h["nearest_players"].as_array().unwrap().len(), 2);
}

#[test]
fn per_entity_statistics_and_report_caps() {
    let a = synthetic();
    let mut b = a.clone();
    for f in 10..30 {
        let i = tick_line(&b, f);
        edit(&mut b, i, |v| v["ents"][0]["x"] = json!(v["ents"][0]["x"].as_f64().unwrap() + 0.005 * (f - 9) as f64));
    }
    let opt = DiffOptions { max_report: 4, ..Default::default() };
    let r = diff_texts(&join(&a), &join(&b), &opt).unwrap();
    assert_eq!(r.counts["position"], 20);
    assert!(r.divergences.iter().filter(|d| d.category == "position").count() <= 4);
    let e = &r.entities["t1"];
    assert_eq!(e.frames_out, 20);
    assert_eq!(e.max_pos_f, 29);
    assert!((e.max_pos - 0.1).abs() < 1e-9);
    let mut text = Vec::new();
    xivsim_cli::diff::print_report(&r, &mut text, false).unwrap();
    let text = String::from_utf8(text).unwrap();
    assert!(text.contains("DIFF") && text.contains("t1"), "{text}");
}

#[test]
fn unreadable_input_is_an_error() {
    assert!(diff_texts("", "", &DiffOptions::default()).is_err());
    assert!(diff_texts("not json\n", "{}\n", &DiffOptions::default()).is_err());
    let a = synthetic();
    let mut bad = join(&a);
    bad.push_str("{broken\n");
    assert!(diff_texts(&join(&a), &bad, &DiffOptions::default()).is_err());
}

// ---------------------------------------------------------------------------------------------------------------------
// The same on a real oracle journal, when the (git-ignored) oracle folder is present
// ---------------------------------------------------------------------------------------------------------------------

fn oracle_lines() -> Option<Vec<String>> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/p1/m3_protean_1__p1_tornado1-5.jsonl");
    let text = std::fs::read_to_string(p).ok()?;
    Some(text.lines().map(String::from).collect())
}

#[test]
fn oracle_journal_against_itself_and_against_mutated_copies() {
    let Some(a) = oracle_lines() else {
        eprintln!("oracle journal absent: skipped");
        return;
    };
    let r = run(&a, &a);
    assert_eq!(r.status, "identical");
    assert!(r.ticks_compared > 500, "{}", r.ticks_compared);
    // 10 mutations at spread-out lines, each found at that very line
    let ticks: Vec<usize> = (0..a.len()).filter(|i| a[*i].starts_with("{\"type\":\"tick\"")).collect();
    for (n, &i) in ticks.iter().step_by(ticks.len() / 10).take(10).enumerate() {
        let mut b = a.clone();
        let f = serde_json::from_str::<Value>(&b[i]).unwrap()["f"].as_i64().unwrap();
        edit(&mut b, i, |v| v["ents"][n % 8]["z"] = json!(v["ents"][n % 8]["z"].as_f64().unwrap() + 0.05));
        let r = run(&a, &b);
        assert_eq!(r.counts["position"], 1, "mutation {n}");
        let d = r.first("position").unwrap();
        assert_eq!((d.f, d.line_a, d.line_b), (f, Some(i + 1), Some(i + 1)));
        assert_eq!(d.id.as_deref(), Some(["t1", "t2", "h1", "h2", "m1", "m2", "r1", "r2"][n % 8]));
    }
    // every event line deleted in turn (sampled): reported as only_a at its line
    let events: Vec<usize> = (0..a.len()).filter(|i| a[*i].starts_with("{\"type\":\"event\"")).collect();
    for &i in events.iter().step_by((events.len() / 12).max(1)) {
        let ev: Value = serde_json::from_str(&a[i]).unwrap();
        if ["status_expired", "script_error", "silent_fail", "status_replaced", "cast_cleared", "npc_rekeyed", "npc_name_id", "npc_look", "npc_fx", "rng_draw", "config_read"]
            .contains(&ev["ev"].as_str().unwrap())
        {
            continue;
        }
        let mut b = a.clone();
        b.remove(i);
        let r = run(&a, &b);
        let kinds: Vec<_> = r.divergences.iter().map(|d| (d.category, d.kind, d.line_a)).collect();
        assert_eq!(r.counts.get("event"), Some(&1), "{ev} {kinds:?}");
        assert_eq!(r.first("event").unwrap().line_a, Some(i + 1));
        assert_eq!(r.first("event").unwrap().kind, "only_a");
    }
}
