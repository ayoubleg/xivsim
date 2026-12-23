//! The script API of 02 §5 as Rhai natives bound to the `pub fn` primitives of `World`.
//!
//! Numeric parameters accept INT and FLOAT (a literal `3` is an INT in Rhai); every parameter is read through
//! `convert`, so a wrong type gives a message naming the function and the parameter. `[S]` natives (02 §5) are
//! allowed in the strat set; the others call `ctx::mech_only`. Natives that change the world call `ctx::mutating`
//! (refused inside `strat_value`).

use rhai::{Array, Dynamic, Engine, FnPtr, ImmutableString, Map, NativeCallContext, FLOAT, INT};
use xivsim_sim_core::geom::{self, CENTER};
use xivsim_sim_core::rules::{self, AimedHit, TargetRule};
use xivsim_sim_core::world::consts;
use xivsim_sim_core::{
    EntityRef, GameRef, NpcId, ScriptCall, ScriptTarget, Shape, Slot, SpawnOpts, Text, TextArg, Value, Vec2, VulnSpec,
    TankCue, TankOrder, World,
};

use crate::convert::*;
use crate::ctx::{self, mech_mut, mech_only, mutating, with_static, with_world};
use crate::host::Shared;

// ---------------------------------------------------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------------------------------------------------

fn ent(w: &World, who: &Dynamic, what: &str) -> NativeResult<EntityRef> {
    let s = string(who, what)?;
    w.entity(&s).map(Ok).unwrap_or_else(|| err(format!("{what}: unknown entity {s:?} (role key or live NPC key)")))
}

fn npc_id(w: &World, key: &Dynamic, what: &str) -> NativeResult<NpcId> {
    let s = string(key, what)?;
    w.npc_id(&s).map(Ok).unwrap_or_else(|| err(format!("{what}: no live NPC with key {s:?}")))
}

fn sim<T>(r: Result<T, xivsim_sim_core::SimError>) -> NativeResult<T> {
    r.or_else(|e| err(e.to_string()))
}

fn roles_array(slots: &[Slot]) -> Array {
    slots.iter().map(|s| Dynamic::from(ImmutableString::from(s.key()))).collect()
}

fn opt_vec2(v: Option<Vec2>) -> Dynamic {
    v.map(Dynamic::from).unwrap_or(Dynamic::UNIT)
}

/// Map role -> Vec2 as (slot, pos) pairs (move_all / teleport_all, 02 §5.8).
fn positions(m: &Map, what: &str) -> NativeResult<Vec<(Slot, Vec2)>> {
    let mut out = Vec::new();
    for (k, v) in m.iter() {
        let s = Slot::from_key(k).map(Ok).unwrap_or_else(|| err(format!("{what}: key {k:?} is not a role")))?;
        out.push((s, vec2(v, what)?));
    }
    Ok(out)
}

/// The script function `name` must exist in the calling set with `arity` parameters (after, bait_*, slide_to).
fn check_named_fn(s: &Shared, info: ctx::FrameInfo, name: &str, arity: usize, what: &str) -> NativeResult<()> {
    let set = &s.phases[info.phase];
    match set.fns(info.target).get(name) {
        Some(a) if *a == arity => Ok(()),
        Some(a) => err(format!("{what}: function {name} takes {a} parameter(s), {arity} given")),
        None => err(format!("{what}: no function {name} in this script set")),
    }
}

fn values(a: &Array, what: &str) -> NativeResult<Vec<Value>> {
    a.iter().map(|d| from_dyn(d).or_else(|e| err(format!("{what}: {e}")))).collect()
}

fn name_arg(d: &Dynamic, what: &str) -> NativeResult<String> {
    if is_fn_ptr(d) {
        return err(format!("{what} takes a function name; captured values go in the args array"));
    }
    string(d, what)
}

/// Optional tail of `show_*`: [life: number] [color: theme key] [opts: map], each optional, in this order.
fn draw_tail(tail: &[Dynamic], what: &str) -> NativeResult<(f64, String, Option<String>)> {
    let mut life = consts::DEFAULT_LIFE;
    let mut color = consts::DEFAULT_COLOR.to_string();
    let mut standin = None;
    let mut stage = 0;
    for d in tail {
        if stage == 0 && (d.as_float().is_ok() || d.as_int().is_ok()) {
            life = num(d, what)?;
            stage = 1;
        } else if stage <= 1 && d.is_string() {
            color = string(d, what)?;
            stage = 2;
        } else if stage <= 2 && d.is_map() {
            let m = map(d, what)?;
            check_opts(&m, &["standin_of"], what)?;
            standin = opt(&m, "standin_of").map(|v| string(v, what)).transpose()?;
            stage = 3;
        } else {
            return err(format!("{what}: unexpected argument {} (life, color key, options map)", d.type_name()));
        }
    }
    Ok((life, color, standin))
}

fn show(shape: Shape, origin: Vec2, bearing: f64, tail: &[Dynamic], what: &str) -> NativeResult<()> {
    mech_mut(what)?;
    let (life, color, standin) = draw_tail(tail, what)?;
    with_world(|w, _, _, _| {
        w.show(shape, origin, bearing, life, &color, standin);
        Ok(())
    })
}

fn target_rule(m: &Map, what: &str) -> NativeResult<(TargetRule, bool)> {
    check_opts(m, &["closest", "furthest", "roles", "all", "choice", "pool", "count", "include_dead"], what)?;
    // Godot keeps the dead (SEQ:741-742): include_dead defaults to true for translated scripts (01 §12).
    let include_dead = opt(m, "include_dead").map(|v| boolean(v, what)).transpose()?.unwrap_or(true);
    let r = if let Some(n) = opt(m, "closest") {
        TargetRule::Closest { count: uint(n, what)? }
    } else if let Some(n) = opt(m, "furthest") {
        TargetRule::Furthest { count: uint(n, what)? }
    } else if let Some(r) = opt(m, "roles") {
        TargetRule::Roles { slots: slots(r, what)? }
    } else if opt(m, "all").is_some() {
        TargetRule::All
    } else if let Some(k) = opt(m, "choice") {
        let pool = match opt(m, "pool") {
            Some(p) => slots(p, what)?,
            None => Slot::ALL.to_vec(),
        };
        let count = opt(m, "count").map(|c| uint(c, what)).transpose()?.unwrap_or(1);
        TargetRule::Choice { key: string(k, what)?, pool, count }
    } else {
        return err(format!("{what}: rule needs closest, furthest, roles, all or choice"));
    };
    Ok((r, include_dead))
}

/// One strat value of a table as a Rhai value (Vec2, or array of Vec2).
fn table_value(v: &xivsim_pack::TableValue, f: impl Fn(Vec2) -> Vec2) -> Dynamic {
    match v {
        xivsim_pack::TableValue::Point(p) => Dynamic::from(f(*p)),
        xivsim_pack::TableValue::List(l) => Dynamic::from_array(l.iter().map(|p| Dynamic::from(f(*p))).collect()),
    }
}

fn strat_table<'a>(s: &'a Shared, phase: usize, name: &str, what: &str) -> NativeResult<&'a xivsim_pack::StratTable> {
    s.phases[phase].strat_data.tables.get(name).map(Ok).unwrap_or_else(|| err(format!("{what}: unknown table {name:?}")))
}

/// `frame(table, north)` (02 §5.8): absolute positions of a role table.
pub fn frame_positions(s: &Shared, phase: usize, name: &str, north: f64, roles: Option<&[Slot]>, what: &str)
    -> NativeResult<Vec<(Slot, Vec2)>> {
    let t = strat_table(s, phase, name, what)?;
    if !t.role_keyed {
        return err(format!("{what}: table {name:?} is not keyed by roles"));
    }
    let mut out = Vec::new();
    for k in &t.keys {
        let Some(slot) = Slot::from_key(k) else { continue };
        if roles.is_some_and(|r| !r.contains(&slot)) {
            continue;
        }
        match t.values.get(k) {
            Some(xivsim_pack::TableValue::Point(p)) => out.push((slot, xivsim_pack::strat::place(t.frame, *p, north, CENTER))),
            _ => return err(format!("{what}: {name}.{k} is not a single point")),
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------------------------------
// registration
// ---------------------------------------------------------------------------------------------------------------------

pub fn register(e: &mut Engine) {
    register_exact_float_comparisons(e);
    register_types(e);
    register_time(e);
    register_choices(e);
    register_reads(e);
    register_npcs(e);
    register_combat(e);
    register_tanks(e);
    register_fails(e);
    register_drawing(e);
    register_bots(e);
    register_text(e);
}

/// Exact float comparisons. Rhai's built-in FLOAT `== != < <= > >=` (without the `unchecked` feature) compare with a
/// relative tolerance of `FLOAT::EPSILON` (rhai 1.27 `func/builtin.rs:161-225`): two times that Godot orders by 1e-14
/// (accumulated `phase_time` against `phase_time + 0.4` stored earlier, P4:1197-1198) compared as equal and a bot
/// followed its projection one tick early (ORA p4/phase__default r1 at f = 4163). GDScript compares doubles exactly;
/// registered operator functions take precedence over the built-ins (fast operators are off, the Rhai default).
fn register_exact_float_comparisons(e: &mut Engine) {
    macro_rules! ops {
        ($a:ty, $b:ty) => {
            e.register_fn("==", |x: $a, y: $b| (x as FLOAT) == (y as FLOAT));
            e.register_fn("!=", |x: $a, y: $b| (x as FLOAT) != (y as FLOAT));
            e.register_fn("<", |x: $a, y: $b| (x as FLOAT) < (y as FLOAT));
            e.register_fn("<=", |x: $a, y: $b| (x as FLOAT) <= (y as FLOAT));
            e.register_fn(">", |x: $a, y: $b| (x as FLOAT) > (y as FLOAT));
            e.register_fn(">=", |x: $a, y: $b| (x as FLOAT) >= (y as FLOAT));
        };
    }
    ops!(FLOAT, FLOAT);
    ops!(INT, FLOAT);
    ops!(FLOAT, INT);
}

fn register_types(e: &mut Engine) {
    e.register_type_with_name::<Vec2>("Vec2")
        .register_get_set("x", |v: &mut Vec2| v.x, |v: &mut Vec2, x: FLOAT| v.x = x)
        .register_get_set("z", |v: &mut Vec2| v.z, |v: &mut Vec2, z: FLOAT| v.z = z)
        .register_set("x", |v: &mut Vec2, x: INT| v.x = x as f64)
        .register_set("z", |v: &mut Vec2, z: INT| v.z = z as f64)
        .register_fn("+", |a: Vec2, b: Vec2| a + b)
        .register_fn("-", |a: Vec2, b: Vec2| a - b)
        .register_fn("-", |a: Vec2| -a)
        .register_fn("*", |a: Vec2, k: FLOAT| a * k)
        .register_fn("*", |a: Vec2, k: INT| a * k as f64)
        .register_fn("*", |k: FLOAT, a: Vec2| a * k)
        .register_fn("*", |k: INT, a: Vec2| a * k as f64)
        .register_fn("/", |a: Vec2, k: FLOAT| a / k)
        .register_fn("/", |a: Vec2, k: INT| a / k as f64)
        .register_fn("==", |a: Vec2, b: Vec2| a == b)
        .register_fn("!=", |a: Vec2, b: Vec2| a != b)
        .register_fn("length", |v: &mut Vec2| v.length())
        .register_fn("normalized", |v: &mut Vec2| v.normalized())
        .register_fn("dot", |v: &mut Vec2, o: Vec2| v.dot(o))
        .register_fn("distance", |v: &mut Vec2, o: Vec2| v.distance(o))
        // same sense as rel() (SEQ:671-673): Vector2.rotated(deg_to_rad(deg))
        .register_fn("rotated", |v: &mut Vec2, deg: Dynamic| -> NativeResult<Vec2> {
            Ok(v.rotated(num(&deg, "rotated")?.to_radians()))
        })
        .register_fn("to_string", |v: &mut Vec2| format!("({}, {})", v.x, v.z))
        .register_fn("to_debug", |v: &mut Vec2| format!("({}, {})", v.x, v.z));
    // `array.index_of("text")` searches the string. Rhai's own overload takes a string argument as the NAME of a
    // predicate function (deprecated form): with a start key equal to a script function name, `keys.index_of(start)`
    // called that function on every element (found translating P3, start "inception_debuffs").
    e.register_fn("index_of", |a: &mut Array, s: ImmutableString| -> INT {
        a.iter().position(|x| x.clone().into_immutable_string().is_ok_and(|y| y == s)).map_or(-1, |i| i as INT)
    });
    e.register_type_with_name::<Text>("Text")
        .register_fn("to_string", |t: &mut Text| format!("t({:?})", t.key))
        .register_fn("to_debug", |t: &mut Text| format!("t({:?})", t.key));
    e.register_type_with_name::<TextArg>("TextArg").register_fn("to_debug", |t: &mut TextArg| format!("{t:?}"));
}

// --- 5.1 time, timers, debug -----------------------------------------------------------------------------------------

fn after_impl(delay: Dynamic, name: Dynamic, args: Array) -> NativeResult<INT> {
    let i = mutating("after")?;
    let name = name_arg(&name, "after")?;
    let delay = num(&delay, "after")?;
    let vals = values(&args, "after")?;
    with_static(|_, s, _| check_named_fn(s, i, &name, vals.len(), "after"))?;
    with_world(|w, _, _, i| Ok(w.after(i.target, delay, &name, vals) as INT))
}

fn register_time(e: &mut Engine) {
    e.register_fn("now", || with_world(|w, _, _, _| Ok(w.now())));
    e.register_fn("pull_time", || with_world(|w, _, _, _| Ok(w.pull_time())));
    e.register_fn("after", |d: Dynamic, n: Dynamic| after_impl(d, n, Array::new()));
    e.register_fn("after", |d: Dynamic, n: Dynamic, a: Dynamic| after_impl(d, n, array(&a, "after")?));
    e.register_fn("cancel", |id: Dynamic| -> NativeResult<bool> {
        mutating("cancel")?;
        let id = int(&id, "cancel")?;
        with_world(|w, _, _, _| Ok(w.cancel(id as u64)))
    });
    e.register_fn("dt", || xivsim_sim_core::DT);
    e.register_fn("debug_enabled", |tag: Dynamic| -> NativeResult<bool> {
        let tag = string(&tag, "debug_enabled")?;
        with_world(|w, _, _, _| Ok(w.debug_enabled(&tag)))
    });
}

// --- 5.2 choices -----------------------------------------------------------------------------------------------------

fn register_choices(e: &mut Engine) {
    e.register_fn("choice", |k: Dynamic| -> NativeResult<INT> {
        mech_mut("choice")?;
        let k = string(&k, "choice")?;
        with_world(|w, d, _, _| sim(w.choice(d, &k)).map(|v| v as INT))
    });
    e.register_fn("roll", |k: Dynamic, n: Dynamic| -> NativeResult<INT> {
        mech_mut("roll")?;
        let (k, n) = (string(&k, "roll")?, uint(&n, "roll")?);
        with_world(|w, _, _, _| sim(w.roll(&k, n)).map(|v| v as INT))
    });
    e.register_fn("roll_shuffle", |k: Dynamic, items: Dynamic| -> NativeResult<Array> {
        mech_mut("roll_shuffle")?;
        let (k, mut items) = (string(&k, "roll_shuffle")?, array(&items, "roll_shuffle")?);
        with_world(|w, _, _, _| {
            sim(w.roll_shuffle(&k, &mut items[..]))?;
            Ok(items)
        })
    });
    e.register_fn("two_random_roles", |a: Dynamic, b: Dynamic| -> NativeResult<Array> {
        mech_mut("two_random_roles")?;
        let (a, b) = (string(&a, "two_random_roles")?, string(&b, "two_random_roles")?);
        with_world(|w, d, _, _| sim(w.two_random_roles(d, &a, &b)).map(|r| roles_array(&r)))
    });
    e.register_fn("choice_items", |k: Dynamic| -> NativeResult<Array> {
        let k = string(&k, "choice_items")?;
        let i = ctx::info()?;
        let idx = if i.target == ScriptTarget::Mechanics && !i.read_only {
            with_world(|w, d, _, _| sim(w.choice(d, &k)))?
        } else {
            with_world(|w, _, _, _| {
                w.choice_value(&k).map(Ok).unwrap_or_else(|| err(format!("choice_items: {k:?} not drawn yet")))
            })?
        };
        with_static(|_, s, _| {
            let items = s.choice_items.get(&k).map(Ok).unwrap_or_else(|| err(format!("choice_items: {k:?} is not a generated choice")))?;
            let it = items.get(idx as usize).map(Ok).unwrap_or_else(|| err(format!("choice_items: index {idx} out of range")))?;
            Ok(it.iter().map(|x| Dynamic::from(ImmutableString::from(x.as_str()))).collect())
        })
    });
    e.register_fn("choice_value", |k: Dynamic| -> NativeResult<INT> {
        let k = string(&k, "choice_value")?;
        with_world(|w, _, _, _| {
            w.choice_value(&k).map(|v| Ok(v as INT)).unwrap_or_else(|| err(format!("choice_value: {k:?} not drawn yet")))
        })
    });
    e.register_fn("focus_role", || with_world(|w, _, _, _| Ok(ImmutableString::from(w.config.focus.key()))));
    e.register_fn("strat_id", || with_world(|w, _, _, _| Ok(ImmutableString::from(w.config.strat.as_str()))));
    e.register_fn("party_order", || with_world(|w, _, _, _| Ok(roles_array(&w.config.party_order))));
}

// --- 5.3 reads and geometry ------------------------------------------------------------------------------------------

fn hitbox_of_defs() -> NativeResult<f64> {
    with_static(|d, _, _| Ok(d.player_hitbox))
}

fn register_reads(e: &mut Engine) {
    e.register_fn("v", |x: Dynamic, z: Dynamic| -> NativeResult<Vec2> { Ok(Vec2::new(num(&x, "v")?, num(&z, "v")?)) });
    e.register_fn("center", || CENTER);
    e.register_fn("rel", |o: Dynamic, n: Dynamic| -> NativeResult<Vec2> {
        Ok(geom::rel(vec2(&o, "rel")?, num(&n, "rel")?, CENTER))
    });
    e.register_fn("rel", |o: Dynamic, n: Dynamic, c: Dynamic| -> NativeResult<Vec2> {
        Ok(geom::rel(vec2(&o, "rel")?, num(&n, "rel")?, vec2(&c, "rel")?))
    });
    e.register_fn("bearing_of", |d: Dynamic| -> NativeResult<FLOAT> { Ok(geom::bearing_of(vec2(&d, "bearing_of")?)) });
    e.register_fn("bearing_dir", |d: Dynamic| -> NativeResult<Vec2> { Ok(geom::bearing_dir(num(&d, "bearing_dir")?)) });
    e.register_fn("roles", || roles_array(&Slot::ALL));
    e.register_fn("pos", |who: Dynamic| -> NativeResult<Vec2> {
        with_world(|w, _, _, _| {
            let e = ent(w, &who, "pos")?;
            w.pos_of(e).map(Ok).unwrap_or_else(|| err("pos: entity removed"))
        })
    });
    e.register_fn("face", |who: Dynamic| -> NativeResult<FLOAT> {
        with_world(|w, _, _, _| {
            let e = ent(w, &who, "face")?;
            w.face_of(e).map(Ok).unwrap_or_else(|| err("face: this entity has no facing (no model)"))
        })
    });
    e.register_fn("height", |who: Dynamic| -> NativeResult<FLOAT> {
        with_world(|w, _, _, _| {
            let e = ent(w, &who, "height")?;
            w.height_of(e).map(Ok).unwrap_or_else(|| err("height: entity removed"))
        })
    });
    e.register_fn("velocity", |who: Dynamic| -> NativeResult<Vec2> {
        with_world(|w, _, _, _| match ent(w, &who, "velocity")? {
            EntityRef::Player(s) => Ok(w.player(s).vel),
            EntityRef::Npc(_) => err("velocity: only seats have a velocity (Player::vel)"),
        })
    });
    e.register_fn("move_speed", |r: Dynamic| -> NativeResult<FLOAT> {
        let s = slot(&r, "move_speed")?;
        with_world(|w, _, _, _| Ok(w.move_speed(s)))
    });
    e.register_fn("at_target", |r: Dynamic| -> NativeResult<bool> {
        let s = slot(&r, "at_target")?;
        with_world(|w, _, _, _| Ok(w.player(s).nav.at_target))
    });
    e.register_fn("walk_target", |r: Dynamic| -> NativeResult<Dynamic> {
        let s = slot(&r, "walk_target")?;
        with_world(|w, _, _, _| Ok(opt_vec2(w.player(s).nav.target)))
    });
    // R13: the end of the walk the bot has (its route and detours included).
    e.register_fn("walk_goal", |r: Dynamic| -> NativeResult<Dynamic> {
        let s = slot(&r, "walk_goal")?;
        with_world(|w, _, _, _| Ok(opt_vec2(w.walk_goal(s))))
    });
    e.register_fn("bot_destination", |r: Dynamic| -> NativeResult<Dynamic> {
        let s = slot(&r, "bot_destination")?;
        with_world(|w, _, _, _| Ok(opt_vec2(w.bot_destination(s))))
    });
    e.register_fn("hitbox", |k: Dynamic| -> NativeResult<FLOAT> {
        with_world(|w, _, _, _| {
            let id = npc_id(w, &k, "hitbox")?;
            Ok(w.npc(id).map(|n| n.hitbox).unwrap_or(0.0))
        })
    });
    e.register_fn("exists", |k: Dynamic| -> NativeResult<bool> {
        let k = string(&k, "exists")?;
        with_world(|w, _, _, _| Ok(w.npc_id(&k).is_some()))
    });
    e.register_fn("dist", |a: Dynamic, b: Dynamic| -> NativeResult<FLOAT> {
        Ok(vec2(&a, "dist")?.distance(vec2(&b, "dist")?))
    });
    // `Vector2.distance_to` as Godot computes it (float32 sim units, geom::distance_f32): for a threshold test whose
    // operands come from float32 positions moved frame after frame (P3:1004-1006).
    e.register_fn("dist_f32", |a: Dynamic, b: Dynamic| -> NativeResult<FLOAT> {
        Ok(geom::distance_f32(vec2(&a, "dist_f32")?, vec2(&b, "dist_f32")?))
    });
    // `offset_f32(origin, a, b, d)` = `origin + (b - a).normalized() * d` in Godot float32 sim units
    // (geom::offset_f32): a destination whose float32 rounding decides a later timing (P4:814, P4:821 forced march: its
    // duration `dist / 4` decides the frame the march ends).
    e.register_fn("offset_f32", |o: Dynamic, a: Dynamic, b: Dynamic, d: Dynamic| -> NativeResult<Vec2> {
        let w_ = "offset_f32";
        Ok(geom::offset_f32(vec2(&o, w_)?, vec2(&a, w_)?, vec2(&b, w_)?, num(&d, w_)?))
    });
    e.register_fn("roles_by_distance", |p: Dynamic| -> NativeResult<Array> {
        let p = vec2(&p, "roles_by_distance")?;
        with_world(|w, _, _, _| Ok(roles_array(&rules::slots_by_distance(w, p, &Slot::ALL))))
    });
    e.register_fn("roles_by_distance", |p: Dynamic, keys: Dynamic| -> NativeResult<Array> {
        let p = vec2(&p, "roles_by_distance")?;
        let among = slots(&keys, "roles_by_distance")?;
        with_world(|w, _, _, _| Ok(roles_array(&rules::slots_by_distance(w, p, &among))))
    });
    // 02 §12: read the 8 positions, give the world back, then call the closure per seat (it may call natives).
    e.register_fn("roles_where", |ctx: NativeCallContext, f: FnPtr| -> NativeResult<Array> {
        let pos = with_world(|w, _, _, _| Ok(w.positions()))?;
        let mut out = Array::new();
        for s in Slot::ALL {
            let r: Dynamic = f.call_within_context(&ctx, (pos[s.index()],))?;
            if r.as_bool().or_else(|_| err("roles_where: the test must return a bool"))? {
                out.push(Dynamic::from(ImmutableString::from(s.key())));
            }
        }
        Ok(out)
    });
    e.register_fn("faces", |r: Dynamic, p: Dynamic| -> NativeResult<bool> {
        let (s, p) = (slot(&r, "faces")?, vec2(&p, "faces")?);
        // half_deg := 45.0 (SEQ:703)
        with_world(|w, _, _, _| Ok(w.faces(s, p, 45.0)))
    });
    e.register_fn("faces", |r: Dynamic, p: Dynamic, h: Dynamic| -> NativeResult<bool> {
        let (s, p, h) = (slot(&r, "faces")?, vec2(&p, "faces")?, num(&h, "faces")?);
        with_world(|w, _, _, _| Ok(w.faces(s, p, h)))
    });
    e.register_fn("in_circle", |p: Dynamic, c: Dynamic, r: Dynamic| -> NativeResult<bool> {
        Ok(geom::in_circle(vec2(&p, "in_circle")?, vec2(&c, "in_circle")?, num(&r, "in_circle")?, hitbox_of_defs()?))
    });
    e.register_fn("in_cone", |p: Dynamic, o: Dynamic, b: Dynamic, r: Dynamic, a: Dynamic| -> NativeResult<bool> {
        let w = "in_cone";
        Ok(geom::in_cone(vec2(&p, w)?, vec2(&o, w)?, num(&b, w)?, num(&r, w)?, num(&a, w)?, hitbox_of_defs()?))
    });
    e.register_fn("in_rect", |p: Dynamic, o: Dynamic, b: Dynamic, l: Dynamic, wd: Dynamic| -> NativeResult<bool> {
        let w = "in_rect";
        Ok(geom::in_rect(vec2(&p, w)?, vec2(&o, w)?, num(&b, w)?, num(&l, w)?, num(&wd, w)?, hitbox_of_defs()?))
    });
    e.register_fn("in_donut", |p: Dynamic, c: Dynamic, i: Dynamic, o: Dynamic| -> NativeResult<bool> {
        let w = "in_donut";
        Ok(geom::in_donut(vec2(&p, w)?, vec2(&c, w)?, num(&i, w)?, num(&o, w)?, hitbox_of_defs()?))
    });
    e.register_fn("arena_contains", |p: Dynamic| -> NativeResult<bool> {
        let p = vec2(&p, "arena_contains")?;
        with_world(|w, d, _, _| Ok(w.arena_contains(d, p)))
    });
    e.register_fn("alive", |r: Dynamic| -> NativeResult<bool> {
        let s = slot(&r, "alive")?;
        with_world(|w, _, _, _| Ok(w.alive(s)))
    });
    // per-sequence fail_count (REC:174-175), as the Godot member read by P3/P4
    e.register_fn("fail_count", || with_world(|w, _, _, _| Ok(w.phase_fail_count() as INT)));
    e.register_fn("is_human", |r: Dynamic| -> NativeResult<bool> {
        let s = slot(&r, "is_human")?;
        with_world(|w, _, _, _| Ok(w.is_human(s)))
    });
    e.register_fn("has_status", |who: Dynamic, st: Dynamic| -> NativeResult<bool> {
        let st = string(&st, "has_status")?;
        with_world(|w, _, _, _| {
            let e = ent(w, &who, "has_status")?;
            Ok(w.has_status(e, &st))
        })
    });
    e.register_fn("status_variant", |who: Dynamic, st: Dynamic| -> NativeResult<Dynamic> {
        let st = string(&st, "status_variant")?;
        with_world(|w, _, _, _| {
            let e = ent(w, &who, "status_variant")?;
            Ok(w.status_variant(e, &st).map(|v| Dynamic::from_int(v as INT)).unwrap_or(Dynamic::UNIT))
        })
    });
}

// --- 5.4 bosses, adds, NPCs ------------------------------------------------------------------------------------------

fn spawn_impl(key: Dynamic, def: Option<Dynamic>, pos: Dynamic, bearing: Dynamic, opts: Option<Dynamic>)
    -> NativeResult<()> {
    let w_ = "spawn_npc";
    mech_mut(w_)?;
    let key = string(&key, w_)?;
    let def = match def {
        Some(d) => string(&d, w_)?,
        None => key.clone(),
    };
    // TeaNpc._ready() calls set_bearing(bearing) (tea_npc.gd:261), which stores fposmod(deg, 360) (NPC:532), before
    // TeaEvents.spawn (SEQ:357-360): the spawned bearing is normalised (oracle m3 protean: rage faces 315, not 675).
    let (pos, bearing) = (vec2(&pos, w_)?, geom::fposmod(num(&bearing, w_)?, 360.0));
    let mut so = SpawnOpts::default();
    if let Some(o) = opts {
        let m = map(&o, w_)?;
        check_opts(&m, &["oid", "name_id", "body_of"], w_)?;
        so.oid = opt(&m, "oid").map(|v| uint(v, w_)).transpose()?;
        so.name_id = opt(&m, "name_id").map(|v| uint(v, w_)).transpose()?;
        so.body_of = opt(&m, "body_of").map(|v| slot(v, w_)).transpose()?;
    }
    with_world(|w, d, _, _| sim(w.spawn_npc(d, &key, &def, pos, bearing, &so)).map(|_| ()))
}

fn npc_op(key: &Dynamic, what: &str, f: impl FnOnce(&mut World, NpcId) -> NativeResult<()>) -> NativeResult<()> {
    with_world(|w, _, _, _| {
        let id = npc_id(w, key, what)?;
        f(w, id)
    })
}

fn register_npcs(e: &mut Engine) {
    e.register_fn("spawn_npc", |k: Dynamic, p: Dynamic, b: Dynamic| spawn_impl(k, None, p, b, None));
    e.register_fn("spawn_npc", |k: Dynamic, d: Dynamic, p: Dynamic, b: Dynamic| spawn_impl(k, Some(d), p, b, None));
    e.register_fn("spawn_npc", |k: Dynamic, d: Dynamic, p: Dynamic, b: Dynamic, o: Dynamic| {
        spawn_impl(k, Some(d), p, b, Some(o))
    });
    e.register_fn("remove_npc", |k: Dynamic| -> NativeResult<()> {
        mech_mut("remove_npc")?;
        let k = string(&k, "remove_npc")?;
        with_world(|w, _, _, _| {
            w.remove_npc(&k);
            Ok(())
        })
    });
    // Display options (02 §5.4): sent as an `NpcFx` event just before the removal: fx "die" with step = linger in
    // ticks (round(secs * 60)), or "explode" with step 0. sim-core has no dedicated event (09-implementation-notes).
    e.register_fn("remove_npc", |k: Dynamic, o: Dynamic| -> NativeResult<()> {
        let w_ = "remove_npc";
        mech_mut(w_)?;
        let k = string(&k, w_)?;
        let m = map(&o, w_)?;
        check_opts(&m, &["fx", "linger"], w_)?;
        let fx = opt(&m, "fx").map(|v| string(v, w_)).transpose()?;
        let linger = opt(&m, "linger").map(|v| num(v, w_)).transpose()?.unwrap_or(0.0);
        if let Some(f) = &fx {
            if f != "die" && f != "explode" {
                return err(format!("{w_}: fx must be \"die\" or \"explode\", got {f:?}"));
            }
        }
        with_world(|w, _, _, _| {
            if let (Some(f), Some(id)) = (&fx, w.npc_id(&k)) {
                let step = (linger * xivsim_sim_core::TICK_HZ as f64).round().max(0.0) as u32;
                w.npc_fx(id, f, step);
            }
            w.remove_npc(&k);
            Ok(())
        })
    });
    e.register_fn("rename_npc", |a: Dynamic, b: Dynamic| -> NativeResult<()> {
        mech_mut("rename_npc")?;
        let (a, b) = (string(&a, "rename_npc")?, string(&b, "rename_npc")?);
        with_world(|w, _, _, _| sim(w.rename_npc(&a, &b)))
    });
    e.register_fn("set_name_id", |k: Dynamic, id: Dynamic| -> NativeResult<()> {
        mech_mut("set_name_id")?;
        let n = uint(&id, "set_name_id")?;
        npc_op(&k, "set_name_id", |w, id| {
            w.set_name_id(id, n);
            Ok(())
        })
    });
    e.register_fn("npc_fx", |k: Dynamic, fx: Dynamic, step: Dynamic| -> NativeResult<()> {
        mech_mut("npc_fx")?;
        let (fx, step) = (string(&fx, "npc_fx")?, uint(&step, "npc_fx")?);
        npc_op(&k, "npc_fx", |w, id| {
            w.npc_fx(id, &fx, step);
            Ok(())
        })
    });
    // [S]: no-op for an unknown key (SEQ:677-681)
    e.register_fn("npc_goto", |k: Dynamic, p: Dynamic| -> NativeResult<()> {
        mutating("npc_goto")?;
        let (k, p) = (string(&k, "npc_goto")?, vec2(&p, "npc_goto")?);
        with_world(|w, _, _, _| {
            w.npc_goto(&k, p);
            Ok(())
        })
    });
    e.register_fn("npc_move", |k: Dynamic, p: Dynamic, s: Dynamic| -> NativeResult<()> {
        mech_mut("npc_move")?;
        let (p, s) = (vec2(&p, "npc_move")?, num(&s, "npc_move")?);
        npc_op(&k, "npc_move", |w, id| {
            w.npc_move(id, p, s);
            Ok(())
        })
    });
    // One step of a script-driven chase, `npc.global_position += v3((target - npc.pos2()).normalized() * step)`
    // (P3:1009), in Godot float32 arithmetic (geom::step_toward_f32): positions fed back frame after frame.
    e.register_fn("npc_step", |k: Dynamic, t: Dynamic, s: Dynamic| -> NativeResult<()> {
        mech_mut("npc_step")?;
        let (t, s) = (vec2(&t, "npc_step")?, num(&s, "npc_step")?);
        npc_op(&k, "npc_step", |w, id| {
            w.npc_step_toward(id, t, s);
            Ok(())
        })
    });
    // [S] NPC teleport (NPC:515-518); a role key teleports that seat (teleport_all of one seat, SEQ:616-619)
    e.register_fn("teleport", |k: Dynamic, p: Dynamic| -> NativeResult<()> {
        mutating("teleport")?;
        let p = vec2(&p, "teleport")?;
        with_world(|w, _, _, _| match ent(w, &k, "teleport")? {
            EntityRef::Npc(id) => {
                w.teleport_npc(id, p);
                Ok(())
            }
            EntityRef::Player(s) => {
                w.teleport_all(&[(s, p)]);
                Ok(())
            }
        })
    });
    e.register_fn("set_bearing", |k: Dynamic, d: Dynamic| -> NativeResult<()> {
        mech_mut("set_bearing")?;
        let d = num(&d, "set_bearing")?;
        npc_op(&k, "set_bearing", |w, id| {
            w.set_npc_bearing(id, d);
            Ok(())
        })
    });
    e.register_fn("face_point", |k: Dynamic, p: Dynamic| -> NativeResult<()> {
        mech_mut("face_point")?;
        let p = vec2(&p, "face_point")?;
        npc_op(&k, "face_point", |w, id| {
            w.npc_face_point(id, p);
            Ok(())
        })
    });
    e.register_fn("follow", |k: Dynamic, r: Dynamic, d: Dynamic| -> NativeResult<()> {
        mech_mut("follow")?;
        let (s, d) = (slot(&r, "follow")?, num(&d, "follow")?);
        npc_op(&k, "follow", |w, id| {
            w.follow(id, s, d);
            Ok(())
        })
    });
    // Aggro (user ruling 2026-12-02, R6): who holds an NPC's aggro; the NPC then chases that seat (sim-core
    // `update_aggro_chase`). Callable by mechanics and strats (who tanks what is a strat decision).
    e.register_fn("set_aggro", |k: Dynamic, r: Dynamic| -> NativeResult<()> {
        mutating("set_aggro")?;
        let s = slot(&r, "set_aggro")?;
        npc_op(&k, "set_aggro", |w, id| {
            w.set_aggro(id, Some(s));
            Ok(())
        })
    });
    e.register_fn("clear_aggro", |k: Dynamic| -> NativeResult<()> {
        mutating("clear_aggro")?;
        npc_op(&k, "clear_aggro", |w, id| {
            w.set_aggro(id, None);
            Ok(())
        })
    });
    e.register_fn("aggro", |k: Dynamic| -> NativeResult<String> {
        with_world(|w, _, _, _| {
            let id = npc_id(w, &k, "aggro")?;
            Ok(w.npc(id).and_then(|n| n.aggro).map(|s| s.key().to_string()).unwrap_or_default())
        })
    });
    // Centre-to-centre distance at which this NPC stops from its aggro holder (hitbox + player hitbox + melee gap).
    e.register_fn("aggro_range", |k: Dynamic| -> NativeResult<f64> {
        with_world(|w, defs, _, _| {
            let id = npc_id(w, &k, "aggro_range")?;
            Ok(w.npc(id).map(|n| n.hitbox).unwrap_or(0.0) + defs.player_hitbox + defs.aggro.melee_gap)
        })
    });
    // R13 (user ruling 2026-12-02): who adjusts first (party.toml `mobility`, lower first), the seat's attack range
    // (party.toml `reach`, from the target's hitbox edge), and whether the seat reaches this NPC from where it stands.
    e.register_fn("mobility", |r: Dynamic| -> NativeResult<INT> {
        let s = slot(&r, "mobility")?;
        with_world(|_, defs, _, _| Ok(defs.party.mobility[s.index()] as INT))
    });
    e.register_fn("reach", |r: Dynamic| -> NativeResult<f64> {
        let s = slot(&r, "reach")?;
        with_world(|_, defs, _, _| Ok(defs.party.reach[s.index()]))
    });
    e.register_fn("in_reach", |r: Dynamic, k: Dynamic| -> NativeResult<bool> {
        let s = slot(&r, "in_reach")?;
        with_world(|w, defs, _, _| {
            let id = npc_id(w, &k, "in_reach")?;
            let Some(n) = w.npc(id) else { return Ok(false) };
            let gap = w.player(s).pos.distance(n.pos) - n.hitbox - defs.player_hitbox;
            Ok(gap <= defs.party.reach[s.index()] + 1e-9)
        })
    });
    // R13: the given roles sorted by mobility (lower first), ties in the given order.
    e.register_fn("by_mobility", |rs: Dynamic| -> NativeResult<rhai::Array> {
        let rs: Vec<Slot> = array(&rs, "by_mobility")?.iter().map(|r| slot(r, "by_mobility")).collect::<Result<_, _>>()?;
        with_world(|_, defs, _, _| {
            let mut v = rs.clone();
            v.sort_by_key(|s| defs.party.mobility[s.index()]);
            Ok(v.into_iter().map(|s| Dynamic::from(s.key().to_string())).collect())
        })
    });
    // R8: expected-HP curves (hp.toml); `args` (a map) are given to the fail texts of the curve's requirements.
    e.register_fn("set_hp_curve", |k: Dynamic, c: Dynamic, args: Dynamic| -> NativeResult<()> {
        mutating("set_hp_curve")?;
        let c = string(&c, "set_hp_curve")?;
        let map = args.try_cast::<rhai::Map>().ok_or_else(|| "set_hp_curve: args must be a map".to_string())?;
        let mut a = Vec::new();
        for (key, v) in map {
            a.push((key.to_string(), text_arg(&v, "set_hp_curve")?));
        }
        with_world(|w, defs, _, _| {
            let id = npc_id(w, &k, "set_hp_curve")?;
            sim(w.set_hp_curve(defs, id, &c, a))
        })
    });
    e.register_fn("hp_to", |k: Dynamic, pct: Dynamic, seconds: Dynamic| -> NativeResult<()> {
        mech_mut("hp_to")?;
        let pct = num(&pct, "hp_to")?;
        let seconds = num(&seconds, "hp_to")?;
        npc_op(&k, "hp_to", |w, id| sim(w.hp_to(id, pct, seconds)))
    });
    e.register_fn("hp_pct", |k: Dynamic| -> NativeResult<f64> {
        with_world(|w, _, _, _| {
            let id = npc_id(w, &k, "hp_pct")?;
            Ok(w.hp_pct(id).unwrap_or(100.0))
        })
    });
    // R9: a pack option's value (pack.toml [[option]]); a boolean option reads as a bool
    e.register_fn("option", |id: Dynamic| -> NativeResult<Dynamic> {
        let id = string(&id, "option")?;
        with_world(|w, _, _, _| match w.options.get(&id) {
            Some(xivsim_sim_core::OptionValue::Bool(b)) => Ok(Dynamic::from(*b)),
            _ => Err(format!("option: unknown pack option {id:?}").into()),
        })
    });
    e.register_fn("set_stationary", |k: Dynamic, b: Dynamic| -> NativeResult<()> {
        mutating("set_stationary")?;
        let b = boolean(&b, "set_stationary")?;
        npc_op(&k, "set_stationary", |w, id| {
            w.set_stationary(id, b);
            Ok(())
        })
    });
    e.register_fn("stop_follow", |k: Dynamic| -> NativeResult<()> {
        mech_mut("stop_follow")?;
        npc_op(&k, "stop_follow", |w, id| {
            w.stop_follow(id);
            Ok(())
        })
    });
    e.register_fn("lock_facing", |k: Dynamic, b: Dynamic| -> NativeResult<()> {
        mech_mut("lock_facing")?;
        let b = boolean(&b, "lock_facing")?;
        npc_op(&k, "lock_facing", |w, id| {
            w.lock_facing(id, b);
            Ok(())
        })
    });
    e.register_fn("set_label", |k: Dynamic, t: Dynamic| -> NativeResult<()> {
        mech_mut("set_label")?;
        let t = text(&t, "set_label")?;
        npc_op(&k, "set_label", |w, id| {
            w.set_label(id, Some(t), None);
            Ok(())
        })
    });
    e.register_fn("set_label", |k: Dynamic, t: Dynamic, o: Dynamic| -> NativeResult<()> {
        let w_ = "set_label";
        mech_mut(w_)?;
        let t = text(&t, w_)?;
        let m = map(&o, w_)?;
        check_opts(&m, &["tag"], w_)?;
        let tag = opt(&m, "tag").map(|v| string(v, w_)).transpose()?;
        npc_op(&k, w_, |w, id| {
            w.set_label(id, Some(t), tag);
            Ok(())
        })
    });
    e.register_fn("clear_label", |k: Dynamic| -> NativeResult<()> {
        mech_mut("clear_label")?;
        npc_op(&k, "clear_label", |w, id| {
            w.set_label(id, None, None);
            Ok(())
        })
    });
    e.register_fn("set_visible", |k: Dynamic, b: Dynamic| -> NativeResult<()> {
        mech_mut("set_visible")?;
        let b = boolean(&b, "set_visible")?;
        npc_op(&k, "set_visible", |w, id| {
            w.set_visible(id, b);
            Ok(())
        })
    });
    e.register_fn("set_targetable", |k: Dynamic, b: Dynamic| -> NativeResult<()> {
        mech_mut("set_targetable")?;
        let b = boolean(&b, "set_targetable")?;
        npc_op(&k, "set_targetable", |w, id| {
            w.set_targetable(id, b);
            Ok(())
        })
    });
    e.register_fn("npc_tint", |k: Dynamic, c: Dynamic| -> NativeResult<()> {
        mech_mut("npc_tint")?;
        let c = string(&c, "npc_tint")?;
        npc_op(&k, "npc_tint", |w, id| {
            w.npc_tint(id, &c, 0.0);
            Ok(())
        })
    });
    e.register_fn("npc_tint", |k: Dynamic, c: Dynamic, s: Dynamic| -> NativeResult<()> {
        mech_mut("npc_tint")?;
        let (c, s) = (string(&c, "npc_tint")?, num(&s, "npc_tint")?);
        npc_op(&k, "npc_tint", |w, id| {
            w.npc_tint(id, &c, s);
            Ok(())
        })
    });
    e.register_fn("npc_rim", |k: Dynamic, c: Dynamic| -> NativeResult<()> {
        mech_mut("npc_rim")?;
        let c = string(&c, "npc_rim")?;
        npc_op(&k, "npc_rim", |w, id| {
            w.npc_rim(id, &c);
            Ok(())
        })
    });
}

// --- 5.5 combat events -----------------------------------------------------------------------------------------------

fn cast_impl(src: Dynamic, aid: Dynamic, secs: Dynamic, opts: Option<Dynamic>) -> NativeResult<()> {
    let w_ = "cast";
    mech_mut(w_)?;
    let (aid, secs) = (uint(&aid, w_)?, num(&secs, w_)?);
    let (mut target, mut bar) = (None, true);
    let m = opts.map(|o| map(&o, w_)).transpose()?;
    if let Some(m) = &m {
        check_opts(m, &["target", "bar"], w_)?;
        if let Some(b) = opt(m, "bar") {
            bar = boolean(b, w_)?;
        }
        target = opt(m, "target").cloned();
    }
    with_world(|w, _, _, _| {
        let src = ent(w, &src, w_)?;
        let tgt = target.as_ref().map(|t| ent(w, t, w_)).transpose()?;
        w.cast(src, aid, secs, tgt, bar);
        Ok(())
    })
}

fn effect_impl(src: Dynamic, aid: Dynamic, targets: Option<Dynamic>, pos: Option<Dynamic>) -> NativeResult<()> {
    let w_ = "effect";
    mech_mut(w_)?;
    let aid = uint(&aid, w_)?;
    let targets = targets.map(|t| array(&t, w_)).transpose()?.unwrap_or_default();
    let pos = pos.map(|p| vec2(&p, w_)).transpose()?;
    with_world(|w, _, _, _| {
        let src = ent(w, &src, w_)?;
        let t: Vec<EntityRef> = targets.iter().map(|x| ent(w, x, w_)).collect::<Result<_, _>>()?;
        w.effect(src, aid, t, pos);
        Ok(())
    })
}

fn add_status_impl(who: Dynamic, st: Dynamic, secs: Dynamic, opts: Option<Dynamic>) -> NativeResult<()> {
    let w_ = "add_status";
    mech_mut(w_)?;
    let (st, secs) = (string(&st, w_)?, num(&secs, w_)?);
    // stacks := 1 (SEQ:411)
    let (mut stacks, mut variant) = (1u32, 0u8);
    if let Some(o) = opts {
        let m = map(&o, w_)?;
        check_opts(&m, &["stacks", "variant"], w_)?;
        if let Some(s) = opt(&m, "stacks") {
            stacks = uint(s, w_)?;
        }
        if let Some(v) = opt(&m, "variant") {
            variant = u8::try_from(int(v, w_)?).or_else(|_| err(format!("{w_}: variant out of range")))?;
        }
    }
    with_world(|w, d, _, _| {
        let e = ent(w, &who, w_)?;
        sim(w.add_status(d, e, &st, secs, stacks, variant))
    })
}

fn knockback_impl(r: Dynamic, dist: Dynamic, from: Dynamic, secs: Option<Dynamic>) -> NativeResult<()> {
    let w_ = "knockback";
    mech_mut(w_)?;
    let (s, dist, from) = (slot(&r, w_)?, num(&dist, w_)?, vec2(&from, w_)?);
    // PCH:98 `time: float = 0.5`
    let secs = secs.map(|x| num(&x, w_)).transpose()?.unwrap_or(consts::KNOCKBACK_S);
    with_world(|w, defs, _, _| {
        w.knockback(defs, s, dist, from, secs);
        Ok(())
    })
}

fn slide_impl(r: Dynamic, dest: Dynamic, secs: Dynamic, on_done: Option<(Dynamic, Dynamic)>) -> NativeResult<()> {
    let w_ = "slide_to";
    let i = mech_mut(w_)?;
    let (s, dest, secs) = (slot(&r, w_)?, vec2(&dest, w_)?, num(&secs, w_)?);
    let call = match on_done {
        None => None,
        Some((n, a)) => {
            let name = name_arg(&n, w_)?;
            let args = values(&array(&a, w_)?, w_)?;
            with_static(|_, sh, _| check_named_fn(sh, i, &name, args.len(), w_))?;
            Some(ScriptCall { target: i.target, name, args })
        }
    };
    with_world(|w, _, _, _| {
        w.slide_to(s, dest, secs, call);
        Ok(())
    })
}

fn ent_op(who: &Dynamic, what: &str, f: impl FnOnce(&mut World, EntityRef) -> NativeResult<()>) -> NativeResult<()> {
    with_world(|w, _, _, _| {
        let e = ent(w, who, what)?;
        f(w, e)
    })
}

fn register_tanks(e: &mut Engine) {
    e.register_fn("invuln_action", |r: Dynamic| -> NativeResult<String> {
        let r = slot(&r, "invuln_action")?;
        with_world(|w, defs, _, _| {
            Ok(w.action_with_effect(defs, r, xivsim_sim_core::ActionEffectKind::Invulnerability).unwrap_or_default())
        })
    });
    // Reset at a fight checkpoint only when the encounter requests it.
    // Ordinary phase changes keep recasts, including those of both tanks.
    e.register_fn("reset_recasts", || -> NativeResult<()> {
        mech_mut("reset_recasts")?;
        with_world(|w, _, _, _| {
            for player in &mut w.players {
                player.recasts.clear();
            }
            Ok(())
        })
    });
    e.register_fn("tank_cue", |r: Dynamic, kind: Dynamic, target: Dynamic, delay: Dynamic, window: Dynamic| -> NativeResult<()> {
        let name = "tank_cue";
        mutating(name)?;
        let slot = slot(&r, name)?;
        let kind = string(&kind, name)?;
        let delay = num(&delay, name)?;
        let window = num(&window, name)?;
        if !(0.0..=60.0).contains(&delay) || !(0.0 < window && window <= 60.0) {
            return err("tank_cue: expected delay 0..60 and positive window up to 60 s");
        }
        with_world(|w, _, _, _| {
            let order = match kind.as_str() {
                "aggro" => TankOrder::Aggro(npc_id(w, &target, name)?),
                "swap_in" => TankOrder::SwapIn(npc_id(w, &target, name)?),
                "swap_out" => TankOrder::SwapOut(npc_id(w, &target, name)?),
                "provoke" => TankOrder::Provoke(npc_id(w, &target, name)?),
                "shirk" => TankOrder::Shirk(crate::convert::slot(&target, name)?),
                "invuln" => TankOrder::Invuln(text(&target, name)?),
                "tether" => TankOrder::Tether(text(&target, name)?),
                "lb" => TankOrder::LimitBreak(text(&target, name)?),
                _ => return err(format!("tank_cue: unknown order {kind:?}")),
            };
            // Same countdown passes as after(). Only one current instruction per seat.
            let passes = xivsim_sim_core::defs::timer_passes(delay);
            let at = w.clock.run_tick + passes - u64::from(!w.timer_late);
            let until = at + ((window * f64::from(xivsim_sim_core::TICK_HZ)).round() as u64).max(1);
            w.tank_cues.retain(|c| c.slot != slot);
            w.tank_cues.push(TankCue { slot, order, at, until });
            Ok(())
        })
    });
}

fn register_combat(e: &mut Engine) {
    e.register_fn("cast", |s: Dynamic, a: Dynamic, t: Dynamic| cast_impl(s, a, t, None));
    e.register_fn("cast", |s: Dynamic, a: Dynamic, t: Dynamic, o: Dynamic| cast_impl(s, a, t, Some(o)));
    e.register_fn("effect", |s: Dynamic, a: Dynamic| effect_impl(s, a, None, None));
    e.register_fn("effect", |s: Dynamic, a: Dynamic, t: Dynamic| effect_impl(s, a, Some(t), None));
    e.register_fn("effect", |s: Dynamic, a: Dynamic, t: Dynamic, p: Dynamic| effect_impl(s, a, Some(t), Some(p)));
    e.register_fn("helper_cast", |p: Dynamic, a: Dynamic, s: Dynamic| -> NativeResult<()> {
        let w_ = "helper_cast";
        mech_mut(w_)?;
        let (p, a, s) = (vec2(&p, w_)?, uint(&a, w_)?, num(&s, w_)?);
        with_world(|w, d, _, _| {
            w.helper_cast(d, p, a, s);
            Ok(())
        })
    });
    e.register_fn("yell", |s: Dynamic, t: Dynamic| -> NativeResult<()> {
        mech_mut("yell")?;
        let t = text(&t, "yell")?;
        ent_op(&s, "yell", |w, e| {
            w.yell(e, t, 0.0);
            Ok(())
        })
    });
    e.register_fn("yell", |s: Dynamic, t: Dynamic, ago: Dynamic| -> NativeResult<()> {
        mech_mut("yell")?;
        let (t, ago) = (text(&t, "yell")?, num(&ago, "yell")?);
        ent_op(&s, "yell", |w, e| {
            w.yell(e, t, ago);
            Ok(())
        })
    });
    e.register_fn("add_status", |w: Dynamic, s: Dynamic, t: Dynamic| add_status_impl(w, s, t, None));
    e.register_fn("add_status", |w: Dynamic, s: Dynamic, t: Dynamic, o: Dynamic| add_status_impl(w, s, t, Some(o)));
    e.register_fn("stack_status", |who: Dynamic, st: Dynamic, secs: Dynamic, count: Dynamic| -> NativeResult<INT> {
        let w_ = "stack_status";
        mech_mut(w_)?;
        let (st, secs, count) = (string(&st, w_)?, num(&secs, w_)?, uint(&count, w_)?);
        if count == 0 {
            return err("stack_status: count must be positive");
        }
        with_world(|w, d, _, _| {
            let e = ent(w, &who, w_)?;
            Ok(INT::from(sim(w.stack_status(d, e, &st, secs, count))?))
        })
    });
    e.register_fn("remove_status", |who: Dynamic, st: Dynamic| -> NativeResult<()> {
        mech_mut("remove_status")?;
        let st = string(&st, "remove_status")?;
        with_world(|w, d, _, _| {
            let e = ent(w, &who, "remove_status")?;
            sim(w.remove_status(d, e, &st, None))
        })
    });
    // Options (P2): `silent: true` = `character.remove_debuff(name)` without event (P2:766-767, P2:775-776: the icon of
    // a Nisi is replaced, no status_removed); `sid: INT` = the SID passed to SEQ:416 remove_status when it is not the
    // status' own (P2:1629 passes 0); `variant: INT` = ids[variant].
    e.register_fn("remove_status", |who: Dynamic, st: Dynamic, o: Dynamic| -> NativeResult<()> {
        let w_ = "remove_status";
        mech_mut(w_)?;
        let st = string(&st, w_)?;
        let m = map(&o, w_)?;
        check_opts(&m, &["silent", "sid", "variant"], w_)?;
        let silent = opt(&m, "silent").map(|v| boolean(v, w_)).transpose()?.unwrap_or(false);
        let sid = opt(&m, "sid").map(|v| uint(v, w_)).transpose()?;
        let variant = opt(&m, "variant")
            .map(|v| int(v, w_).and_then(|i| u8::try_from(i).or_else(|_| err(format!("{w_}: variant out of range")))))
            .transpose()?;
        if silent && (sid.is_some() || variant.is_some()) {
            return err(format!("{w_}: `silent` emits no event, it takes no `sid` or `variant`"));
        }
        if sid.is_some() && variant.is_some() {
            return err(format!("{w_}: give `sid` or `variant`, not both"));
        }
        with_world(|w, d, _, _| {
            let e = ent(w, &who, w_)?;
            if silent {
                return match e {
                    EntityRef::Player(s) => {
                        w.replace_status_silently(s, &st);
                        Ok(())
                    }
                    EntityRef::Npc(_) => err(format!("{w_}: `silent` is for seats (an icon replaced without event)")),
                };
            }
            match sid {
                Some(sid) => sim(w.remove_status_as(e, &st, sid)),
                None => sim(w.remove_status(d, e, &st, variant)),
            }
        })
    });
    e.register_fn("status_param", |who: Dynamic, st: Dynamic, p: Dynamic| -> NativeResult<()> {
        mech_mut("status_param")?;
        let (st, p) = (string(&st, "status_param")?, uint(&p, "status_param")?);
        with_world(|w, d, _, _| {
            let e = ent(w, &who, "status_param")?;
            sim(w.status_param(d, e, &st, p, 0))
        })
    });
    e.register_fn("status_param", |who: Dynamic, st: Dynamic, p: Dynamic, o: Dynamic| -> NativeResult<()> {
        let w_ = "status_param";
        mech_mut(w_)?;
        let (st, p, m) = (string(&st, w_)?, uint(&p, w_)?, map(&o, w_)?);
        check_opts(&m, &["variant"], w_)?;
        let v = opt(&m, "variant").map(|v| int(v, w_)).transpose()?.unwrap_or(0) as u8;
        with_world(|w, d, _, _| {
            let e = ent(w, &who, w_)?;
            sim(w.status_param(d, e, &st, p, v))
        })
    });
    e.register_fn("tether", |s: Dynamic, t: Dynamic, id: Dynamic| -> NativeResult<()> {
        mech_mut("tether")?;
        let id = uint(&id, "tether")?;
        with_world(|w, _, _, _| {
            let (a, b) = (ent(w, &s, "tether")?, ent(w, &t, "tether")?);
            w.tether(a, b, id);
            Ok(())
        })
    });
    e.register_fn("untether", |s: Dynamic| -> NativeResult<bool> {
        mech_mut("untether")?;
        with_world(|w, _, _, _| {
            let a = ent(w, &s, "untether")?;
            Ok(w.untether(a, None))
        })
    });
    // `untether(src, tgt)`, or `untether(src, #{ silent: true })`: the first tether of `src` removed without event
    // (P3:871 `tether_controller.remove_tether` with no `tether_removed`).
    e.register_fn("untether", |s: Dynamic, t: Dynamic| -> NativeResult<bool> {
        let w_ = "untether";
        mech_mut(w_)?;
        if t.is_map() {
            let m = map(&t, w_)?;
            check_opts(&m, &["silent"], w_)?;
            let silent = opt(&m, "silent").map(|v| boolean(v, w_)).transpose()?.unwrap_or(false);
            return with_world(|w, _, _, _| {
                let a = ent(w, &s, w_)?;
                Ok(if silent { w.untether_silently(a, None) } else { w.untether(a, None) })
            });
        }
        with_world(|w, _, _, _| {
            let (a, b) = (ent(w, &s, w_)?, ent(w, &t, w_)?);
            Ok(w.untether(a, Some(b)))
        })
    });
    // `emit_tether_removed(src, tgt)`: the `tether_removed` event alone (no tether removed), `tgt = ()` = a null target.
    // Godot sites that emit `TeaEvents.tether_removed` apart from `tether_controller.remove_tether` (P4:1227, P4:1233,
    // P4:1585).
    e.register_fn("emit_tether_removed", |s: Dynamic, t: Dynamic| -> NativeResult<()> {
        let w_ = "emit_tether_removed";
        mech_mut(w_)?;
        with_world(|w, _, _, _| {
            let a = ent(w, &s, w_)?;
            let b = if t.is_unit() { None } else { Some(ent(w, &t, w_)?) };
            w.tether_removed_event(a, b);
            Ok(())
        })
    });
    e.register_fn("untether_all", || -> NativeResult<()> {
        mech_mut("untether_all")?;
        with_world(|w, _, _, _| {
            w.untether_all();
            Ok(())
        })
    });
    e.register_fn("headmarker", |who: Dynamic, icon: Dynamic| -> NativeResult<()> {
        mech_mut("headmarker")?;
        let icon = uint(&icon, "headmarker")?;
        ent_op(&who, "headmarker", |w, e| {
            w.headmarker(e, icon);
            Ok(())
        })
    });
    e.register_fn("clear_headmarker", |who: Dynamic, icon: Dynamic| -> NativeResult<()> {
        mech_mut("clear_headmarker")?;
        let icon = uint(&icon, "clear_headmarker")?;
        ent_op(&who, "clear_headmarker", |w, e| {
            w.clear_headmarker(e, icon);
            Ok(())
        })
    });
    e.register_fn("marker", |who: Dynamic, k: Dynamic| -> NativeResult<()> {
        mech_mut("marker")?;
        let k = string(&k, "marker")?;
        ent_op(&who, "marker", |w, e| {
            w.marker(e, &k);
            Ok(())
        })
    });
    e.register_fn("clear_marker", |who: Dynamic, k: Dynamic| -> NativeResult<()> {
        mech_mut("clear_marker")?;
        let k = string(&k, "clear_marker")?;
        ent_op(&who, "clear_marker", |w, e| {
            w.clear_marker(e, &k);
            Ok(())
        })
    });
    e.register_fn("vfx", |who: Dynamic, p: Dynamic| -> NativeResult<()> {
        mech_mut("vfx")?;
        let p = string(&p, "vfx")?;
        ent_op(&who, "vfx", |w, e| {
            w.vfx(e, &p);
            Ok(())
        })
    });
    e.register_fn("director_update", |c: Dynamic| -> NativeResult<()> {
        mech_mut("director_update")?;
        let c = uint(&c, "director_update")?;
        with_world(|w, _, _, _| {
            w.director_update(c);
            Ok(())
        })
    });
    e.register_fn("knockback", |r: Dynamic, d: Dynamic, f: Dynamic| knockback_impl(r, d, f, None));
    e.register_fn("knockback", |r: Dynamic, d: Dynamic, f: Dynamic, s: Dynamic| knockback_impl(r, d, f, Some(s)));
    e.register_fn("flee", |r: Dynamic, heading: Dynamic, secs: Dynamic| -> NativeResult<bool> {
        mech_mut("flee")?;
        let (r, heading, secs) = (slot(&r, "flee")?, num(&heading, "flee")?, num(&secs, "flee")?);
        with_world(|w, _, _, _| Ok(w.flee(r, heading, secs)))
    });
    // R7 (user ruling 2026-12-02: a bot is a player): no script grants knockback immunity or speed any more
    // (`set_kb_resist` / `bot_sprint` are gone); a bot uses the player actions of its seat, with their recast and
    // status, through the same `World::use_action` as a human's command. Scripts also
    // plan routes for humans, but only real inputs can spend their actions.
    e.register_fn("use_action", |r: Dynamic, k: Dynamic| -> NativeResult<bool> {
        mutating("use_action")?;
        let (r, k) = (slot(&r, "use_action")?, string(&k, "use_action")?);
        with_world(|w, defs, _, _| {
            if w.is_human(r) {
                return Ok(false);
            }
            sim(w.use_action(defs, r, &k))
        })
    });
    // `use_action(role, key, target)` (R26): Provoke on the live NPC `target` (an NPC key, "hand"), like a human's click.
    e.register_fn("use_action", |r: Dynamic, k: Dynamic, t: Dynamic| -> NativeResult<bool> {
        mutating("use_action")?;
        let (r, k) = (slot(&r, "use_action")?, string(&k, "use_action")?);
        with_world(|w, defs, _, _| {
            if w.is_human(r) {
                return Ok(false);
            }
            let t = EntityRef::Npc(npc_id(w, &t, "use_action")?);
            sim(w.use_action_on(defs, r, &k, Some(t)))
        })
    });
    e.register_fn("use_ground_action", |r: Dynamic, k: Dynamic, p: Dynamic| -> NativeResult<bool> {
        mutating("use_ground_action")?;
        let role = slot(&r, "use_ground_action")?;
        let key = string(&k, "use_ground_action")?;
        let at = vec2(&p, "use_ground_action")?;
        with_world(|w, defs, _, _| {
            if w.is_human(role) {
                return Ok(false);
            }
            let Some(action) = defs.actions.iter().find(|a| a.key == key) else { return Ok(false) };
            Ok(w.use_ground_action(defs, role, action.id, at))
        })
    });
    e.register_fn("action_ready", |r: Dynamic, k: Dynamic| -> NativeResult<bool> {
        let (r, k) = (slot(&r, "action_ready")?, string(&k, "action_ready")?);
        with_world(|w, defs, _, _| Ok(w.action_ready(defs, r, &k)))
    });
    e.register_fn("has_action", |r: Dynamic, k: Dynamic| -> NativeResult<bool> {
        let (r, k) = (slot(&r, "has_action")?, string(&k, "has_action")?);
        with_world(|w, defs, _, _| Ok(w.has_action(defs, r, &k)))
    });
    // the seat's anti-knockback action key ("arms_length" or "surecast" by job), "" when it has none
    e.register_fn("anti_kb_action", |r: Dynamic| -> NativeResult<String> {
        let r = slot(&r, "anti_kb_action")?;
        with_world(|w, defs, _, _| {
            Ok(w.action_with_effect(defs, r, xivsim_sim_core::ActionEffectKind::KnockbackImmunity).unwrap_or_default())
        })
    });
    e.register_fn("freeze", |r: Dynamic, b: Dynamic| -> NativeResult<()> {
        mech_mut("freeze")?;
        let (r, b) = (slot(&r, "freeze")?, boolean(&b, "freeze")?);
        with_world(|w, _, _, _| {
            w.freeze(r, b);
            Ok(())
        })
    });
    // time_stop(from_s, to_s, exempt_npc_keys): the players cannot move from `from_s` to `to_s` seconds after this call,
    // and a display holds the level, the players and every actor but the exempt NPCs still (world/time_stop.rs)
    e.register_fn("time_stop", |from: Dynamic, to: Dynamic, exempt: Dynamic| -> NativeResult<()> {
        mech_mut("time_stop")?;
        let (from, to) = (num(&from, "time_stop")?, num(&to, "time_stop")?);
        let keys = array(&exempt, "time_stop")?.iter().map(|k| string(k, "time_stop")).collect::<NativeResult<Vec<_>>>()?;
        with_world(|w, _, _, _| {
            w.add_time_stop(from, to, keys);
            Ok(())
        })
    });
    // weather(id, transition_s): the territory's weather changes now (the entry of its environment file a display
    // shows, blended over `transition_s`); display only, no rule reads it (world/time_stop.rs `Weather`)
    e.register_fn("weather", |id: Dynamic, tr: Dynamic| -> NativeResult<()> {
        mech_mut("weather")?;
        let (id, tr) = (uint(&id, "weather")?, num(&tr, "weather")?);
        with_world(|w, _, _, _| {
            w.set_weather(id, tr);
            Ok(())
        })
    });
    // map_order(index, state, flag, after_s): the level order (MapEffect packet) the server sends `after_s` seconds after the
    // timeline entry that calls it, for the managed group `index`; the packet's raw values, as a `decor.toml` `[[order]]`, but
    // the index (and the values) can be computed here, e.g. from a choice. Display only, no rule reads it (world/map_order.rs)
    e.register_fn("map_order", |index: Dynamic, state: Dynamic, flag: Dynamic, after: Dynamic| -> NativeResult<()> {
        mech_mut("map_order")?;
        let small = |d: &Dynamic, what: &str, max: u32| -> NativeResult<u32> {
            let v = uint(d, what)?;
            if v > max {
                return err(format!("map_order: {what} {v} out of range (0..={max})"));
            }
            Ok(v)
        };
        let (index, state, flag) = (small(&index, "index", 255)?, small(&state, "state", 0xFFFF)?, small(&flag, "flag", 0xFFFF)?);
        let after = num(&after, "map_order")?;
        with_world(|w, _, _, _| {
            w.add_map_order(index as u8, state as u16, flag as u16, after);
            Ok(())
        })
    });
    // model_state(key, state, after_s): the game's `SetModelState` for an NPC (the number is a `ModelState` row: 0 = the normal rest, 4 / 5
    // = a resting pose of the `idle_sp` clips), `after_s` seconds after the timeline entry that calls it. Display only, no rule reads it
    // (world/model_state.rs); an unknown key is an error like the other NPC functions
    e.register_fn("model_state", |k: Dynamic, state: Dynamic, after: Dynamic| -> NativeResult<()> {
        mech_mut("model_state")?;
        let state = uint(&state, "state")?;
        if state > 0xFFFF {
            return err(format!("model_state: state {state} out of range (0..=65535)"));
        }
        let after = num(&after, "model_state")?;
        npc_op(&k, "model_state", |w, id| {
            w.add_model_state(id, state as u16, after);
            Ok(())
        })
    });
    e.register_fn("slide_to", |r: Dynamic, d: Dynamic, s: Dynamic| slide_impl(r, d, s, None));
    e.register_fn("slide_to", |r: Dynamic, d: Dynamic, s: Dynamic, n: Dynamic, a: Dynamic| {
        slide_impl(r, d, s, Some((n, a)))
    });
    e.register_fn("set_facing", |r: Dynamic, d: Dynamic| -> NativeResult<()> {
        mutating("set_facing")?;
        let (r, d) = (slot(&r, "set_facing")?, num(&d, "set_facing")?);
        with_world(|w, _, _, _| {
            w.set_facing(r, d);
            Ok(())
        })
    });
    e.register_fn("face_toward", |r: Dynamic, p: Dynamic| -> NativeResult<()> {
        mutating("face_toward")?;
        let (r, p) = (slot(&r, "face_toward")?, vec2(&p, "face_toward")?);
        with_world(|w, _, _, _| {
            w.face_toward(r, p);
            Ok(())
        })
    });
    e.register_fn("set_speed_factor", |r: Dynamic, k: Dynamic, f: Dynamic| -> NativeResult<()> {
        mech_mut("set_speed_factor")?;
        let (r, k, f) = (slot(&r, "set_speed_factor")?, string(&k, "set_speed_factor")?, num(&f, "set_speed_factor")?);
        with_world(|w, _, _, _| {
            w.set_speed_factor(r, &k, f);
            Ok(())
        })
    });
    e.register_fn("clear_speed_factor", |r: Dynamic, k: Dynamic| -> NativeResult<()> {
        mech_mut("clear_speed_factor")?;
        let (r, k) = (slot(&r, "clear_speed_factor")?, string(&k, "clear_speed_factor")?);
        with_world(|w, _, _, _| {
            w.clear_speed_factor(r, &k);
            Ok(())
        })
    });
}

// --- 5.6 hits, fails, rules ------------------------------------------------------------------------------------------

fn vuln_spec(m: &Map, what: &str) -> NativeResult<VulnSpec> {
    check_opts(m, &["vuln", "secs", "status"], what)?;
    let key = opt(m, "vuln").map(Ok).unwrap_or_else(|| err(format!("{what}: vuln map needs `vuln`")))?;
    let secs = opt(m, "secs").map(Ok).unwrap_or_else(|| err(format!("{what}: vuln map needs `secs`")))?;
    Ok(VulnSpec {
        key: string(key, what)?,
        secs: num(secs, what)?,
        status: opt(m, "status").map(|s| string(s, what)).transpose()?,
    })
}

fn hit_impl(roles: Dynamic, spell: Dynamic, vuln: Option<Dynamic>) -> NativeResult<()> {
    let w_ = "hit";
    mech_mut(w_)?;
    let (s, t) = (slots(&roles, w_)?, text(&spell, w_)?);
    let v = vuln.map(|v| map(&v, w_).and_then(|m| vuln_spec(&m, w_))).transpose()?;
    with_world(|w, d, _, _| {
        // 02 §5.6: the status is the vuln key unless `status` names another ids.toml entry; Godot only adds the icon
        // when one is passed (SEQ:869-873): a vuln without an ids.toml status adds none.
        let v = v.map(|mut v| {
            if v.status.is_none() && d.status_defs.contains_key(&v.key) {
                v.status = Some(v.key.clone());
            }
            v
        });
        sim(w.hit(d, &s, t, v.as_ref()))
    })
}

fn overlaps_impl(lists: Dynamic, spell: Dynamic, max: Option<Dynamic>) -> NativeResult<()> {
    let w_ = "check_overlaps";
    mech_mut(w_)?;
    let lists: Vec<Vec<Slot>> = array(&lists, w_)?.iter().map(|l| slots(l, w_)).collect::<Result<_, _>>()?;
    let t = text(&spell, w_)?;
    // max_hits := 1 (SEQ:886)
    let max = max.map(|m| uint(&m, w_)).transpose()?.unwrap_or(1);
    with_world(|w, _, _, _| {
        w.check_overlaps(&lists, t, max);
        Ok(())
    })
}

fn register_fails(e: &mut Engine) {
    e.register_fn("fail", |t: Dynamic| -> NativeResult<()> {
        mech_mut("fail")?;
        let t = text(&t, "fail")?;
        with_world(|w, _, _, _| {
            w.fail(t);
            Ok(())
        })
    });
    e.register_fn("kill", |r: Dynamic, t: Dynamic| -> NativeResult<()> {
        mech_mut("kill")?;
        let (s, t) = (slot(&r, "kill")?, text(&t, "kill")?);
        with_world(|w, _, _, _| {
            w.kill(s, t);
            Ok(())
        })
    });
    e.register_fn("wipe_party", |t: Dynamic| -> NativeResult<()> {
        mech_mut("wipe_party")?;
        let reason = text(&t, "wipe_party")?;
        with_world(|w, _, _, _| {
            w.wipe_party(reason);
            Ok(())
        })
    });
    e.register_fn("count_death", |r: Dynamic, t: Dynamic| -> NativeResult<()> {
        mech_mut("count_death")?;
        let (s, t) = (slot(&r, "count_death")?, text(&t, "count_death")?);
        with_world(|w, _, _, _| {
            w.count_death(s, t);
            Ok(())
        })
    });
    e.register_fn("hit", |r: Dynamic, s: Dynamic| hit_impl(r, s, None));
    e.register_fn("hit", |r: Dynamic, s: Dynamic, v: Dynamic| hit_impl(r, s, Some(v)));
    e.register_fn("has_vuln", |r: Dynamic, k: Dynamic| -> NativeResult<bool> {
        mech_only("has_vuln")?;
        let (s, k) = (slot(&r, "has_vuln")?, string(&k, "has_vuln")?);
        with_world(|w, _, _, _| Ok(w.has_vuln(s, &k)))
    });
    e.register_fn("check_overlaps", |l: Dynamic, s: Dynamic| overlaps_impl(l, s, None));
    e.register_fn("check_overlaps", |l: Dynamic, s: Dynamic, m: Dynamic| overlaps_impl(l, s, Some(m)));
    e.register_fn("resolve", |k: Dynamic, hits: Dynamic, spell: Dynamic| -> NativeResult<()> {
        let w_ = "resolve";
        mech_mut(w_)?;
        let k = string(&k, w_)?;
        let t = text(&spell, w_)?;
        let mut aimed = Vec::new();
        for h in array(&hits, w_)? {
            let m = map(&h, w_)?;
            check_opts(&m, &["aimed_at", "roles"], w_)?;
            let aimed_at = opt(&m, "aimed_at").map(|a| slot(a, w_)).transpose()?;
            let roles = opt(&m, "roles").map(|r| slots(r, w_)).transpose()?.unwrap_or_default();
            aimed.push(AimedHit { aimed_at, slots: roles });
        }
        with_world(|w, d, s, _| {
            let rule = s.rules.get(&k).map(Ok).unwrap_or_else(|| err(format!("{w_}: unknown rule {k:?} (rules.toml)")))?;
            sim(rules::resolve(w, d, rule, &aimed, t))
        })
    });
    e.register_fn("targets", |rule: Dynamic, origin: Dynamic| -> NativeResult<Array> {
        let w_ = "targets";
        mech_mut(w_)?;
        let (r, dead) = target_rule(&map(&rule, w_)?, w_)?;
        let o = vec2(&origin, w_)?;
        with_world(|w, _, _, _| sim(w.pick_targets(&r, o, dead)).map(|v| roles_array(&v)))
    });
}

// --- 5.7 drawing -----------------------------------------------------------------------------------------------------

fn bait_impl(shape: Shape, secs: Dynamic, origin: Option<(Dynamic, Dynamic)>, pick: Dynamic, pick_args: Dynamic,
    color: Option<Dynamic>, what: &str) -> NativeResult<()> {
    let i = mech_mut(what)?;
    let secs = num(&secs, what)?;
    let pick_name = name_arg(&pick, what)?;
    let pick_args = values(&array(&pick_args, what)?, what)?;
    with_static(|_, s, _| check_named_fn(s, i, &pick_name, pick_args.len(), what))?;
    let origin = match origin {
        None => None,
        Some((n, a)) => {
            let name = name_arg(&n, what)?;
            let args = values(&array(&a, what)?, what)?;
            with_static(|_, s, _| check_named_fn(s, i, &name, args.len(), what))?;
            Some(ScriptCall { target: i.target, name, args })
        }
    };
    let color = color.map(|c| string(&c, what)).transpose()?.unwrap_or_else(|| consts::BAIT_COLOR.to_string());
    let pick = ScriptCall { target: i.target, name: pick_name, args: pick_args };
    with_world(|w, _, _, _| {
        w.bait(shape, secs, pick, origin, &color);
        Ok(())
    })
}

fn register_drawing(e: &mut Engine) {
    fn circle(c: &Dynamic, r: &Dynamic, tail: &[Dynamic]) -> NativeResult<()> {
        let w_ = "show_circle";
        show(Shape::Circle { r: num(r, w_)? }, vec2(c, w_)?, 0.0, tail, w_)
    }
    e.register_fn("show_circle", |c: Dynamic, r: Dynamic| circle(&c, &r, &[]));
    e.register_fn("show_circle", |c: Dynamic, r: Dynamic, a: Dynamic| circle(&c, &r, &[a]));
    e.register_fn("show_circle", |c: Dynamic, r: Dynamic, a: Dynamic, b: Dynamic| circle(&c, &r, &[a, b]));
    e.register_fn("show_circle", |c: Dynamic, r: Dynamic, a: Dynamic, b: Dynamic, o: Dynamic| circle(&c, &r, &[a, b, o]));
    fn donut(c: &Dynamic, i: &Dynamic, o: &Dynamic, tail: &[Dynamic]) -> NativeResult<()> {
        let w = "show_donut";
        let (inner, outer) = (num(i, w)?, num(o, w)?);
        if !(inner.is_finite() && outer.is_finite() && 0.0 <= inner && inner < outer) {
            return err("show_donut: expected finite radii with 0 <= inner < outer");
        }
        show(Shape::Donut { inner, outer }, vec2(c, w)?, 0.0, tail, w)
    }
    e.register_fn("show_donut", |c: Dynamic, i: Dynamic, o: Dynamic| donut(&c, &i, &o, &[]));
    e.register_fn("show_donut", |c: Dynamic, i: Dynamic, o: Dynamic, a: Dynamic| donut(&c, &i, &o, &[a]));
    e.register_fn("show_donut", |c: Dynamic, i: Dynamic, o: Dynamic, a: Dynamic, b: Dynamic| donut(&c, &i, &o, &[a, b]));
    e.register_fn("show_donut", |c: Dynamic, i: Dynamic, o: Dynamic, a: Dynamic, b: Dynamic, opt: Dynamic| {
        donut(&c, &i, &o, &[a, b, opt])
    });
    fn cone(o: &Dynamic, b: &Dynamic, r: &Dynamic, a: &Dynamic, tail: &[Dynamic]) -> NativeResult<()> {
        let w_ = "show_cone";
        show(Shape::Cone { r: num(r, w_)?, angle_deg: num(a, w_)? }, vec2(o, w_)?, num(b, w_)?, tail, w_)
    }
    e.register_fn("show_cone", |o: Dynamic, b: Dynamic, r: Dynamic, a: Dynamic| cone(&o, &b, &r, &a, &[]));
    e.register_fn("show_cone", |o: Dynamic, b: Dynamic, r: Dynamic, a: Dynamic, x: Dynamic| cone(&o, &b, &r, &a, &[x]));
    e.register_fn("show_cone", |o: Dynamic, b: Dynamic, r: Dynamic, a: Dynamic, x: Dynamic, y: Dynamic| {
        cone(&o, &b, &r, &a, &[x, y])
    });
    e.register_fn("show_cone", |o: Dynamic, b: Dynamic, r: Dynamic, a: Dynamic, x: Dynamic, y: Dynamic, z: Dynamic| {
        cone(&o, &b, &r, &a, &[x, y, z])
    });
    fn rect(o: &Dynamic, b: &Dynamic, l: &Dynamic, wd: &Dynamic, tail: &[Dynamic]) -> NativeResult<()> {
        let w_ = "show_rect";
        show(Shape::Rect { length: num(l, w_)?, width: num(wd, w_)? }, vec2(o, w_)?, num(b, w_)?, tail, w_)
    }
    e.register_fn("show_rect", |o: Dynamic, b: Dynamic, l: Dynamic, wd: Dynamic| rect(&o, &b, &l, &wd, &[]));
    e.register_fn("show_rect", |o: Dynamic, b: Dynamic, l: Dynamic, wd: Dynamic, x: Dynamic| rect(&o, &b, &l, &wd, &[x]));
    e.register_fn("show_rect", |o: Dynamic, b: Dynamic, l: Dynamic, wd: Dynamic, x: Dynamic, y: Dynamic| {
        rect(&o, &b, &l, &wd, &[x, y])
    });
    e.register_fn("show_rect", |o: Dynamic, b: Dynamic, l: Dynamic, wd: Dynamic, x: Dynamic, y: Dynamic, z: Dynamic| {
        rect(&o, &b, &l, &wd, &[x, y, z])
    });
    e.register_fn("bait_circle", |s: Dynamic, p: Dynamic, pa: Dynamic, r: Dynamic| -> NativeResult<()> {
        bait_impl(Shape::Circle { r: num(&r, "bait_circle")? }, s, None, p, pa, None, "bait_circle")
    });
    e.register_fn("bait_circle", |s: Dynamic, p: Dynamic, pa: Dynamic, r: Dynamic, c: Dynamic| -> NativeResult<()> {
        bait_impl(Shape::Circle { r: num(&r, "bait_circle")? }, s, None, p, pa, Some(c), "bait_circle")
    });
    e.register_fn("bait_cone",
        |s: Dynamic, o: Dynamic, oa: Dynamic, p: Dynamic, pa: Dynamic, r: Dynamic, a: Dynamic| -> NativeResult<()> {
            let shape = Shape::Cone { r: num(&r, "bait_cone")?, angle_deg: num(&a, "bait_cone")? };
            bait_impl(shape, s, Some((o, oa)), p, pa, None, "bait_cone")
        });
}

// --- 5.8 bots and strat ----------------------------------------------------------------------------------------------

// A free spot belongs to the player who has actually moved there. Keep each
// other assignment unless it is displaced. No encounter draw is read or made.
fn claim_spots(
    w: &World, key: Option<&str>, mut order: Vec<Slot>, spots: &[Vec2], radius: f64,
) -> NativeResult<Array> {
    if order.len() != spots.len() || order.len() > Slot::ALL.len()
        || order.iter().enumerate().any(|(i, r)| order[..i].contains(r))
    {
        return err("bot claims require one distinct player per spot");
    }
    if !radius.is_finite() || radius < 0.0 {
        return err("bot claim radius must be finite and non-negative");
    }
    if let Some(key) = key {
        // The incoming list can be in marker application order. Do not let
        // that order (or any forced mechanic choice) determine the shuffle.
        order.sort_by_key(|s| s.index());
        for i in (1..order.len()).rev() {
            let j = xivsim_sim_core::rng::draw_index(w.config.seed, &format!("bot.claim.{key}.{i}"), i as u32 + 1);
            order.swap(i, j as usize);
        }
    }
    let mut claims = Vec::new();
    for &slot in &order {
        let player = w.player(slot);
        if !w.is_human(slot) || player.dead {
            continue;
        }
        for (i, &spot) in spots.iter().enumerate() {
            let d = player.pos.distance(spot);
            if d <= radius {
                claims.push((d, slot, i));
            }
        }
    }
    claims.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut taken = [false; 8];
    let mut placed = [false; 8];
    for (_, slot, i) in claims {
        if !taken[i] && !placed[slot.index()] {
            let from = order.iter().position(|&s| s == slot).expect("claimant in assignment");
            order.swap(from, i);
            taken[i] = true;
            placed[slot.index()] = true;
        }
    }
    Ok(roles_array(&order))
}

fn bot_spots(key: Option<&str>, list: Dynamic, points: Dynamic, radius: Dynamic) -> NativeResult<Array> {
    let name = if key.is_some() { "bot_claims" } else { "bot_reclaim" };
    let order = slots(&list, name)?;
    let spots = array(&points, name)?.iter().map(|p| vec2(p, name)).collect::<NativeResult<Vec<_>>>()?;
    let radius = num(&radius, name)?;
    with_world(|w, _, _, _| claim_spots(w, key, order, &spots, radius))
}

fn register_bots(e: &mut Engine) {
    e.register_fn("bot_claims", |key: ImmutableString, players: Dynamic, points: Dynamic, radius: Dynamic| {
        bot_spots(Some(key.as_str()), players, points, radius)
    });
    e.register_fn("bot_reclaim", |order: Dynamic, points: Dynamic, radius: Dynamic| {
        bot_spots(None, order, points, radius)
    });
    e.register_fn("move", |r: Dynamic, p: Dynamic| -> NativeResult<()> {
        mutating("move")?;
        let (s, p) = (slot(&r, "move")?, vec2(&p, "move")?);
        with_world(|w, _, _, _| {
            w.move_to(s, p);
            Ok(())
        })
    });
    e.register_fn("move_all", |m: Dynamic| -> NativeResult<()> {
        mutating("move_all")?;
        let p = positions(&map(&m, "move_all")?, "move_all")?;
        with_world(|w, _, _, _| {
            w.move_all(&p);
            Ok(())
        })
    });
    e.register_fn("teleport_all", |m: Dynamic| -> NativeResult<()> {
        mutating("teleport_all")?;
        let p = positions(&map(&m, "teleport_all")?, "teleport_all")?;
        // SEQ:616-619 iterates the dictionary; written in seat order here (Rhai maps are sorted by key, 02 §2)
        let mut ordered = Vec::new();
        for s in Slot::ALL {
            if let Some(x) = p.iter().find(|(k, _)| *k == s) {
                ordered.push(*x);
            }
        }
        with_world(|w, _, _, _| {
            w.teleport_all(&ordered);
            Ok(())
        })
    });
    e.register_fn("move_via", |r: Dynamic, pts: Dynamic| -> NativeResult<()> {
        mutating("move_via")?;
        let s = slot(&r, "move_via")?;
        let pts: Vec<Vec2> = array(&pts, "move_via")?.iter().map(|p| vec2(p, "move_via")).collect::<Result<_, _>>()?;
        with_world(|w, _, _, _| {
            w.move_via(s, &pts);
            Ok(())
        })
    });
    fn zone(k: Dynamic, c: Dynamic, r: Dynamic, soft: bool) -> NativeResult<()> {
        mutating("add_avoid_zone")?;
        let (k, c, r) = (string(&k, "add_avoid_zone")?, vec2(&c, "add_avoid_zone")?, num(&r, "add_avoid_zone")?);
        with_world(|w, _, _, _| {
            w.add_avoid_zone(&k, c, r, soft);
            Ok(())
        })
    }
    e.register_fn("add_avoid_zone", |k: Dynamic, c: Dynamic, r: Dynamic| zone(k, c, r, false));
    e.register_fn("add_avoid_zone", |k: Dynamic, c: Dynamic, r: Dynamic, s: Dynamic| -> NativeResult<()> {
        let s = boolean(&s, "add_avoid_zone")?;
        zone(k, c, r, s)
    });
    e.register_fn("remove_avoid_zone", |k: Dynamic| -> NativeResult<()> {
        mutating("remove_avoid_zone")?;
        let k = string(&k, "remove_avoid_zone")?;
        with_world(|w, _, _, _| {
            w.remove_avoid_zone(&k);
            Ok(())
        })
    });
    // R13 (user ruling 2026-12-02): walk through `p`, then resume the current walk (destination and route kept).
    e.register_fn("step_aside", |r: Dynamic, p: Dynamic| -> NativeResult<()> {
        mutating("step_aside")?;
        let (s, p) = (slot(&r, "step_aside")?, vec2(&p, "step_aside")?);
        with_world(|w, _, _, _| {
            w.step_aside(s, p);
            Ok(())
        })
    });
    e.register_fn("set_detour_extra", |r: Dynamic, y: Dynamic| -> NativeResult<()> {
        mutating("set_detour_extra")?;
        let (s, y) = (slot(&r, "set_detour_extra")?, num(&y, "set_detour_extra")?);
        with_world(|w, _, _, _| {
            w.set_detour_extra(s, y);
            Ok(())
        })
    });
    // set_separation / allow_contact: removed (user ruling 2026-12-02, R13: players walk through each other; a strat
    // keeps its bots apart by its own decisions).
    e.register_fn("hold_moves", |r: Dynamic, b: Dynamic| -> NativeResult<()> {
        mutating("hold_moves")?;
        let (s, b) = (slot(&r, "hold_moves")?, boolean(&b, "hold_moves")?);
        with_world(|w, _, _, _| {
            w.hold_moves(s, b);
            Ok(())
        })
    });
    e.register_fn("stop_all_bots", || -> NativeResult<()> {
        mutating("stop_all_bots")?;
        with_world(|w, _, _, _| {
            w.stop_all_bots();
            Ok(())
        })
    });
    // strat data (raw values, 02 §5.8)
    e.register_fn("table", |n: Dynamic| -> NativeResult<Map> {
        let n = string(&n, "table")?;
        with_static(|_, s, i| {
            let t = strat_table(s, i.phase, &n, "table")?;
            let mut m = Map::new();
            for (k, v) in &t.values {
                m.insert(k.as_str().into(), table_value(v, |p| p));
            }
            Ok(m)
        })
    });
    e.register_fn("spot", |n: Dynamic, k: Dynamic| -> NativeResult<Dynamic> {
        let (n, k) = (string(&n, "spot")?, string(&k, "spot")?);
        with_static(|_, s, i| {
            let t = strat_table(s, i.phase, &n, "spot")?;
            t.values.get(&k).map(|v| Ok(table_value(v, |p| p))).unwrap_or_else(|| err(format!("spot: {n}.{k} does not exist")))
        })
    });
    e.register_fn("point", |n: Dynamic| -> NativeResult<Vec2> {
        let n = string(&n, "point")?;
        with_static(|_, s, i| {
            s.phases[i.phase].strat_data.points.get(&n).copied().map(Ok).unwrap_or_else(|| err(format!("point: unknown point {n:?}")))
        })
    });
    e.register_fn("points", |n: Dynamic| -> NativeResult<Array> {
        let n = string(&n, "points")?;
        with_static(|_, s, i| {
            s.phases[i.phase].strat_data.lists.get(&n).map(|l| Ok(l.iter().map(|p| Dynamic::from(*p)).collect()))
                .unwrap_or_else(|| err(format!("points: unknown list {n:?}")))
        })
    });
    e.register_fn("strat_param", |n: Dynamic| -> NativeResult<Dynamic> {
        let n = string(&n, "strat_param")?;
        with_static(|_, s, i| {
            s.phases[i.phase].strat_data.params.get(&n).map(|v| Ok(to_dyn(v))).unwrap_or_else(|| err(format!("strat_param: unknown parameter {n:?}")))
        })
    });
    e.register_fn("frame", |n: Dynamic, north: Dynamic| -> NativeResult<Map> {
        let (n, north) = (string(&n, "frame")?, num(&north, "frame")?);
        let pos = with_static(|_, s, i| frame_positions(s, i.phase, &n, north, None, "frame"))?;
        let mut m = Map::new();
        for (s, p) in pos {
            m.insert(s.key().into(), Dynamic::from(p));
        }
        Ok(m)
    });
    e.register_fn("move_step", |n: Dynamic, north: Dynamic| -> NativeResult<()> {
        mutating("move_step")?;
        let (n, north) = (string(&n, "move_step")?, num(&north, "move_step")?);
        let pos = with_static(|_, s, i| frame_positions(s, i.phase, &n, north, None, "move_step"))?;
        with_world(|w, _, _, _| {
            w.move_all(&pos);
            Ok(())
        })
    });
    e.register_fn("mech_state", || with_world(|w, _, _, _| Ok(to_dyn(&w.script.mech))));
    e.register_fn("strat_value", |n: Dynamic, args: Dynamic| -> NativeResult<Dynamic> {
        let w_ = "strat_value";
        mech_only(w_)?;
        let n = string(&n, w_)?;
        let args = array(&args, w_)?;
        crate::host::strat_value(&n, args)
    });
}

// --- 5.9 text --------------------------------------------------------------------------------------------------------

fn register_text(e: &mut Engine) {
    e.register_fn("t", |k: Dynamic| -> NativeResult<Text> { Ok(Text::key(string(&k, "t")?)) });
    e.register_fn("t", |k: Dynamic, a: Dynamic| -> NativeResult<Text> {
        let key = string(&k, "t")?;
        let m = map(&a, "t")?;
        let mut args = Vec::new();
        // Rhai maps are sorted by key: Text::args sorted by name (06 §2)
        for (name, v) in m.iter() {
            args.push((name.to_string(), text_arg(v, name)?));
        }
        Ok(Text { key, args })
    });
    e.register_fn("role_ref", |r: Dynamic| -> NativeResult<TextArg> { Ok(TextArg::Role(slot(&r, "role_ref")?)) });
    e.register_fn("game_ref", |sheet: Dynamic, id: Dynamic| -> NativeResult<TextArg> {
        let s = string(&sheet, "game_ref")?;
        let g = xivsim_pack::i18n::sheet_from_name(&s).map(Ok).unwrap_or_else(|| err(format!("game_ref: unknown sheet {s:?}")))?;
        Ok(TextArg::Game(GameRef { sheet: g, id: uint(&id, "game_ref")? }))
    });
    e.register_fn("num", |v: Dynamic, d: Dynamic| -> NativeResult<TextArg> {
        let dec = u8::try_from(int(&d, "num")?).or_else(|_| err("num: decimals out of range"))?;
        Ok(TextArg::Num { value: num(&v, "num")?, decimals: dec })
    });
}

/// Names of the natives reserved to the mechanics set (02 §5; S005 of `check`).
pub const MECH_ONLY: &[&str] = &[
    "choice", "roll", "roll_shuffle", "two_random_roles", "spawn_npc", "remove_npc", "rename_npc", "set_name_id",
    "npc_fx", "npc_move", "npc_step", "set_bearing", "face_point", "follow", "stop_follow", "lock_facing", "set_label",
    "clear_label", "set_visible", "set_targetable", "npc_tint", "npc_rim", "cast", "effect", "helper_cast", "yell",
    "add_status", "stack_status", "remove_status", "status_param", "tether", "untether", "untether_all", "headmarker",
    "clear_headmarker", "marker", "clear_marker", "vfx", "director_update", "knockback", "flee", "freeze", "time_stop", "weather", "map_order", "model_state", "slide_to",
    "set_speed_factor", "clear_speed_factor", "hp_to", "fail", "kill", "wipe_party", "count_death", "hit", "has_vuln", "check_overlaps",
    "resolve", "targets", "show_circle", "show_donut", "show_cone", "show_rect", "bait_circle", "bait_cone", "strat_value", "reset_recasts",
];
